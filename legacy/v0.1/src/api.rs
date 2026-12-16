//! HTTP API：给别的项目调用广播入口，不写死 CLI 路径。
//!
//! 端点（TCP，与 UDP 总线同端口 45790，协议不同不冲突）：
//!   POST /emit   body: {"event":"lock","locked":true}
//!   GET  /emit?event=lock
//!   GET  /status
//!   GET  /events        列出已注册的事件 id（自描述）
//!
//! 事件逻辑不在本文件：查 Registry → Event::on_local() → 按返回值决定是否广播。
//! 加新事件不用改这里。

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::bus;
use crate::config::Config;
use crate::registry::Registry;

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn parse_request(req: &str) -> Option<(String, bool)> {
    let first = req.lines().next()?;
    let mut parts = first.split_whitespace();
    let _method = parts.next()?;
    let path = parts.next()?;

    let payload = if req.starts_with("POST") {
        req.split("\r\n\r\n").nth(1).unwrap_or("").to_string()
    } else {
        String::new()
    };
    let query = path.split_once('?').map(|(_, q)| q).unwrap_or("");
    let raw = if !payload.is_empty() { payload } else { query.to_string() };

    let event = extract_field(&raw, "event")?;
    let local = extract_field(&raw, "local")
        .map(|v| v == "true" || v == "1")
        .unwrap_or(true);
    Some((event, local))
}

fn extract_field(raw: &str, key: &str) -> Option<String> {
    let patterns = [
        format!("\"{}\":\"", key),
        format!("\"{}\":", key),
        format!("{}=", key),
    ];
    for p in &patterns {
        if let Some(pos) = raw.find(p) {
            let rest = &raw[pos + p.len()..];
            let end = rest.find(|c: char| c == '"' || c == '&' || c == ',' || c == '}' || c == ' ' || c == '\n')
                .unwrap_or(rest.len());
            let v = rest[..end].trim();
            if !v.is_empty() { return Some(v.to_string()); }
        }
    }
    None
}

fn respond(stream: &mut std::net::TcpStream, status: &str, body: &str) {
    let header = format!(
        "HTTP/1.1 {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        status, body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

pub fn spawn(cfg: Arc<Config>, shared: Arc<crate::state::Shared>, registry: Arc<Registry>) {
    thread::spawn(move || {
        let listener = match TcpListener::bind(("0.0.0.0", cfg.port)) {
            Ok(l) => l,
            Err(e) => {
                crate::log(&format!("HTTP API 绑定 {}:{} 失败：{}", "0.0.0.0", cfg.port, e));
                return;
            }
        };
        crate::log(&format!("HTTP API 已启动 :{}/emit  POST {{\"event\":\"...\"}}", cfg.port));

        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut buf = [0u8; 4096];
            let n = match stream.read(&mut buf) {
                Ok(n) => n,
                Err(_) => continue,
            };
            let req = String::from_utf8_lossy(&buf[..n]);

            // /status：本机状态
            if req.contains("GET /status") {
                let body = format!(
                    "{{\"ok\":true,\"host\":\"{}\",\"locked\":{},\"port\":{}}}",
                    json_escape(&shared.host), shared.is_locked(), cfg.port
                );
                respond(&mut stream, "200 OK", &body);
                continue;
            }

            // /events：自描述，列出已注册事件（方便别的项目发现能力）
            if req.contains("GET /events") {
                let ids = registry.ids();
                let list = ids.iter().map(|s| format!("\"{}\"", s))
                    .collect::<Vec<_>>().join(",");
                let body = format!("{{\"ok\":true,\"events\":[{}]}}", list);
                respond(&mut stream, "200 OK", &body);
                continue;
            }

            // /emit：查注册表，交给事件模块处理
            if req.contains("/emit") {
                if let Some((event, local)) = parse_request(&req) {
                    let Some(ev) = registry.get(&event) else {
                        respond(&mut stream, "400 Bad Request",
                            "{\"ok\":false,\"error\":\"unknown event\"}");
                        continue;
                    };
                    let host = if cfg.host.is_empty() {
                        crate::config::machine_name()
                    } else { cfg.host.clone() };
                    let locked = event == "lock" && !shared.is_locked();  // lock 事件：toggle 语义

                    // 交给事件模块执行本机动作，并决定是否广播
                    let do_broadcast = if local {
                        ev.on_local(&cfg, &shared, locked)
                    } else {
                        true
                    };
                    if do_broadcast {
                        bus::send(&cfg, &host, &event, "set", locked);
                    }
                    crate::log(&format!("API emit {} (local={}, broadcast={})", event, local, do_broadcast));
                    respond(&mut stream, "200 OK",
                        &format!("{{\"ok\":true,\"event\":\"{}\"}}", event));
                    continue;
                }
            }

            respond(&mut stream, "400 Bad Request",
                "{\"ok\":false,\"error\":\"need event=<registered id>\"}");
        }
    });
}
