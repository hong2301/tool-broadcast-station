//! 配置 + 路径规则。
//!
//! 配置目录默认在个人文件夹：Windows `%USERPROFILE%\.broadcast_station\`，
//! macOS `~/.broadcast_station/`；可用 `BROADCAST_HOME` 覆盖。
//! 日志：开发版（debug）→ 项目 logs/；打包版（release）→ exe 同级 logs/。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const DEFAULT_PORT: u16 = 45790;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Config {
    /// 本机名字（显示用，也是控制台里的设备名）
    #[serde(default)]
    pub name: String,
    /// "hub"（中心服务）| "agent"（终端）
    #[serde(default = "default_role")]
    pub role: String,
    /// agent 连接的中心地址，如 http://192.168.31.238:45790
    #[serde(default)]
    pub hub_url: String,
    /// hub 监听地址
    #[serde(default = "default_listen")]
    pub listen: String,
    /// 本机 device_id（agent 首次 join 时由 hub 分配并写回）
    #[serde(default)]
    pub device_id: String,
}

fn default_role() -> String {
    "hub".into()
}
fn default_listen() -> String {
    format!("0.0.0.0:{}", DEFAULT_PORT)
}

impl Default for Config {
    fn default() -> Self {
        Self {
            name: machine_name(),
            role: default_role(),
            hub_url: String::new(),
            listen: default_listen(),
            device_id: String::new(),
        }
    }
}

/// 配置文件夹
pub fn config_dir() -> PathBuf {
    if let Ok(v) = std::env::var("BROADCAST_HOME") {
        if !v.trim().is_empty() {
            let p = PathBuf::from(&v);
            let _ = std::fs::create_dir_all(&p);
            return p;
        }
    }
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".to_string());
    let p = PathBuf::from(home).join(".broadcast_station");
    let _ = std::fs::create_dir_all(&p);
    p
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn tools_path() -> PathBuf {
    config_dir().join("tools.json")
}

pub fn load() -> Config {
    let path = config_path();
    if !path.exists() {
        let c = Config::default();
        let _ = save(&c);
        return c;
    }
    match std::fs::read_to_string(&path) {
        // Windows PowerShell 写 UTF-8 会带 BOM，serde_json 不接受，先剥掉
        Ok(s) => serde_json::from_str(s.trim_start_matches('\u{feff}')).unwrap_or_else(|e| {
            crate::util::log(&format!("配置文件解析失败（{}），使用默认配置: {e}", path.display()));
            Config::default()
        }),
        Err(_) => Config::default(),
    }
}

pub fn save(c: &Config) -> std::io::Result<()> {
    let s = serde_json::to_string_pretty(c).unwrap_or_default();
    std::fs::write(config_path(), s)
}

/// 日志目录：debug = 项目 logs/，release = exe 同级 logs/
pub fn log_path() -> PathBuf {
    #[cfg(debug_assertions)]
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    #[cfg(not(debug_assertions))]
    let base = std::env::current_exe()
        .map(|p| p.parent().map(|d| d.to_path_buf()).unwrap_or_default())
        .unwrap_or_default();
    let dir = base.join("logs");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("broadcast_station.log")
}

pub fn machine_name() -> String {
    if cfg!(target_os = "macos") {
        std::process::Command::new("hostname")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown".into())
    } else {
        std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| "unknown".into())
    }
}

/// 本机主网卡的 IP（用来拼给别的机器用的 join 地址）。
/// 通过 UDP connect 探测路由出口，不实际发包。
pub fn primary_ip() -> String {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            let _ = s.connect("8.8.8.8:80");
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".into())
}

/// 从 "0.0.0.0:45790" 取端口
pub fn listen_port(listen: &str) -> u16 {
    listen
        .rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .unwrap_or(DEFAULT_PORT)
}
