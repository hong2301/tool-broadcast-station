//! 共享状态：lock 标志 + 触发手势的连击计时。钩子回调拿不到 Rust 引用，走全局单例。

use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use std::time::Instant;

pub struct Shared {
    /// 本机是否锁定
    pub locked: AtomicBool,
    /// 右键是否按住
    pub rbutton_down: AtomicBool,
    /// 最近左键点击时间点（触发窗口内）
    pub clicks: Mutex<Vec<Instant>>,
    /// 本机名字（广播用）
    pub host: String,
}

impl Shared {
    pub fn new(host: String) -> Self {
        Self {
            locked: AtomicBool::new(false),
            rbutton_down: AtomicBool::new(false),
            clicks: Mutex::new(Vec::with_capacity(4)),
            host,
        }
    }

    pub fn is_locked(&self) -> bool {
        self.locked.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn set_locked(&self, v: bool) {
        self.locked.store(v, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn toggle(&self) -> bool {
        let now = !self.is_locked();
        self.set_locked(now);
        now
    }
}
