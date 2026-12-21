#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod autostart;
mod config;
mod http;
mod hub;
mod tools;
mod util;

use serde_json::{json, Value};
use std::time::Duration;

const VERSION: &str = env!("CARGO_PKG_VERSION");

struct Flags(Vec<(String, String)>);

impl Flags {
    fn parse(args: &[String]) -> Flags {
        let takes_value = |k: &str| {
            matches!(
                k,
                "role" | "hub" | "name" | "listen" | "port" | "action" | "params" | "target" | "wait"
            )
        };
        let mut v = Vec::new();
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            if let Some(rest) = a.strip_prefix("--") {
                if let Some((k, val)) = rest.split_once('=') {
                    v.push((k.to_string(), val.to_string()));
                    i += 1;
                    continue;
                }
                if takes_value(rest) && i + 1 < args.len() {
                    v.push((rest.to_string(), args[i + 1].clone()));
                    i += 2;
                    continue;
                }
                v.push((rest.to_string(), "1".into()));
                i += 1;
                continue;
            }
            i += 1;
        }
        Flags(v)
    }
    fn get(&self, k: &str) -> Option<String> {
        self.0.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.clone())
    }
    fn has(&self, k: &str) -> bool {
        self.0.iter().any(|(n, _)| n == k)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let f = Flags::parse(&args);

    if f.has("help") || f.has("h") {
        print_help();
        return;
    }
    if f.has("version") {
        println!("broadcast_station {VERSION}");
        return;
    }
    if f.has("install") {
        let exe = exe_path();
        match autostart::install(&exe) {
            Some(kind) => {
                println!("已写入 开机自启[{}]：{}", kind, exe);
                println!("（自启不带参数，启动后读现有配置 {}）", config::config_path().display());
            }
            None => println!("失败：写开机自启失败（{}）", exe),
        }
        return;
    }
    if f.has("uninstall") {
        let ok = autostart::uninstall();
        println!("{}", if ok { "已移除开机自启" } else { "移除失败" });
        return;
    }
    if f.has("init") {
        do_init(&f);
        return;
    }

    let mut cfg = config::load();
    if let Some(v) = f.get("name") {
        cfg.name = v;
    }
    if let Some(v) = f.get("hub") {
        cfg.hub_url = v;
        if cfg.role.is_empty() {
            cfg.role = "agent".into();
        }
    }
    if let Some(v) = f.get("role") {
        cfg.role = v;
    }
    if let Some(v) = f.get("listen") {
        cfg.listen = v;
    }
    if let Some(v) = f.get("port") {
        cfg.listen = format!("0.0.0.0:{v}");
    }

    if f.has("join") {
        print_join(&cfg);
        return;
    }

    if let Err(e) = tools::sync_builtin(cfg.role == "hub") {
        util::log(&format!("同步内置命令库失败: {e}"));
    }

    if f.has("devices") {
        let base = api_base(&cfg);
        match http::request("GET", &format!("{base}/api/devices"), None, Duration::from_secs(5)) {
            Ok((200, body)) => {
                let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                println!("{}", serde_json::to_string_pretty(&v).unwrap_or(body));
            }
            Ok((c, b)) => {
                eprintln!("HTTP {c}: {b}");
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("请求失败: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    if let Some(action) = f.get("action") {
        let base = api_base(&cfg);
        let params: Value = f
            .get("params")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(json!({}));
        let targets: Value = match f.get("target").as_deref() {
            None | Some("all") => json!("all"),
            Some(t) => Value::Array(t.split(',').map(|x| json!(x.trim())).collect()),
        };
        let wait_ms: u64 = f.get("wait").and_then(|s| s.parse().ok()).unwrap_or(3000);
        let body = json!({"action": action, "params": params, "targets": targets, "wait_ms": wait_ms});
        match http::request_json(
            "POST",
            &format!("{base}/api/actions/invoke"),
            Some(&body),
            Duration::from_secs(20),
        ) {
            Ok((200, v)) => println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()),
            Ok((c, v)) => {
                eprintln!("HTTP {c}: {v}");
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("请求失败: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    run(cfg);
}

/// CLI 调用的 API 基地址：hub 自己 → 127.0.0.1；agent → config.hub_url
fn api_base(cfg: &config::Config) -> String {
    let local = format!("http://127.0.0.1:{}", config::listen_port(&cfg.listen));
    if cfg.role == "hub" {
        return local;
    }
    let h = cfg.hub_url.trim().trim_end_matches('/').to_string();
    if h.is_empty() { local } else { h }
}

fn do_init(f: &Flags) {
    let mut cfg = config::load();
    let hub = f.get("hub");
    let role = f
        .get("role")
        .unwrap_or_else(|| if hub.is_some() { "agent".into() } else { cfg.role.clone() });
    cfg.role = role;
    if let Some(h) = &hub {
        cfg.hub_url = h.trim_end_matches('/').to_string();
    }
    if let Some(n) = f.get("name") {
        cfg.name = n;
    }
    if let Some(p) = f.get("port") {
        cfg.listen = format!("0.0.0.0:{p}");
    }
    if let Some(l) = f.get("listen") {
        cfg.listen = l;
    }
    if cfg.role == "hub" {
        cfg.hub_url = String::new();
    }
    if let Err(e) = config::save(&cfg) {
        eprintln!("写配置失败: {e}");
        std::process::exit(1);
    }
    if let Err(e) = tools::sync_builtin(cfg.role == "hub") {
        eprintln!("同步内置命令库失败: {e}");
        std::process::exit(1);
    }

    println!("已写入配置");
    println!("  name    : {}", cfg.name);
    println!("  role    : {}", cfg.role);
    println!("  listen  : {}", cfg.listen);
    if cfg.role == "agent" {
        println!("  hub_url : {}", if cfg.hub_url.is_empty() { "(未设置！)" } else { &cfg.hub_url });
    }
    println!("  配置文件: {}", config::config_path().display());
    println!("  工具文件: {}", config::tools_path().display());
    println!();
    if cfg.role == "hub" {
        let port = config::listen_port(&cfg.listen);
        let ip = config::primary_ip();
        println!("启动中心服务：  broadcast_station");
        println!("控制台：        http://{ip}:{port}/   (本机 http://127.0.0.1:{port}/)");
        println!("其他机器加入：");
        println!("  broadcast_station --init --role agent --hub http://{ip}:{port} --name <名字>");
        println!("  broadcast_station");
        println!("(若走 Tailscale，把上面的 ip 换成 `tailscale ip -4` 的结果)");
    } else {
        if cfg.hub_url.is_empty() {
            println!("⚠ 还没设置 hub 地址。补上：broadcast_station --init --role agent --hub http://<hub-ip>:45790 --name {}", cfg.name);
        } else {
            println!("启动终端：broadcast_station");
        }
    }
    println!();
    println!("开机自启：broadcast_station --install   (启动时自动读上面这份配置，不用重新 init)");
}

fn print_join(cfg: &config::Config) {
    let port = config::listen_port(&cfg.listen);
    if cfg.role == "hub" {
        let ip = config::primary_ip();
        println!("其他机器加入本中心：");
        println!("  broadcast_station --init --role agent --hub http://{ip}:{port} --name <名字>");
        println!("  broadcast_station");
        println!("(Tailscale 场景把 ip 换成 `tailscale ip -4` 的结果)");
    } else {
        println!("本机是 agent，中心地址: {}", cfg.hub_url);
    }
}

fn exe_path() -> String {
    std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

fn run(cfg: config::Config) {
    if cfg.role == "hub" {
        let listen = cfg.listen.clone();
        let port = config::listen_port(&listen);
        let h = hub::Hub::new(&cfg.name);
        let handler = h.handler();
        util::log(&format!("hub 启动 listen={} name={}", listen, cfg.name));

        // hub 这台机器本身也是被控设备：起一个指向 127.0.0.1 的 agent
        let mut local = cfg.clone();
        local.role = "agent".into();
        local.hub_url = format!("http://127.0.0.1:{port}");
        std::thread::spawn(move || agent::run(&local));

        if let Err(e) = http::serve(&listen, handler) {
            util::log(&format!("hub 绑定失败 {listen}: {e}"));
            eprintln!("hub 绑定失败 {listen}: {e}");
            std::process::exit(1);
        }
    } else {
        if cfg.hub_url.trim().is_empty() {
            eprintln!(
                "role=agent 但没配置 hub_url。先运行：\nbroadcast_station --init --role agent --hub http://<hub-ip>:45790 --name {}",
                cfg.name
            );
            std::process::exit(1);
        }
        util::log(&format!("agent 启动 name={} hub={}", cfg.name, cfg.hub_url));
        agent::run(&cfg);
    }
}

fn print_help() {
    println!(
        "广播站 broadcast_station {VERSION} —— 中控系统（中心服务 + 终端 agent + 控制台）\n\n\
         用法：\n  \
         broadcast_station --init [--role hub|agent] [--hub URL] [--name 名字] [--port 45790]\n      生成/更新配置与默认 tools.json（个人目录下）\n  \
         broadcast_station [--role hub|agent] [--hub URL]\n      按配置启动（hub 会同时起控制台 + 本机 agent）\n  \
         broadcast_station --install      写入开机自启（启动时自动读已有配置，无需重新 init）\n  \
         broadcast_station --uninstall    移除开机自启\n  \
         broadcast_station --join         打印别的机器如何加入本机\n  \
         broadcast_station --devices      列出中心里已加入的设备\n  \
         broadcast_station --action <动作> [--params JSON] [--target all|名字,名字] [--wait 3000]\n      通过中心下一條指令（例如 audio.volume --params '{{\"level\":40}}'）\n  \
         broadcast_station --version / --help\n\n\
         配置目录：{}（可用 BROADCAST_HOME 覆盖）\n\
         配置文件：{}\n\
         工具文件：{}（命令白名单，从本机执行）", 
        config::config_dir().display(),
        config::config_path().display(),
        config::tools_path().display()
    );
}
