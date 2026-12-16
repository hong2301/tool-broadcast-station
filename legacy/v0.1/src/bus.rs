//! UDP 广播总线：只负责传输和分发，不含任何事件逻辑。
//!
//! 消息格式（JSON）：
//!   {"magic":"bcast1","from":"SUN-WINDOW","event":"lock","cmd":"set",
//!    "locked":true,"ts":1765...}
//!
//! 收到包 → 解析 → 查 Registry → 调 Event::on_receive()。
//! 加新事件只需要写 events/xxx.rs + 注册，本文件不用改。

use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config::{Config, MAGIC};
use crate::events::lock::SyncState;
use crate::events::Envelope;
use crate::registry::Registry;
use crate::state::Shared;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Msg {
    pub magic: String,
    pub from: String,
    pub event: String,
    pub cmd: String,
    pub locked: bool,
    pub ts: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn broadcast_addr(port: u16) -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::BROADCAST, port)
}

/// 发一条广播（通用，事件语义由调用方决定 locked 的含义）
pub fn send(cfg: &Config, host: &str, event: &str, cmd: &str, locked: bool) {
    let msg = Msg {
        magic: MAGIC.to_string(),
        from: host.to_string(),
        event: event.to_string(),
        cmd: cmd.to_string(),
        locked,
        ts: now_ms(),
    };
    let Ok(bytes) = serde_json::to_vec(&msg) else { return };
    let Ok(sock) = UdpSocket::bind(("0.0.0.0", 0)) else { return };
    let _ = sock.set_broadcast(true);
    let _ = sock.send_to(&bytes, broadcast_addr(cfg.port));
}

/// 收包并分发到注册表里的事件模块。
pub fn spawn_receiver(cfg: Arc<Config>, state: Arc<Shared>, registry: Arc<Registry>) {
    thread::spawn(move || {
        let sock = match UdpSocket::bind(("0.0.0.0", cfg.port)) {
            Ok(s) => s,
            Err(e) => {
                crate::log(&format!("绑定 UDP {} 失败：{e}", cfg.port));
                return;
            }
        };
        let _ = sock.set_read_timeout(Some(Duration::from_millis(500)));
        let mut buf = [0u8; 2048];

        // 每个事件独立的去重集合（只给 dedup()=true 的事件用）
        let mut seen: HashMap<String, HashSet<u64>> = HashMap::new();
        // 每个事件独立的同步状态（只给 needs_sync()=true 的事件用）
        let mut sync: HashMap<String, SyncState> = HashMap::new();
        for e in registry.map_values() {
            if e.dedup() { seen.insert(e.id().to_string(), HashSet::new()); }
            if e.needs_sync() { sync.insert(e.id().to_string(), SyncState::new()); }
        }

        loop {
            let Ok((n, _src)) = sock.recv_from(&mut buf) else { continue };
            let Ok(msg) = serde_json::from_slice::<Msg>(&buf[..n]) else { continue };
            if msg.magic != MAGIC || msg.from == state.host { continue }
            let Some(ev) = registry.get(&msg.event) else { continue };

            // 一次性动作：按 ts 去重，防重播
            if ev.dedup() {
                let set = seen.entry(msg.event.clone()).or_default();
                if !set.insert(msg.ts) { continue }
                if set.len() > 128 { set.clear(); }
            }

            // 状态同步事件：hb 只在启动窗口内对齐一次（由事件模块实现）
            if msg.cmd == "hb" && ev.needs_sync() {
                if let Some(s) = sync.get(&msg.event) {
                    if crate::events::lock::sync_from_hb(
                        &Envelope { from: msg.from.clone(), cmd: msg.cmd.clone(),
                                    locked: msg.locked }, &cfg, &state, s) {
                        continue;  // 已对齐，不用再 on_receive
                    }
                    continue;      // hb 不进 on_receive（对齐是唯一作用）
                }
            }

            let env = Envelope {
                from: msg.from.clone(),
                cmd: msg.cmd.clone(),
                locked: msg.locked,
            };
            ev.on_receive(&env, &cfg, &state);
        }
    });
}

/// 心跳：遍历所有 emits_heartbeat() 的事件，广播各自的状态。
pub fn spawn_heartbeat(cfg: Arc<Config>, state: Arc<Shared>, registry: Arc<Registry>) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(cfg.heartbeat_s.max(1)));
        for ev in registry.heartbeat_events() {
            if let Some(locked) = ev.heartbeat_state(&state) {
                let host = if cfg.host.is_empty() {
                    crate::config::machine_name()
                } else { cfg.host.clone() };
                send(&cfg, &host, ev.id(), "hb", locked);
            }
        }
    });
}
