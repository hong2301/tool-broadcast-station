//! 小工具：时间、日志、随机 id。

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn stamp() -> String {
    let secs = now_ms() / 1000;
    let local = secs + 8 * 3600; // UTC+8
    format!(
        "{:02}:{:02}:{:02}",
        (local / 3600) % 24,
        (local / 60) % 60,
        local % 60
    )
}

pub fn log(msg: &str) {
    let line = format!("[{}] {}\n", stamp(), msg);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(crate::config::log_path())
    {
        let _ = f.write_all(line.as_bytes());
    }
}

static SEQ: AtomicU64 = AtomicU64::new(0);

/// 生成 n 个 hex 字符的 id（不用于安全用途，只做标识）。
pub fn gen_id(n: usize) -> String {
    let mut out = String::with_capacity(n);
    while out.len() < n {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(now_ms());
        h.write_u64(SEQ.fetch_add(1, Ordering::Relaxed));
        h.write_u32(std::process::id());
        let v = h.finish();
        out.push_str(&format!("{:016x}", v));
    }
    out.truncate(n);
    out
}
