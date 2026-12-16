//! 配置：默认放在个人文件夹下（Windows %USERPROFILE%\.broadcast_station\，
//! macOS ~/.broadcast_station/）；可用 BROADCAST_HOME 环境变量覆盖。
//!
//! 日志位置按构建类型区分：
//!   开发版（debug）→ 项目目录 logs/
//!   打包版（release）→ exe 同级目录 logs/

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const PORT: u16 = 45790;
pub const MAGIC: &str = "bcast1";

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Config {
    /// 本机名字（广播里的 from）。空 = 自动取 hostname
    #[serde(default)]
    pub host: String,
    /// UDP 端口（三台必须一致）
    #[serde(default = "default_port")]
    pub port: u16,
    /// 是否安装本机 lock 钩子（右键+三击）。关掉则只收不发
    #[serde(default = "default_true")]
    pub lock_hook: bool,
    /// 收到 lock 事件是否应用到本机（锁键鼠）
    #[serde(default = "default_true")]
    pub lock_apply: bool,
    /// 心跳间隔秒
    #[serde(default = "default_hb")]
    pub heartbeat_s: u64,
}

fn default_port() -> u16 { PORT }
fn default_true() -> bool { true }
fn default_hb() -> u64 { 1 }

impl Default for Config {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: PORT,
            lock_hook: true,
            lock_apply: true,
            heartbeat_s: 1,
        }
    }
}

/// 配置文件夹：个人目录下 .broadcast_station（可被 BROADCAST_HOME 覆盖）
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

pub fn config_path() -> PathBuf { config_dir().join("config.json") }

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
            eprintln!("配置文件解析失败（{}），使用默认配置: {e}", path.display());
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
