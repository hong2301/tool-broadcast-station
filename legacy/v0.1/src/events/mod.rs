//! 事件模块：广播站的"项目"层。
//!
//! 每个事件是一个独立模块，实现统一的 Event trait。
//! 传输层（bus）/ HTTP 层（api）只认 event id 和 trait，不关心具体事件逻辑。
//! 加新事件 = 新建 events/xxx.rs + 在 registry.rs 注册一行，其他代码不用改。

pub mod lock;

use crate::config::Config;
use crate::state::Shared;
use std::sync::Arc;

/// 一帧广播消息（传输层的通用载体，事件不关心 magic/ts 等协议细节）
#[derive(Debug, Clone)]
pub struct Envelope {
    pub from: String,
    pub cmd: String,        // "set" | "hb"
    pub locked: bool,       // lock 事件用；其他事件可忽略
}

/// 事件模块统一接口
pub trait Event: Send + Sync {
    /// 协议里的 event id（唯一，如 "lock"）
    fn id(&self) -> &'static str;

    /// 收到广播时的处理（由 bus 在去重/过滤后调用）
    fn on_receive(&self, env: &Envelope, cfg: &Config, state: &Shared);

    /// 本机主动 emit 时的执行（CLI / HTTP API 调用）
    /// 返回是否需要向网络广播（false = 纯本机操作，不入总线）
    fn on_local(&self, cfg: &Config, state: &Shared, locked: bool) -> bool;

    /// 是否参与心跳（广播状态的事件需要，一次性动作不需要）
    fn emits_heartbeat(&self) -> bool { false }

    /// 心跳要携带的状态（仅 emits_heartbeat()=true 有意义）
    fn heartbeat_state(&self, _state: &Shared) -> Option<bool> { None }

    /// 是否需要启动同步窗口（新进程用第一条心跳对齐状态）
    fn needs_sync(&self) -> bool { false }

    /// 是否按 ts 去重（一次性动作需要，状态类事件不需要）
    fn dedup(&self) -> bool { false }
}

/// 把事件模块组装成注册表（唯一需要改的"注册"位置）
pub fn all() -> Vec<Arc<dyn Event>> {
    vec![
        Arc::new(lock::LockEvent),
    ]
}
