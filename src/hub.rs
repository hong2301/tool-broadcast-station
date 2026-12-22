//! 中心服务（hub）。
//!
//! 任意一台设备都可以把自己配成 hub（`role: "hub"`），其他设备 `role: "agent"`
//! 连上来。hub 负责：
//!   - 设备注册（join / report / poll 长轮询）
//!   - 指令下发（invoke → 入队 → agent 拉走 → 回执聚合）
//!   - 内嵌浏览器控制台（`GET /`）+ SSE 事件流
//!
//! 统一指令模型：`{action, params, targets}`。各端怎么执行不在 hub 里，
//! agent 用本机 tools.json 声明的命令去跑（见 tools.rs）。

use crate::http::{Handler, Reply, Request};
use crate::util::{gen_id, log, now_ms};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

const CONSOLE_HTML: &str = include_str!("console.html");
const ICON_ICO: &[u8] = include_bytes!("assets/favicon.ico");
const ICON_16: &[u8] = include_bytes!("assets/icon-16.png");
const ICON_32: &[u8] = include_bytes!("assets/icon-32.png");
const ICON_180: &[u8] = include_bytes!("assets/icon-180.png");
const WORMHOLE_TRUST_ICON: &[u8] = include_bytes!("assets/wormhole/trust-180.png");
const LOGO_SVG: &str = include_str!("assets/logo.svg");

/// 控制台 HTML：
/// - debug 版（cargo build / cargo run）：**每次从磁盘读 `src/console.html`** → 改完刷新浏览器就生效，不用重编译
/// - release 版：编译时内嵌的那份（单 exe 部署）
fn console_html() -> Vec<u8> {
    #[cfg(debug_assertions)]
    {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/console.html");
        if let Ok(s) = std::fs::read_to_string(&p) {
            return s.into_bytes();
        }
    }
    CONSOLE_HTML.as_bytes().to_vec()
}
/// 超过这个时间没收到 poll/report 就认为离线
const ONLINE_WINDOW_MS: u64 = 25_000;
const HISTORY_MAX: usize = 100;

pub struct Hub {
    pub name: String,
    pub started: u64,
    inner: Mutex<Inner>,
    cv: Condvar,
    subs: Mutex<Vec<Sender<String>>>,
}

#[derive(Clone)]
struct Device {
    id: String,
    name: String,
    os: String,
    tools: Vec<Value>,
    last_seen: u64,
}

struct Queued {
    command_id: String,
    action: String,
    params: Value,
}

/// 进度监控：任务卡状态（持久化到 config_dir/progress.json，hub 重启不丢；
/// 只接收统一模板日志并解析出最新卡片状态，不追踪进程/文件）。
#[derive(Clone)]
struct ProgressTask {
    task: String,
    name: Option<String>,
    current: Option<f64>,
    total: Option<f64>,
    unit: String,
    status: String,
    note: String,
    last_log: Option<String>,
    last_log_at: Option<String>,
    started_at: u64,
    updated_at: u64,
    first_at: u64,
    first_current: Option<f64>,
    /// 最近日志（最多 120 条，随任务一起持久化）
    logs: VecDeque<Value>,
}

const PROGRESS_LOGS_MAX: usize = 120;
const PROGRESS_DONE_TTL_MS: u64 = 24 * 60 * 60 * 1000;

fn progress_is_done(t: &ProgressTask) -> bool {
    if t.status.eq_ignore_ascii_case("done") {
        return true;
    }
    match (t.current, t.total) {
        (Some(cur), Some(total)) => total > 0.0 && cur >= total,
        _ => false,
    }
}

fn progress_created_at(t: &ProgressTask) -> u64 {
    if t.started_at > 0 {
        t.started_at
    } else if t.first_at > 0 {
        t.first_at
    } else {
        t.updated_at
    }
}

fn progress_is_expired(t: &ProgressTask, now: u64) -> bool {
    if !progress_is_done(t) {
        return false;
    }
    let done_at = if t.updated_at > 0 { t.updated_at } else { progress_created_at(t) };
    now.saturating_sub(done_at) >= PROGRESS_DONE_TTL_MS
}

/// 删除已完成超过 24h 的任务（从持久化状态移除）
fn prune_progress_expired(inner: &mut Inner, now: u64) -> Vec<String> {
    let expired: Vec<String> = inner
        .progress
        .iter()
        .filter(|(_, t)| progress_is_expired(t, now))
        .map(|(id, _)| id.clone())
        .collect();
    if expired.is_empty() {
        return expired;
    }
    let set: std::collections::HashSet<&str> = expired.iter().map(|s| s.as_str()).collect();
    inner.progress_order.retain(|id| !set.contains(id.as_str()));
    for id in &expired {
        inner.progress.remove(id);
    }
    save_progress(inner);
    expired
}

fn num_val(x: f64) -> Value {
    if x.fract() == 0.0 && x.abs() < 9e15 {
        json!(x.round() as i64)
    } else {
        json!(x)
    }
}

fn progress_task_json(t: &ProgressTask, include_logs: bool) -> Value {
    let mut v = json!({
        "task": t.task,
        "name": t.name,
        "current": t.current.map(num_val),
        "total": t.total.map(num_val),
        "unit": t.unit,
        "status": t.status,
        "note": t.note,
        "last_log": t.last_log,
        "last_log_at": t.last_log_at,
        "started_at": t.started_at,
        "updated_at": t.updated_at,
        "first_at": t.first_at,
        "first_current": t.first_current.map(num_val),
    });
    if include_logs {
        if let Some(obj) = v.as_object_mut() {
            obj.insert("logs".to_string(), json!(t.logs));
        }
    }
    v
}

fn valid_log_ts(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 19 {
        return false;
    }
    for (i, c) in b.iter().enumerate() {
        let ok = match i {
            4 | 7 => *c == b'-',
            10 => *c == b' ',
            13 | 16 => *c == b':',
            _ => c.is_ascii_digit(),
        };
        if !ok {
            return false;
        }
    }
    true
}

struct ParsedLogLine {
    ts: String,
    level: String,
    task: String,
    plain: Option<String>,
    progress: Option<Value>,
    json_task: Option<String>,
    log_override: Option<String>,
    at_ms: Option<u64>,
}

/// 统一日志模板：`YYYY-MM-DD HH:MM:SS LEVEL <task>: <message>`
/// 特例：message = `PROGRESS {json}`（JSON 字段：current[,total,unit,status,note,name,task]）
fn parse_progress_line(line: &str) -> Option<ParsedLogLine> {
    let s = line.trim_end_matches(['\r', '\n']);
    if s.len() < 24 || !valid_log_ts(&s[..19]) {
        return None;
    }
    let rest = s[19..].strip_prefix(' ')?.trim_start();
    let mut parts = rest.splitn(2, ' ');
    let level = parts.next()?.to_ascii_uppercase();
    if !matches!(level.as_str(), "INFO" | "WARN" | "WARNING" | "ERROR" | "DEBUG" | "TRACE") {
        return None;
    }
    let after = parts.next()?.trim_start();
    let (scope, msg) = after.split_once(':')?;
    let scope = scope.trim();
    if scope.is_empty() {
        return None;
    }
    let msg = msg.trim_start();
    if let Some(restj) = msg.strip_prefix("PROGRESS") {
        if restj.is_empty() || restj.starts_with(char::is_whitespace) {
            let v: Value = serde_json::from_str(restj.trim()).ok()?;
            if !v.is_object() || v.get("current").and_then(|x| x.as_f64()).is_none() {
                return None;
            }
            let json_task = v
                .get("task")
                .and_then(|x| x.as_str())
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty());
            return Some(ParsedLogLine {
                ts: s[..19].to_string(),
                level,
                task: scope.to_string(),
                plain: None,
                progress: Some(v),
                json_task,
                log_override: None,
                at_ms: None,
            });
        }
    }
    Some(ParsedLogLine {
        ts: s[..19].to_string(),
        level,
        task: scope.to_string(),
        plain: Some(msg.to_string()),
        progress: None,
        json_task: None,
        log_override: None,
        at_ms: None,
    })
}

#[derive(Default)]
struct Inner {
    devices: HashMap<String, Device>,
    queues: HashMap<String, VecDeque<Queued>>,
    /// command_id -> 记录（含聚合中的 results）
    records: HashMap<String, Value>,
    /// 历史顺序（新在前），只存 command_id
    order: VecDeque<String>,
    /// 控制台“记忆”：action -> { params, targets, at }（最后一次调用的值）
    last: HashMap<String, Value>,
    /// 每台设备最后一次成功的参数："device_id::action" -> params
    device_last: HashMap<String, Value>,
    /// 上一次广播给控制台的在线状态快照（用于避免每次心跳都广播/重渲染）
    last_online: HashMap<String, bool>,
    /// 进度监控任务状态（落盘 progress.json，重启恢复）
    progress: HashMap<String, ProgressTask>,
    progress_order: Vec<String>,
    /// 已在进度监控里删除的任务 id；后续上报忽略（直到 hub 重启）
    progress_dismissed: std::collections::HashSet<String>,
}

fn state_path() -> std::path::PathBuf {
    crate::config::config_dir().join("hub_state.json")
}

/// 操作日志文件（JSONL，按条追加；每次变更追加一份，加载时同 command_id 取最后一条）
fn oplog_path() -> std::path::PathBuf {
    crate::config::config_dir().join("logs").join("oplog.jsonl")
}

/// 黑板（记事本）文本持久化
fn blackboard_path() -> std::path::PathBuf {
    crate::config::config_dir().join("blackboard.txt")
}

/// 进度监控任务卡持久化
fn progress_path() -> std::path::PathBuf {
    crate::config::config_dir().join("progress.json")
}

/// 虫洞：项目链接列表
fn wormhole_path() -> std::path::PathBuf {
    crate::config::config_dir().join("wormhole.json")
}

fn default_wormhole_links() -> Vec<Value> {
    vec![json!({
        "name": "信任名单",
        "url": "http://100.127.42.20:8767/",
        "icon": "/api/wormhole/icon/trust"
    })]
}

fn load_wormhole_links() -> Vec<Value> {
    let Ok(s) = std::fs::read_to_string(wormhole_path()) else {
        return default_wormhole_links();
    };
    let Ok(v) = serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')) else {
        return Vec::new();
    };
    let arr = v
        .get("links")
        .and_then(|x| x.as_array())
        .or_else(|| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for item in arr {
        let name = item.get("name").and_then(|x| x.as_str()).unwrap_or("").trim();
        let url = item.get("url").and_then(|x| x.as_str()).unwrap_or("").trim();
        if name.is_empty() || url.is_empty() {
            continue;
        }
        let icon = item.get("icon").and_then(|x| x.as_str()).unwrap_or("").trim();
        let desc = item.get("desc").and_then(|x| x.as_str()).unwrap_or("").trim();
        out.push(json!({"name": name, "url": url, "icon": icon, "desc": desc}));
    }
    out
}

fn save_progress(inner: &Inner) {
    let p = progress_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tasks: Vec<Value> = inner
        .progress_order
        .iter()
        .filter_map(|id| inner.progress.get(id))
        .map(|t| progress_task_json(t, true))
        .collect();
    let v = json!({"version": 1, "tasks": tasks});
    match serde_json::to_string_pretty(&v) {
        Ok(s) => {
            if let Err(e) = std::fs::write(&p, s) {
                log(&format!("写 progress.json 失败: {e}"));
            }
        }
        Err(e) => log(&format!("序列化 progress.json 失败: {e}")),
    }
}

fn load_progress() -> (HashMap<String, ProgressTask>, Vec<String>) {
    let mut tasks: HashMap<String, ProgressTask> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let Ok(s) = std::fs::read_to_string(progress_path()) else {
        return (tasks, order);
    };
    let Ok(v) = serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')) else {
        return (tasks, order);
    };
    let now = now_ms();
    if let Some(arr) = v.get("tasks").and_then(|x| x.as_array()) {
        for tv in arr {
            let Some(id) = tv
                .get("task")
                .and_then(|x| x.as_str())
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
            else {
                continue;
            };
            if tasks.contains_key(&id) {
                continue;
            }
            let logs: VecDeque<Value> = tv
                .get("logs")
                .and_then(|x| x.as_array())
                .map(|a| {
                    let start = a.len().saturating_sub(PROGRESS_LOGS_MAX);
                    a[start..].iter().cloned().collect()
                })
                .unwrap_or_default();
            let t = ProgressTask {
                task: id.clone(),
                name: tv.get("name").and_then(|x| x.as_str()).map(|x| x.to_string()),
                current: tv.get("current").and_then(|x| x.as_f64()),
                total: tv.get("total").and_then(|x| x.as_f64()),
                unit: tv.get("unit").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                status: tv.get("status").and_then(|x| x.as_str()).unwrap_or("running").to_string(),
                note: tv.get("note").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                last_log: tv.get("last_log").and_then(|x| x.as_str()).map(|x| x.to_string()),
                last_log_at: tv.get("last_log_at").and_then(|x| x.as_str()).map(|x| x.to_string()),
                started_at: tv.get("started_at").and_then(|x| x.as_u64()).unwrap_or(now),
                updated_at: tv.get("updated_at").and_then(|x| x.as_u64()).unwrap_or(now),
                first_at: tv.get("first_at").and_then(|x| x.as_u64()).unwrap_or(now),
                first_current: tv.get("first_current").and_then(|x| x.as_f64()),
                logs,
            };
            order.push(id.clone());
            tasks.insert(id, t);
        }
    }
    (tasks, order)
}

fn load_oplog() -> (HashMap<String, Value>, VecDeque<String>) {
    let mut recs: HashMap<String, Value> = HashMap::new();
    if let Ok(s) = std::fs::read_to_string(oplog_path()) {
        for line in s.lines() {
            let line = line.trim();
            if line.is_empty() { continue; }
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                if let Some(id) = v.get("command_id").and_then(|x| x.as_str()) {
                    recs.insert(id.to_string(), v);
                }
            }
        }
    }
    let mut order: Vec<String> = recs.keys().cloned().collect();
    order.sort_by(|a, b| {
        let ta = recs.get(a).and_then(|r| r.get("at")).and_then(|x| x.as_u64()).unwrap_or(0);
        let tb = recs.get(b).and_then(|r| r.get("at")).and_then(|x| x.as_u64()).unwrap_or(0);
        tb.cmp(&ta)
    });
    if order.len() > HISTORY_MAX { order.truncate(HISTORY_MAX); }
    let keep: std::collections::HashSet<String> = order.iter().cloned().collect();
    recs.retain(|k, _| keep.contains(k));
    (recs, VecDeque::from(order))
}

fn append_oplog(rec: &Value) {
    let p = oplog_path();
    if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        use std::io::Write;
        let _ = writeln!(f, "{}", rec);
    }
}

impl Inner {
    fn load_state(path: &std::path::Path) -> (HashMap<String, Value>, HashMap<String, Value>) {
        let empty = (HashMap::new(), HashMap::new());
        let Ok(s) = std::fs::read_to_string(path) else {
            return empty;
        };
        let Ok(v) = serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')) else {
            return empty;
        };
        let parse = |k: &str| -> HashMap<String, Value> {
            v.get(k)
                .and_then(|x| x.as_object())
                .map(|o| o.iter().map(|(a, b)| (a.clone(), b.clone())).collect())
                .unwrap_or_default()
        };
        (parse("last"), parse("device_last"))
    }
}

impl Hub {
    pub fn new(name: &str) -> Arc<Hub> {
        let (last, device_last) = Inner::load_state(&state_path());
        let (records, order) = load_oplog();
        let (progress, progress_order) = load_progress();
        let inner = Inner {
            last,
            device_last,
            records,
            order,
            progress,
            progress_order,
            ..Inner::default()
        };
        #[cfg(debug_assertions)]
        log("debug 构建：控制台 HTML 从 src/console.html 实时读取（改完刷新即可，不用重编译）");
        Arc::new(Hub {
            name: name.to_string(),
            started: now_ms(),
            inner: Mutex::new(inner),
            cv: Condvar::new(),
            subs: Mutex::new(Vec::new()),
        })
    }

    /// 把“记忆”落盘（hub_state.json），并推给控制台
    fn save_and_push_state(&self, last: &HashMap<String, Value>, device_last: &HashMap<String, Value>) {
        let v = json!({"last": last, "device_last": device_last});
        if let Err(e) = std::fs::write(state_path(), serde_json::to_string_pretty(&v).unwrap_or_default()) {
            log(&format!("写 hub_state.json 失败: {e}"));
        }
        self.broadcast(&json!({"type": "state", "last": last, "device_last": device_last}));
    }

    pub fn handler(self: &Arc<Hub>) -> Handler {
        let me = self.clone();
        Arc::new(move |req| me.route(req))
    }

    fn route(&self, req: &Request) -> Reply {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/") | ("GET", "/console") => {
                Reply::Bytes(200, "text/html; charset=utf-8", console_html())
            }
            ("GET", "/favicon.ico") | ("GET", "/icon.ico") => {
                Reply::Bytes(200, "image/x-icon", ICON_ICO.to_vec())
            }
            ("GET", "/icon-16.png") => Reply::Bytes(200, "image/png", ICON_16.to_vec()),
            ("GET", "/icon-32.png") => Reply::Bytes(200, "image/png", ICON_32.to_vec()),
            ("GET", "/icon-180.png") | ("GET", "/apple-touch-icon.png") => {
                Reply::Bytes(200, "image/png", ICON_180.to_vec())
            }
            ("GET", "/logo.svg") => {
                Reply::Bytes(200, "image/svg+xml", LOGO_SVG.as_bytes().to_vec())
            }
            ("GET", "/api/wormhole/icon/trust") => {
                Reply::Bytes(200, "image/png", WORMHOLE_TRUST_ICON.to_vec())
            }
            ("GET", "/api/wormhole") => self.get_wormhole(),
            ("POST", "/api/wormhole") => self.set_wormhole(req),
            ("GET", "/api/status") => self.status(),
            ("GET", "/api/presets") => self.presets_manifest(),
            ("GET", "/api/presets/file") => self.preset_file(req),
            ("GET", "/api/devices") => {
                let inner = self.inner.lock().unwrap();
                Reply::Json(200, json!({"ok": true, "devices": devices_json(&inner, now_ms())}))
            }
            ("GET", "/api/state") => {
                let inner = self.inner.lock().unwrap();
                Reply::Json(200, json!({"ok": true, "last": inner.last, "device_last": inner.device_last}))
            }
            ("GET", "/api/history") => {
                let inner = self.inner.lock().unwrap();
                let list: Vec<Value> = inner
                    .order
                    .iter()
                    .filter_map(|id| inner.records.get(id).cloned())
                    .collect();
                Reply::Json(200, json!({"ok": true, "history": list}))
            }
            ("GET", "/api/events") => {
                let (tx, rx) = channel();
                self.subs.lock().unwrap().push(tx);
                Reply::Sse(rx)
            }
            ("POST", "/api/join") => self.join(req),
            ("POST", "/api/agent/report") => self.report(req),
            ("GET", "/api/agent/poll") => self.poll(req),
            ("POST", "/api/agent/result") => self.result(req),
            ("POST", "/api/actions/invoke") => self.invoke(req),
            ("POST", "/api/selection") => self.set_selection(req),
            ("GET", "/api/blackboard") => self.get_blackboard(),
            ("POST", "/api/blackboard") => self.set_blackboard(req),
            ("POST", "/api/blackboard/append") => self.append_blackboard(req),
            ("GET", "/api/progress") => self.get_progress(),
            ("POST", "/api/progress") => self.progress_log(req),
            ("POST", "/api/progress/log") => self.progress_log(req),
            ("POST", "/api/progress/delete") => self.delete_progress(req),
            _ => Reply::Json(404, json!({"ok": false, "error": "not_found"})),
        }
    }

    /// 虫洞：项目链接列表（文件 <config_dir>/wormhole.json，缺省时返回内置的信任名单）
    fn get_wormhole(&self) -> Reply {
        Reply::Json(200, json!({"ok": true, "links": load_wormhole_links()}))
    }

    fn set_wormhole(&self, req: &Request) -> Reply {
        let v = req.json().unwrap_or(json!({}));
        let arr = v
            .get("links")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let mut links: Vec<Value> = Vec::new();
        for item in arr {
            let name = item.get("name").and_then(|x| x.as_str()).unwrap_or("").trim();
            let url = item.get("url").and_then(|x| x.as_str()).unwrap_or("").trim();
            if name.is_empty() || url.is_empty() {
                continue;
            }
            let icon = item.get("icon").and_then(|x| x.as_str()).unwrap_or("").trim();
            let desc = item.get("desc").and_then(|x| x.as_str()).unwrap_or("").trim();
            links.push(json!({"name": name, "url": url, "icon": icon, "desc": desc}));
        }
        let p = wormhole_path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let body = serde_json::to_string_pretty(&json!({"links": links})).unwrap_or_default();
        if let Err(e) = std::fs::write(&p, body) {
            return Reply::Json(500, json!({"ok": false, "error": e.to_string()}));
        }
        self.broadcast(&json!({"type": "wormhole", "links": links}));
        Reply::Json(200, json!({"ok": true, "links": links}))
    }

    /// 中心服务提供预设音频资源清单（资源来自中心 exe 内嵌的 audio.play/presets）
    fn presets_manifest(&self) -> Reply {
        let list: Vec<Value> = crate::tools::preset_files()
            .into_iter()
            .enumerate()
            .map(|(i, (file, bytes))| {
                json!({
                    "index": i + 1,
                    "file": file,
                    "name": crate::tools::preset_display_name(&file),
                    "size": bytes.len()
                })
            })
            .collect();
        Reply::Json(200, json!({"ok": true, "presets": list}))
    }

    /// 中心服务按文件名返回预设音频资源字节（供没有缓存的终端拉取）
    fn preset_file(&self, req: &Request) -> Reply {
        let name = req.query_get("name").unwrap_or_default();
        for (file, bytes) in crate::tools::preset_files() {
            if file == name {
                let ctype = match file.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()) {
                    Some(e) if e == "mp3" => "audio/mpeg",
                    Some(e) if e == "m4a" => "audio/mp4",
                    Some(e) if e == "ogg" => "audio/ogg",
                    Some(e) if e == "aac" => "audio/aac",
                    Some(e) if e == "flac" => "audio/flac",
                    _ => "audio/wav",
                };
                return Reply::Bytes(200, ctype, bytes.to_vec());
            }
        }
        Reply::Json(404, json!({"ok": false, "error": "not_found"}))
    }

    fn status(&self) -> Reply {
        let inner = self.inner.lock().unwrap();
        let now = now_ms();
        let total = inner.devices.len();
        let online = inner
            .devices
            .values()
            .filter(|d| now.saturating_sub(d.last_seen) < ONLINE_WINDOW_MS)
            .count();
        Reply::Json(
            200,
            json!({
                "ok": true, "role": "hub", "name": self.name,
                "version": env!("CARGO_PKG_VERSION"),
                "devices": total, "online": online,
                "uptime_s": (now - self.started) / 1000
            }),
        )
    }

    fn broadcast(&self, ev: &Value) {
        let s = ev.to_string();
        let mut subs = self.subs.lock().unwrap();
        subs.retain(|tx| tx.send(s.clone()).is_ok());
    }

    fn broadcast_devices(&self) {
        let ev = {
            let mut inner = self.inner.lock().unwrap();
            let now = now_ms();
            let snap: HashMap<String, bool> = inner
                .devices
                .iter()
                .map(|(k, d)| (k.clone(), now.saturating_sub(d.last_seen) < ONLINE_WINDOW_MS))
                .collect();
            inner.last_online = snap;
            json!({"type": "devices", "devices": devices_json(&inner, now)})
        };
        self.broadcast(&ev);
    }

    // ---- join / report ---------------------------------------------------

    fn join(&self, req: &Request) -> Reply {
        let v = req.json().unwrap_or(json!({}));
        let mut id = str_field(&v, "device_id");
        if id.is_empty() {
            id = gen_id(12);
        }
        let name = {
            let n = str_field(&v, "name");
            if n.is_empty() { "unnamed".to_string() } else { n }
        };
        let os = str_field(&v, "os");
        let tools = v.get("tools").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        {
            let mut inner = self.inner.lock().unwrap();
            inner.devices.insert(
                id.clone(),
                Device { id: id.clone(), name: name.clone(), os, tools, last_seen: now_ms() },
            );
        }
        log(&format!("设备加入: {} ({})", name, id));
        self.broadcast_devices();
        Reply::Json(200, json!({"ok": true, "device_id": id, "hub": self.name}))
    }

    fn report(&self, req: &Request) -> Reply {
        let v = req.json().unwrap_or(json!({}));
        let id = str_field(&v, "device_id");
        let now = now_ms();
        let changed = {
            let mut inner = self.inner.lock().unwrap();
            let Some(d) = inner.devices.get_mut(&id) else {
                return Reply::Json(409, json!({"ok": false, "error": "unknown_device"}));
            };
            let mut changed = false;
            let n = str_field(&v, "name");
            if !n.is_empty() && d.name != n {
                d.name = n;
                changed = true;
            }
            let o = str_field(&v, "os");
            if !o.is_empty() && d.os != o {
                d.os = o;
                changed = true;
            }
            if let Some(t) = v.get("tools").and_then(|x| x.as_array()) {
                if &d.tools != t {
                    d.tools = t.clone();
                    changed = true;
                }
            }
            d.last_seen = now;
            // 只有真正变化（名字/os/工具/任意设备在线状态翻转）才广播，避免 8s 心跳引发全量重渲染
            let online: HashMap<String, bool> = inner
                .devices
                .iter()
                .map(|(k, d)| (k.clone(), now.saturating_sub(d.last_seen) < ONLINE_WINDOW_MS))
                .collect();
            changed || online != inner.last_online
        };
        if changed {
            self.broadcast_devices();
        }
        Reply::Json(200, json!({"ok": true}))
    }

    // ---- 长轮询取指令 ----------------------------------------------------

    fn poll(&self, req: &Request) -> Reply {
        let did = req.query_get("device_id").unwrap_or_default();
        let wait: u64 = req
            .query_get("wait")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(10)
            .min(30);
        let deadline = now_ms() + wait * 1000;

        let mut inner = self.inner.lock().unwrap();
        if !inner.devices.contains_key(&did) {
            return Reply::Json(409, json!({"ok": false, "error": "unknown_device"}));
        }
        loop {
            let now = now_ms();
            if let Some(d) = inner.devices.get_mut(&did) {
                d.last_seen = now;
            }
            let cmds: Vec<Value> = inner
                .queues
                .get_mut(&did)
                .map(|q| {
                    q.drain(..)
                        .map(|c| json!({"command_id": c.command_id, "action": c.action, "params": c.params}))
                        .collect()
                })
                .unwrap_or_default();
            if !cmds.is_empty() {
                return Reply::Json(200, json!({"ok": true, "commands": cmds}));
            }
            if now >= deadline {
                return Reply::Json(200, json!({"ok": true, "commands": []}));
            }
            let (g, _) = self
                .cv
                .wait_timeout(inner, Duration::from_millis((deadline - now).min(1000)))
                .unwrap();
            inner = g;
        }
    }

    /// 控制台终端选择记忆（包含“清空”状态）：写进 hub_state.json 的 last["__selection"]
    fn set_selection(&self, req: &Request) -> Reply {
        let v = req.json().unwrap_or(json!({}));
        let targets: Vec<Value> = v
            .get("targets")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let (last, dl) = {
            let mut inner = self.inner.lock().unwrap();
            inner.last.insert(
                "__selection".to_string(),
                json!({"params": {}, "targets": targets, "at": now_ms()}),
            );
            (inner.last.clone(), inner.device_last.clone())
        };
        self.save_and_push_state(&last, &dl);
        Reply::Json(200, json!({"ok": true}))
    }

    /// 进度监控：读取当前任务卡列表（来自持久化状态）
    fn get_progress(&self) -> Reply {
        let now = now_ms();
        let (tasks, removed) = {
            let mut inner = self.inner.lock().unwrap();
            let removed = prune_progress_expired(&mut inner, now);
            let mut list: Vec<&ProgressTask> = inner
                .progress_order
                .iter()
                .filter_map(|id| inner.progress.get(id))
                .collect();
            // 按创建时间降序（最新在前）；已完成的任务排到最后
            list.sort_by(|a, b| {
                let ad = progress_is_done(a);
                let bd = progress_is_done(b);
                ad.cmp(&bd)
                    .then(progress_created_at(b).cmp(&progress_created_at(a)))
                    .then(b.updated_at.cmp(&a.updated_at))
                    .then(a.task.cmp(&b.task))
            });
            let tasks: Vec<Value> = list.into_iter().map(|t| progress_task_json(t, true)).collect();
            (tasks, removed)
        };
        for id in removed {
            self.broadcast(&json!({"type": "progress_remove", "task": id}));
        }
        Reply::Json(200, json!({"ok": true, "tasks": tasks}))
    }

    fn apply_progress_line(&self, parsed: ParsedLogLine) {
        let id = parsed.json_task.clone().unwrap_or_else(|| parsed.task.clone());
        let now = now_ms();
        let removed = {
            let mut inner = self.inner.lock().unwrap();
            prune_progress_expired(&mut inner, now)
        };
        for rid in removed {
            self.broadcast(&json!({"type": "progress_remove", "task": rid}));
        }
        let at_ms = parsed.at_ms.unwrap_or(now);
        let log_entry = match &parsed.log_override {
            Some(m) => json!({
                "at": parsed.ts.clone(), "at_ms": at_ms, "level": parsed.level.clone(),
                "msg": m, "progress": false
            }),
            None => match &parsed.progress {
                Some(js) => json!({
                    "at": parsed.ts.clone(), "at_ms": at_ms, "level": parsed.level.clone(),
                    "msg": format!("PROGRESS {}", js), "progress": true
                }),
                None => json!({
                    "at": parsed.ts.clone(), "at_ms": at_ms, "level": parsed.level.clone(),
                    "msg": parsed.plain.clone().unwrap_or_default(), "progress": false
                }),
            },
        };
        let task_json = {
            let mut inner = self.inner.lock().unwrap();
            if inner.progress_dismissed.contains(&id) {
                return;
            }
            let is_new = !inner.progress.contains_key(&id);
            if is_new {
                inner.progress_order.push(id.clone());
            }
            let entry = inner.progress.entry(id.clone()).or_insert_with(|| ProgressTask {
                task: id.clone(),
                name: None,
                current: None,
                total: None,
                unit: String::new(),
                status: "running".to_string(),
                note: String::new(),
                last_log: None,
                last_log_at: None,
                started_at: now,
                updated_at: now,
                first_at: now,
                first_current: None,
                logs: VecDeque::new(),
            });
            entry.updated_at = now;
            entry.logs.push_back(log_entry.clone());
            while entry.logs.len() > PROGRESS_LOGS_MAX {
                entry.logs.pop_front();
            }
            if let Some(js) = parsed.progress {
                let current = js.get("current").and_then(|x| x.as_f64());
                let total = js.get("total").and_then(|x| x.as_f64());
                let new_status = js
                    .get("status")
                    .and_then(|x| x.as_str())
                    .unwrap_or("running")
                    .to_string();
                let prev_running = entry.status == "running";
                if let Some(n) = js.get("name").and_then(|x| x.as_str()) {
                    if !n.is_empty() {
                        entry.name = Some(n.to_string());
                    }
                }
                if new_status == "running" && !prev_running {
                    // 重新开始运行：重置速率/ETA 基线
                    entry.started_at = now;
                    entry.first_at = now;
                    entry.first_current = current;
                }
                if entry.first_current.is_none() {
                    entry.first_current = current;
                    entry.first_at = now;
                }
                if let Some(c) = current {
                    entry.current = Some(c);
                }
                entry.total = total;
                if let Some(unit) = js.get("unit").and_then(|x| x.as_str()) {
                    entry.unit = unit.to_string();
                }
                if let Some(note) = js.get("note").and_then(|x| x.as_str()) {
                    entry.note = note.to_string();
                }
                entry.status = new_status;
            } else if let Some(msg) = parsed.plain {
                entry.last_log = Some(msg);
                entry.last_log_at = Some(parsed.ts);
                if !is_new && entry.status == "done" {
                    entry.status = "running".to_string();
                    entry.started_at = now;
                    entry.first_at = now;
                    entry.first_current = None;
                }
            }
            let task_json = progress_task_json(entry, false);
            save_progress(&inner);
            task_json
        };
        self.broadcast(&json!({"type": "progress", "task": task_json, "log": log_entry}));
    }

    /// 进度监控：接收统一模板日志行（JSON `{line}`/`{lines}` 或原始文本行）
    fn progress_log(&self, req: &Request) -> Reply {
        let body = req.body.trim();
        let mut lines: Vec<String> = Vec::new();
        if body.starts_with('{') {
            match serde_json::from_str::<Value>(body) {
                Ok(v) => {
                    if let Some(arr) = v.get("lines").and_then(|x| x.as_array()) {
                        for x in arr {
                            if let Some(s) = x.as_str() {
                                lines.push(s.to_string());
                            }
                        }
                    } else if let Some(s) = v.get("line").and_then(|x| x.as_str()) {
                        lines.push(s.to_string());
                    } else if v.get("task").and_then(|x| x.as_str()).map(|s| !s.trim().is_empty()).unwrap_or(false) {
                        return self.progress_report(&v);
                    } else {
                        return Reply::Json(400, json!({"ok": false, "error": "missing_line"}));
                    }
                }
                Err(_) => return Reply::Json(400, json!({"ok": false, "error": "bad_json"})),
            }
        } else {
            for l in req.body.lines() {
                if !l.trim().is_empty() {
                    lines.push(l.to_string());
                }
            }
        }
        let mut accepted = 0usize;
        let mut ignored = 0usize;
        for l in lines {
            if l.trim().is_empty() {
                continue;
            }
            match parse_progress_line(&l) {
                Some(p) => {
                    self.apply_progress_line(p);
                    accepted += 1;
                }
                None => ignored += 1,
            }
        }
        if accepted == 0 && ignored > 0 {
            return Reply::Json(400, json!({"ok": false, "error": "invalid_line", "accepted": 0, "ignored": ignored}));
        }
        Reply::Json(200, json!({"ok": true, "accepted": accepted, "ignored": ignored}))
    }

    /// 进度监控：删除任务卡片（从持久化状态移除，并忽略该任务后续上报直到 hub 重启）
    fn delete_progress(&self, req: &Request) -> Reply {
        let v = req.json().unwrap_or(json!({}));
        let task = str_field(&v, "task");
        if task.is_empty() {
            return Reply::Json(400, json!({"ok": false, "error": "missing_task"}));
        }
        {
            let mut inner = self.inner.lock().unwrap();
            inner.progress.remove(&task);
            inner.progress_order.retain(|x| x != &task);
            inner.progress_dismissed.insert(task.clone());
            save_progress(&inner);
        }
        self.broadcast(&json!({"type": "progress_remove", "task": task}));
        Reply::Json(200, json!({"ok": true, "task": task}))
    }

    /// 进度监控：单个 JSON 汇报（一次 API 一次上报；PROGRESS 字段 + 可选 log 文本）
    fn progress_report(&self, v: &Value) -> Reply {
        let task = v.get("task").and_then(|x| x.as_str()).map(|s| s.trim().to_string()).unwrap_or_default();
        if task.is_empty() {
            return Reply::Json(400, json!({"ok": false, "error": "missing_task"}));
        }
        let current = match v.get("current").and_then(|x| x.as_f64()) {
            Some(c) => c,
            None => return Reply::Json(400, json!({"ok": false, "error": "invalid_current"})),
        };
        let ts = v.get("ts").and_then(|x| x.as_str()).map(|s| s.trim()).filter(|s| valid_log_ts(s)).unwrap_or("").to_string();
        let level = v.get("level").and_then(|x| x.as_str()).map(|s| s.trim().to_ascii_uppercase()).filter(|s| !s.is_empty()).unwrap_or_else(|| "INFO".to_string());
        let log_override = v.get("log").or_else(|| v.get("message")).or_else(|| v.get("msg"))
            .and_then(|x| x.as_str()).map(|s| s.to_string()).filter(|s| !s.is_empty())
            .or_else(|| v.get("note").and_then(|x| x.as_str()).map(|s| s.to_string()).filter(|s| !s.is_empty()));
        let mut prog = v.clone();
        if let Some(obj) = prog.as_object_mut() {
            obj.insert("current".to_string(), json!(current));
        }
        let parsed = ParsedLogLine {
            ts,
            level,
            task: task.clone(),
            plain: None,
            progress: Some(prog),
            json_task: Some(task.clone()),
            log_override,
            at_ms: Some(now_ms()),
        };
        self.apply_progress_line(parsed);
        Reply::Json(200, json!({"ok": true, "task": task}))
    }

    /// 黑板：读当前文本
    fn get_blackboard(&self) -> Reply {
        let text = std::fs::read_to_string(blackboard_path()).unwrap_or_default();
        Reply::Json(200, json!({"ok": true, "text": text}))
    }

    /// 黑板：写入文本（落盘 + SSE 广播给其他控制台）
    fn set_blackboard(&self, req: &Request) -> Reply {
        let v = req.json().unwrap_or(json!({}));
        let text = v.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let p = blackboard_path();
        let err = {
            let _g = self.inner.lock().unwrap();
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            std::fs::write(&p, &text).err().map(|e| e.to_string())
        };
        if let Some(e) = err {
            return Reply::Json(500, json!({"ok": false, "error": e}));
        }
        self.broadcast(&json!({"type": "blackboard", "op": "replace", "text": text}));
        Reply::Json(200, json!({"ok": true, "text": text}))
    }

    /// 黑板：追加文本到末尾（自动补一个换行分隔；落盘 + SSE 广播）
    fn append_blackboard(&self, req: &Request) -> Reply {
        let v = req.json().unwrap_or(json!({}));
        let raw = v.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let p = blackboard_path();
        let res: Result<(String, String), String> = {
            let _g = self.inner.lock().unwrap();
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let cur = std::fs::read_to_string(&p).unwrap_or_default();
            let sep = if !raw.is_empty()
                && !cur.is_empty()
                && !cur.ends_with('\n')
                && !raw.starts_with('\n')
            {
                "\n"
            } else {
                ""
            };
            let added = format!("{}{}", sep, raw);
            let new_text = format!("{}{}", cur, added);
            std::fs::write(&p, &new_text)
                .map(|_| (new_text, added))
                .map_err(|e| e.to_string())
        };
        match res {
            Ok((new_text, added)) => {
                if !added.is_empty() {
                    self.broadcast(&json!({"type": "blackboard", "op": "append", "added": added, "text": new_text}));
                }
                Reply::Json(200, json!({"ok": true, "text": new_text}))
            }
            Err(e) => Reply::Json(500, json!({"ok": false, "error": e})),
        }
    }

    fn result(&self, req: &Request) -> Reply {
        let v = req.json().unwrap_or(json!({}));
        let cid = str_field(&v, "command_id");
        let did = str_field(&v, "device_id");
        // 统一结果结构 { code, msg, result }（兼容只发 ok 的旧格式）
        let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or_else(|| {
            if v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false) { 0 } else { 1 }
        });
        let ok = code == 0;
        let mut msg = str_field(&v, "msg");
        if msg.is_empty() {
            msg = str_field(&v, "error");
        }
        if msg.is_empty() {
            msg = str_field(&v, "output");
        }
        let result = v.get("result").cloned().unwrap_or(Value::Null);
        let ms = v.get("ms").and_then(|x| x.as_u64()).unwrap_or(0);

        let (rec_ev, state_snap) = {
            let mut inner = self.inner.lock().unwrap();
            let dname = inner
                .devices
                .get(&did)
                .map(|d| d.name.clone())
                .unwrap_or_else(|| did.clone());
            let item = json!({
                "device_id": did, "name": dname, "ok": ok,
                "code": code, "msg": msg, "result": result, "ms": ms
            });
            // 成功的结果 → 记住这台设备这个参数的最后一个值（控制台展示用）；quiet 不记
            let quiet = inner
                .records
                .get(&cid)
                .and_then(|r| r.get("quiet"))
                .and_then(|x| x.as_bool())
                .unwrap_or(false);
            let mut action_opt: Option<String> = None;
            let mut params_opt: Option<Value> = None;
            if !quiet {
                if let Some(rec) = inner.records.get(&cid) {
                    action_opt = rec.get("action").and_then(|x| x.as_str()).map(|s| s.to_string());
                    params_opt = rec.get("params").cloned();
                }
            }
            let rec_ev = {
                let pushed = inner.records.get_mut(&cid).map(|rec| {
                    if let Some(arr) = rec.get_mut("results").and_then(|x| x.as_array_mut()) {
                        arr.push(item);
                    }
                    rec.clone()
                });
                // quiet 查询仍要落进 results（等待方靠它唤醒），但不推 SSE
                if quiet { None } else { pushed }
            };
            let mut snap = None;
            if ok {
                if let (Some(a), Some(p)) = (action_opt, params_opt) {
                    inner.device_last.insert(format!("{did}::{a}"), p);
                    snap = Some((inner.last.clone(), inner.device_last.clone()));
                }
            }
            (rec_ev, snap)
        };
        self.cv.notify_all();
        if let Some((last, dl)) = state_snap {
            self.save_and_push_state(&last, &dl);
        }
        if let Some(rec) = rec_ev {
            append_oplog(&rec);
            self.broadcast(&json!({"type": "command", "record": rec}));
        }
        Reply::Json(200, json!({"ok": true}))
    }

    // ---- 统一指令入口 ----------------------------------------------------

    fn invoke(&self, req: &Request) -> Reply {
        let v = req.json().unwrap_or(json!({}));
        let action = str_field(&v, "action");
        if action.is_empty() {
            return Reply::Json(400, json!({"ok": false, "error": "missing action"}));
        }
        let params = v.get("params").cloned().unwrap_or(json!({}));
        let wait_ms = v.get("wait_ms").and_then(|x| x.as_u64()).unwrap_or(3000).min(30_000);
        let targets = v.get("targets").cloned().unwrap_or(json!("all"));
        let cmd_id = gen_id(16);
        let now = now_ms();
        // quiet=true：查询型动作（如 display.screens），不计入历史/记忆、不推 SSE
        let quiet = v.get("quiet").and_then(|x| x.as_bool()).unwrap_or(false);

        let (expect, rec, state_snap) = {
            let mut inner = self.inner.lock().unwrap();

            // targets 解析：id 或 name，都能认
            let mut ids: Vec<String> = Vec::new();
            let resolve = |inner: &Inner, s: &str| -> String {
                if inner.devices.contains_key(s) {
                    return s.to_string();
                }
                if let Some(d) = inner.devices.values().find(|d| d.name == s) {
                    return d.id.clone();
                }
                s.to_string()
            };
            match &targets {
                Value::String(s) if s == "all" => {
                    ids = inner.devices.keys().cloned().collect();
                }
                Value::String(s) => ids.push(resolve(&inner, s)),
                Value::Array(arr) => {
                    for item in arr {
                        if let Some(s) = item.as_str() {
                            ids.push(resolve(&inner, s));
                        }
                    }
                }
                _ => {}
            }
            if ids.is_empty() {
                return Reply::Json(400, json!({"ok": false, "error": "no_targets"}));
            }

            let mut initial: Vec<Value> = Vec::new();
            let mut valid: Vec<String> = Vec::new();
            for id in &ids {
                match inner.devices.get(id) {
                    None => initial.push(json!({
                        "device_id": id, "name": id, "ok": false,
                        "code": crate::tools::CODE_UNKNOWN_DEVICE, "msg": "unknown_device",
                        "result": null, "ms": 0
                    })),
                    Some(d) => {
                        let online = now.saturating_sub(d.last_seen) < ONLINE_WINDOW_MS;
                        let has = d
                            .tools
                            .iter()
                            .any(|t| t.get("action").and_then(|x| x.as_str()) == Some(action.as_str()));
                        if !online {
                            initial.push(json!({
                                "device_id": id, "name": d.name, "ok": false,
                                "code": crate::tools::CODE_OFFLINE, "msg": "offline",
                                "result": null, "ms": 0
                            }));
                        } else if !has {
                            initial.push(json!({
                                "device_id": id, "name": d.name, "ok": false,
                                "code": crate::tools::CODE_UNSUPPORTED, "msg": "not_supported",
                                "result": null, "ms": 0
                            }));
                        } else {
                            valid.push(id.clone());
                        }
                    }
                }
            }

            let expect = ids.len();
            let rec = json!({
                "command_id": cmd_id, "action": action, "params": params,
                "at": now, "results": initial, "expect": expect, "quiet": quiet
            });
            inner.records.insert(cmd_id.clone(), rec.clone());
            if !quiet {
                inner.order.push_front(cmd_id.clone());
                while inner.order.len() > HISTORY_MAX {
                    if let Some(old) = inner.order.pop_back() {
                        inner.records.remove(&old);
                    }
                }
            }
            for id in &valid {
                inner.queues.entry(id.clone()).or_default().push_back(Queued {
                    command_id: cmd_id.clone(),
                    action: action.clone(),
                    params: params.clone(),
                });
            }
            // 记住“上一次用的参数和目标”（控制台刷新后恢复）；quiet 不记
            let snap = if quiet {
                None
            } else {
                let valid_ids: Vec<Value> = valid.iter().map(|s| json!(s)).collect();
                inner.last.insert(
                    action.clone(),
                    json!({"params": params, "targets": valid_ids, "at": now}),
                );
                Some((inner.last.clone(), inner.device_last.clone()))
            };
            (expect, rec, snap)
        };

        self.cv.notify_all();
        if !quiet {
            append_oplog(&rec);
            self.broadcast(&json!({"type": "command", "record": rec}));
            if let Some((l, d)) = &state_snap {
                self.save_and_push_state(l, d);
            }
        }

        // 等回执（最多 wait_ms，超了就返回已到的 + pending）
        let deadline = now_ms() + wait_ms;
        let mut inner = self.inner.lock().unwrap();
        loop {
            let (results, got) = inner
                .records
                .get(&cmd_id)
                .map(|r| {
                    let arr = r.get("results").and_then(|x| x.as_array()).cloned().unwrap_or_default();
                    let n = arr.len();
                    (arr, n)
                })
                .unwrap_or_default();
            if got >= expect || now_ms() >= deadline {
                let pending = expect.saturating_sub(got);
                return Reply::Json(
                    200,
                    json!({"ok": true, "command_id": cmd_id, "results": results, "pending": pending}),
                );
            }
            let now2 = now_ms();
            let (g, _) = self
                .cv
                .wait_timeout(inner, Duration::from_millis((deadline - now2).min(200)))
                .unwrap();
            inner = g;
        }
    }
}

fn str_field(v: &Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn devices_json(inner: &Inner, now: u64) -> Value {
    let mut list: Vec<Value> = inner
        .devices
        .values()
        .map(|d| {
            json!({
                "id": d.id, "name": d.name, "os": d.os,
                "online": now.saturating_sub(d.last_seen) < ONLINE_WINDOW_MS,
                "last_seen_ms": now.saturating_sub(d.last_seen),
                "tools": d.tools
            })
        })
        .collect();
    list.sort_by(|a, b| {
        a.get("name")
            .and_then(|x| x.as_str())
            .cmp(&b.get("name").and_then(|x| x.as_str()))
    });
    Value::Array(list)
}
