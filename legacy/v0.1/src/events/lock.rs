//! lock 事件：键鼠锁定/解锁 + 钩子触发 + 心跳对齐。
//! 平台钩子实现在 platform/，本模块只负责事件语义。

use super::{Envelope, Event};
use crate::config::Config;
use crate::state::Shared;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

pub struct LockEvent;

/// 启动同步窗口：新进程用第一条心跳对齐状态（对齐一次后就不再跟 hb）
pub struct SyncState {
    pub done: AtomicBool,
    pub started: Instant,
}
impl SyncState {
    pub fn new() -> Self {
        Self { done: AtomicBool::new(false), started: Instant::now() }
    }
}

impl Event for LockEvent {
    fn id(&self) -> &'static str { "lock" }

    fn on_receive(&self, env: &Envelope, cfg: &Config, state: &Shared) {
        if !cfg.lock_apply { return }
        match env.cmd.as_str() {
            "set" => {
                state.set_locked(env.locked);
                crate::log(&format!("lock <- {}：{}", env.from,
                    if env.locked { "锁定" } else { "解锁" }));
                crate::platform::apply(state);
            }
            "hb" => {
                // 同步逻辑由 bus 的 SyncState 处理（这里不重复应用）
                let _ = env;
            }
            _ => {}
        }
    }

    fn on_local(&self, cfg: &Config, state: &Shared, locked: bool) -> bool {
        if cfg.lock_apply {
            state.set_locked(locked);
            crate::platform::apply(state);
        }
        true   // lock 需要广播给其他机器
    }

    fn emits_heartbeat(&self) -> bool { true }

    fn heartbeat_state(&self, state: &Shared) -> Option<bool> {
        Some(state.is_locked())
    }

    fn needs_sync(&self) -> bool { true }
}

/// 心跳对齐：启动 6 秒内第一条 hb 若与本机的状态不同，则对齐一次。
pub fn sync_from_hb(env: &Envelope, cfg: &Config, state: &Shared, sync: &SyncState) -> bool {
    if !cfg.lock_apply || sync.done.load(Ordering::SeqCst) { return false }
    if sync.started.elapsed() > std::time::Duration::from_secs(6) { return false }
    if env.cmd != "hb" { return false }
    sync.done.store(true, Ordering::SeqCst);
    if state.is_locked() != env.locked {
        state.set_locked(env.locked);
        crate::platform::apply(state);
        crate::log(&format!("lock 启动对齐 <- {}：{}", env.from,
            if env.locked { "锁定" } else { "解锁" }));
        return true;
    }
    false
}
