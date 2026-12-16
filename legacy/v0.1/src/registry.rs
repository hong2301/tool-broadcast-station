//! 事件注册表：按 id 查找事件模块，供 bus / api / main 统一使用。
//! 加新事件只需在 events::all() 里加一行，这里不用改。

use crate::events::{self, Event};
use std::collections::HashMap;
use std::sync::Arc;

pub struct Registry {
    map: HashMap<String, Arc<dyn Event>>,
}

impl Registry {
    pub fn new() -> Self {
        let mut map = HashMap::new();
        for e in events::all() {
            map.insert(e.id().to_string(), e);
        }
        Self { map }
    }

    pub fn get(&self, id: &str) -> Option<&Arc<dyn Event>> {
        self.map.get(id)
    }

    pub fn map_values(&self) -> impl Iterator<Item = &Arc<dyn Event>> {
        self.map.values()
    }

    pub fn ids(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.map.keys().map(|s| s.as_str()).collect();
        v.sort();
        v
    }

    /// 所有需要发心跳的事件（当前只有 lock）
    pub fn heartbeat_events(&self) -> Vec<Arc<dyn Event>> {
        self.map.values()
            .filter(|e| e.emits_heartbeat())
            .cloned()
            .collect()
    }
}
