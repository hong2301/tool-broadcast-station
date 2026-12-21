//! 终端 agent：连 hub → 领取指令 → 用本机 tools.json 的命令执行 → 回执。
//!
//! 只有出站请求（join / report / poll / result），本机不用开任何端口，
//! 所以同一局域网或 Tailscale 只要能访问 hub 就行。

use crate::config;
use crate::http;
use crate::tools;
use crate::util::{log, now_ms};
use serde_json::{json, Value};
use std::time::Duration;

pub fn run(cfg: &config::Config) {
    let hub = cfg.hub_url.trim_end_matches('/').to_string();
    let mut device_id = cfg.device_id.clone();
    let name = cfg.name.clone();
    let os = std::env::consts::OS;
    let mut last_report: u64 = 0;
    let mut backoff: u64 = 500;
    // 本地没有 device_id，或 hub 说不认识（hub 重启过）→ 需要 join
    let mut need_join = device_id.is_empty();
    // 能力描述按 tools.json mtime 缓存，避免每次 report 都读盘解析
    let mut tools_cache: Option<(u64, Vec<Value>)> = None;

    // 预设音频：本地有缓存不访问中心；没有缓存才从 hub 拉取
    match tools::ensure_presets_cache(&hub) {
        Ok(true) => log("预设音频缓存不存在，已从 hub 获取"),
        Ok(false) => {}
        Err(e) => log(&format!("预设音频缓存获取失败: {e}")),
    }

    loop {
        // 1. join（带本地旧 id：hub 重启后还能拿回同一个身份）
        if need_join {
            let desc = tools_desc_cached(&mut tools_cache);
            let body = json!({"device_id": device_id, "name": name, "os": os, "tools": desc});
            match http::request_json(
                "POST",
                &format!("{hub}/api/join"),
                Some(&body),
                Duration::from_secs(5),
            ) {
                Ok((200, v)) if !v.get("device_id").and_then(|x| x.as_str()).unwrap_or("").is_empty() => {
                    device_id = v["device_id"].as_str().unwrap_or("").to_string();
                    save_device_id(&device_id);
                    log(&format!("已加入 hub={} device_id={}", hub, device_id));
                    need_join = false;
                    last_report = 0;
                    backoff = 500;
                }
                Ok((code, _)) => {
                    log(&format!("join 失败: HTTP {code}"));
                    sleep_backoff(&mut backoff);
                    continue;
                }
                Err(e) => {
                    log(&format!("join 失败: {e}"));
                    sleep_backoff(&mut backoff);
                    continue;
                }
            }
        }

        // 2. 定期 report（名字 / 能力 / 在线心跳）
        if last_report == 0 || now_ms().saturating_sub(last_report) > 8_000 {
            let desc = tools_desc_cached(&mut tools_cache);
            let body = json!({"device_id": device_id, "name": name, "os": os, "tools": desc});
            match http::request_json(
                "POST",
                &format!("{hub}/api/agent/report"),
                Some(&body),
                Duration::from_secs(5),
            ) {
                Ok((200, _)) => {
                    last_report = now_ms();
                    backoff = 500;
                }
                Ok((409, _)) => {
                    log("report: hub 不认识本机，重新加入");
                    need_join = true;
                    continue;
                }
                Ok((code, _)) => {
                    log(&format!("report: HTTP {code}"));
                    sleep_backoff(&mut backoff);
                    continue;
                }
                Err(e) => {
                    log(&format!("report 失败: {e}"));
                    sleep_backoff(&mut backoff);
                    continue;
                }
            }
        }

        // 3. 长轮询取指令（hub 会挂住最多 10s）
        let url = format!("{hub}/api/agent/poll?device_id={}&wait=10", device_id);
        match http::request("GET", &url, None, Duration::from_secs(25)) {
            Ok((200, body)) => {
                backoff = 500;
                let v: Value = serde_json::from_str(&body).unwrap_or(json!({}));
                let cmds = v.get("commands").and_then(|x| x.as_array()).cloned().unwrap_or_default();
                for c in cmds {
                    let cid = c.get("command_id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    let action = c.get("action").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    let params = c.get("params").cloned().unwrap_or(json!({}));
                    let hub2 = hub.clone();
                    let did = device_id.clone();
                    // 单独线程执行，慢命令（比如朗读一段话）不堵住后续指令
                    std::thread::spawn(move || {
                        let start = std::time::Instant::now();
                        let is_audio_preset = action == "audio.play" || action == "audio.presets";
                        let mut fetch_err: Option<String> = None;
                        if is_audio_preset && !tools::has_presets_cache() {
                            if let Err(e) = tools::ensure_presets_cache(&hub2) {
                                fetch_err = Some(e);
                            }
                        }
                        let o = if is_audio_preset && !tools::has_presets_cache() {
                            match fetch_err {
                                Some(e) => tools::Outcome::err(
                                    4,
                                    format!("预设音频未缓存且无法从中心服务获取: {e}"),
                                ),
                                None => tools::exec(&action, &params),
                            }
                        } else {
                            tools::exec(&action, &params)
                        };
                        let ms = start.elapsed().as_millis() as u64;
                        log(&format!(
                            "执行 {action} -> code={} msg={} ({}ms)",
                            o.code, o.msg, ms
                        ));
                        let body = json!({
                            "command_id": cid, "device_id": did,
                            "code": o.code, "msg": o.msg, "result": o.result, "ms": ms
                        });
                        let _ = http::request_json(
                            "POST",
                            &format!("{hub2}/api/agent/result"),
                            Some(&body),
                            Duration::from_secs(5),
                        );
                    });
                }
            }
            Ok((409, _)) => {
                log("poll: unknown_device，重新加入");
                need_join = true;
            }
            Ok((code, _)) => {
                log(&format!("poll: HTTP {code}"));
                sleep_backoff(&mut backoff);
            }
            Err(e) => {
                log(&format!("poll 失败: {e}"));
                sleep_backoff(&mut backoff);
            }
        }
    }
}

fn tools_desc_cached(cache: &mut Option<(u64, Vec<Value>)>) -> Vec<Value> {
    let p = config::tools_path();
    let mtime = std::fs::metadata(&p)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    if let Some((m, desc)) = cache.as_ref() {
        if *m == mtime {
            return desc.clone();
        }
    }
    let desc = tools::describe(&tools::load());
    *cache = Some((mtime, desc.clone()));
    desc
}

fn save_device_id(id: &str) {    let mut c = config::load();
    if c.device_id != id {
        c.device_id = id.to_string();
        let _ = config::save(&c);
    }
}

fn sleep_backoff(backoff: &mut u64) {
    std::thread::sleep(Duration::from_millis(*backoff));
    *backoff = (*backoff * 2).min(5_000);
}
