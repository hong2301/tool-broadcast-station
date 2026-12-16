#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod bus;
mod config;
mod events;
mod platform;
mod registry;
mod state;

use std::io::Write;
#[cfg(target_os = "macos")]
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use config::Config;

pub static SHARED: OnceLock<Arc<state::Shared>> = OnceLock::new();
pub static CONFIG: OnceLock<Config> = OnceLock::new();

fn stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let local = secs + 8 * 3600;   // UTC+8
    format!("{:02}:{:02}:{:02}", (local / 3600) % 24, (local / 60) % 60, local % 60)
}

pub fn log(msg: &str) {
    let line = format!("[{}] {}\n", stamp(), msg);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true).append(true).open(config::log_path())
    {
        let _ = f.write_all(line.as_bytes());
    }
}

fn exe_path() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()
}

// ---- 自启 ---------------------------------------------------------------
#[cfg(not(target_os = "macos"))]
fn install_autostart() -> bool {
    let out = std::process::Command::new("reg")
        .args(["add", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
               "/v", "broadcast_station", "/t", "REG_SZ", "/d", &exe_path(), "/f"])
        .output();
    matches!(out, Ok(o) if o.status.success())
}
#[cfg(not(target_os = "macos"))]
fn uninstall_autostart() -> bool {
    let out = std::process::Command::new("reg")
        .args(["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
               "/v", "broadcast_station", "/f"])
        .output();
    matches!(out, Ok(o) if o.status.success())
}

#[cfg(target_os = "macos")]
fn plist_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join("Library/LaunchAgents/com.broadcast_station.plist")
}
#[cfg(target_os = "macos")]
fn mac_uid() -> String {
    std::process::Command::new("id").arg("-u").output().ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string()).unwrap_or_else(|| "501".into())
}
#[cfg(target_os = "macos")]
fn install_autostart() -> bool {
    let exe = exe_path();
    let p = plist_path();
    if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
    let body = format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>com.broadcast_station</string>
<key>ProgramArguments</key><array><string>{exe}</string></array>
<key>RunAtLoad</key><true/>
<key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
<key>StandardOutPath</key><string>/tmp/broadcast_station.out.log</string>
<key>StandardErrorPath</key><string>/tmp/broadcast_station.err.log</string>
</dict></plist>
"#);
    if std::fs::write(&p, body).is_err() { return false; }
    let uid = mac_uid();
    let out = std::process::Command::new("launchctl")
        .args(["bootstrap", &format!("gui/{uid}"), &p.display().to_string()]).output();
    matches!(out, Ok(o) if o.status.success())
}
#[cfg(target_os = "macos")]
fn uninstall_autostart() -> bool {
    let uid = mac_uid();
    let _ = std::process::Command::new("launchctl")
        .args(["bootout", &format!("gui/{uid}/com.broadcast_station")]).output();
    let p = plist_path();
    if p.exists() { std::fs::remove_file(&p).is_ok() } else { true }
}

fn main() {
    let cfg = config::load();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("--install") => {
            let ok = install_autostart();
            println!("{} 开机自启：{}", if ok { "已写入" } else { "失败" }, exe_path());
            return;
        }
        Some("--uninstall") => {
            println!("{}", if uninstall_autostart() { "已移除开机自启" } else { "移除失败" });
            return;
        }
        Some("--emit") => {
            // CLI 广播一个事件：走注册表，不写死事件名
            let ev = args.get(1).map(|s| s.as_str()).unwrap_or("");
            let reg = registry::Registry::new();
            let Some(event) = reg.get(ev) else {
                eprintln!("未知事件: {}（可用: {}）", ev, reg.ids().join(", "));
                std::process::exit(2);
            };
            let host = if cfg.host.is_empty() { config::machine_name() } else { cfg.host.clone() };
            let state = state::Shared::new(host.clone());
            let locked = ev == "lock" && !state.is_locked();
            let broadcast = event.on_local(&cfg, &state, locked);
            if broadcast { bus::send(&cfg, &host, ev, "set", locked); }
            log(&format!("CLI emit {ev}"));
            return;
        }
        Some("--events") => {
            // 列出已注册事件（自描述，方便别的项目发现能力）
            let reg = registry::Registry::new();
            println!("已注册事件: {}", reg.ids().join(", "));
            return;
        }
        Some("--help") | Some("-h") => {
            let reg = registry::Registry::new();
            println!("广播站 broadcast_station - 局域网 UDP 统一事件总线\n\n\
                     用法：\n  \
                     broadcast_station                 启动（钩子 + UDP 收/发 + 心跳）\n  \
                     broadcast_station --emit <event>  广播一个事件\n  \
                     broadcast_station --events        列出已注册事件\n  \
                     broadcast_station --install       写入开机自启\n  \
                     broadcast_station --uninstall     移除开机自启\n\n\
                     已注册事件: {}\n\
                     配置：{}  （可用 BROADCAST_HOME 覆盖）\n\
                     日志：{}",
                reg.ids().join(", "),
                config::config_path().display(), config::log_path().display());
            return;
        }
        _ => {}
    }

    let host = if cfg.host.is_empty() { config::machine_name() } else { cfg.host.clone() };
    let _ = CONFIG.set(cfg.clone());
    let shared = Arc::new(state::Shared::new(host.clone()));
    let _ = SHARED.set(shared.clone());

    log(&format!("广播站启动 host={} port={} 配置={}",
        host, cfg.port, config::config_path().display()));

    let cfg_arc = Arc::new(cfg.clone());
    let registry = Arc::new(registry::Registry::new());
    log(&format!("已注册事件: {}", registry.ids().join(", ")));

    bus::spawn_receiver(cfg_arc.clone(), shared.clone(), registry.clone());
    bus::spawn_heartbeat(cfg_arc.clone(), shared.clone(), registry.clone());
    api::spawn(cfg_arc, shared.clone(), registry);   // HTTP API：供别的项目 POST /emit

    if cfg.lock_hook {
        platform::clear_residual_lock();
        platform::run(shared);   // 阻塞，永不返回（装钩子 + 消息循环）
    } else {
        log("lock_hook=false：只接收/广播，不装本机钩子");
        loop { std::thread::sleep(std::time::Duration::from_secs(3600)); }
    }
}
