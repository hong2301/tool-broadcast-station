//! 工具（可执行命令）层。
//!
//! 两层能力，共用同一套格式和一个名字空间：
//!
//! 1. **内置命令库**（`src/commands/`，随 exe 发布）：广播站自己维护的小功能
//!    （`audio.volume`、`audio.speak`…）。编译时被 `build.rs` 整个嵌入 exe，
//!    启动时 `sync_builtin()` 把它们写进本机 `tools.json` + `tools/<action>/`，
//!    终端开箱即用。
//! 2. **本机自定义命令**（直接改 `<config_dir>/tools.json`）：大功能 / 第三方工具
//!    由各自部署在本机，广播站只按这张白名单执行。
//!
//! 执行约束：校验参数（声明过的类型/范围）→ 填模板 → **直接 argv 执行（不经 shell）**
//! → 收 stdout/stderr → 超时杀进程 → 回执。能执行什么完全由本机 `tools.json` 决定。

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

include!(concat!(env!("OUT_DIR"), "/builtin_commands.rs"));

// ---------------------------------------------------------------------------
// 统一输出结构 { code, msg, result }
// ---------------------------------------------------------------------------

/// 命令执行结果统一结构：`{ code, msg, result }`（result 可为 null）
#[derive(Debug, Clone)]
pub struct Outcome {
    pub code: i64,
    pub msg: String,
    pub result: Value,
}

impl Outcome {
    pub fn err(code: i64, msg: impl Into<String>) -> Outcome {
        Outcome { code, msg: msg.into(), result: Value::Null }
    }
}

// 广播站自己产生的错误码（命令自己的非零码 = 进程退出码）
pub const CODE_SPAWN: i64 = -1; // 启动命令失败 / 内部错误
pub const CODE_PARAM: i64 = -2; // 参数校验失败
pub const CODE_TIMEOUT: i64 = -3; // 执行超时
pub const CODE_UNSUPPORTED: i64 = -4; // 本机没有该命令 / 当前平台未实现
pub const CODE_OFFLINE: i64 = -5; // 设备离线（hub 判定）
pub const CODE_UNKNOWN_DEVICE: i64 = -6; // 未知设备（hub 判定）

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Tool {
    #[serde(default)]
    pub desc: String,
    /// 参数声明：{"level": {"type":"int","min":0,"max":100}}
    #[serde(default)]
    pub params: Map<String, Value>,
    /// 命令模板：argv 数组，或按平台的对象 {"windows":[...],"macos":[...],"linux":[...],"default":[...]}
    pub exec: Value,
    #[serde(default = "default_timeout")]
    pub timeout_ms: u64,
}

fn default_timeout() -> u64 {
    10_000
}

impl Tool {
    /// 把 exec（数组 / 按平台对象）解析成当前平台的 argv
    fn exec_argv(&self) -> Vec<String> {
        fn from_val(v: &Value) -> Vec<String> {
            v.as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default()
        }
        match &self.exec {
            Value::Array(_) => from_val(&self.exec),
            Value::Object(m) => {
                for key in [std::env::consts::OS, "default"] {
                    if let Some(v) = m.get(key) {
                        let a = from_val(v);
                        if !a.is_empty() {
                            return a;
                        }
                    }
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
}

pub fn tools_dir() -> PathBuf {
    let d = crate::config::config_dir().join("tools");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn load() -> HashMap<String, Tool> {
    let p = crate::config::tools_path();
    let Ok(s) = std::fs::read_to_string(&p) else {
        return HashMap::new();
    };
    serde_json::from_str(s.trim_start_matches('\u{feff}')).unwrap_or_else(|e| {
        crate::util::log(&format!("tools.json 解析失败: {e}"));
        HashMap::new()
    })
}

/// 上报给 hub 的能力描述（不含命令本身，只含 action 名 + 参数约束）
pub fn describe(tools: &HashMap<String, Tool>) -> Vec<Value> {
    let mut out: Vec<Value> = tools
        .iter()
        .map(|(action, t)| {
            let ps: Vec<Value> = t
                .params
                .iter()
                .map(|(k, v)| {
                    let mut m = v.as_object().cloned().unwrap_or_default();
                    m.insert("name".into(), json!(k));
                    Value::Object(m)
                })
                .collect();
            json!({"action": action, "desc": t.desc, "params": ps})
        })
        .collect();
    out.sort_by(|a, b| a["action"].as_str().cmp(&b["action"].as_str()));
    out
}

/// 启动时把 exe 内置的命令库（`src/commands/`）装到本机。
///
/// 合并规则：内置命令覆盖同名条目（内置归广播站维护，想改就复制成新 action 名）；
/// 本机自己加的其它 action 保留不动；内容没变不重写文件。
fn prune_dir(
    dir: &Path,
    base: &Path,
    keep: &std::collections::HashSet<String>,
    preserve_presets: bool,
) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let rel = p
            .strip_prefix(base)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if preserve_presets && (rel == "presets" || rel.starts_with("presets/")) {
            continue;
        }
        if p.is_dir() {
            prune_dir(&p, base, keep, preserve_presets);
            if std::fs::read_dir(&p).map(|mut it| it.next().is_none()).unwrap_or(false) {
                let _ = std::fs::remove_dir(&p);
            }
        } else if !keep.contains(&rel) {
            let _ = std::fs::remove_file(&p);
        }
    }
}

/// 同步内置命令库到本机。
/// `include_presets=false`（agent）：脚本和 manifest 照常落地，但 `presets/` 音频资源不内嵌解压，
/// 保留本地缓存，由 `ensure_presets_cache` 按需从中心服务获取。
pub fn sync_builtin(include_presets: bool) -> std::io::Result<()> {
    let p = crate::config::tools_path();
    let mut map: Map<String, Value> = match std::fs::read_to_string(&p) {
        Ok(s) => serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}'))
            .ok()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default(),
        Err(_) => Map::new(),
    };

    let mut changed = false;
    for b in BUILTINS {
        // 资源文件（脚本等）落到 <config_dir>/tools/<action>/
        let dir = tools_dir().join(b.action);
        for (rel, content) in b.files {
            if !include_presets && rel.starts_with("presets/") {
                continue;
            }
            let fp = dir.join(rel);
            if let Some(parent) = fp.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let same = std::fs::read(&fp)
                .map(|cur| cur == *content)
                .unwrap_or(false);
            if !same {
                std::fs::write(&fp, content)?;
            }
        }
        // 内置命令目录归广播站管理：清掉旧版本遗留（或不在当前内嵌清单里）的文件；agent 保留 presets 缓存
        let keep: std::collections::HashSet<String> = b
            .files
            .iter()
            .filter(|(rel, _)| include_presets || !rel.starts_with("presets/"))
            .map(|(rel, _)| rel.to_string())
            .collect();
        prune_dir(&dir, &dir, &keep, !include_presets);
        if let Ok(v) = serde_json::from_str::<Value>(b.manifest) {
            let prev = map.get(b.action).cloned();
            if prev.as_ref() != Some(&v) {
                map.insert(b.action.to_string(), v);
                changed = true;
            }
        }
    }

    if changed || !p.exists() {
        let body = serde_json::to_string_pretty(&Value::Object(map)).unwrap_or_default();
        std::fs::write(&p, body)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 预设音频资源：中心服务提供，其它机器本地缓存（有缓存不发请求，没有才向中心获取）
// ---------------------------------------------------------------------------

pub fn preset_files() -> Vec<(String, &'static [u8])> {
    let mut out: Vec<(String, &'static [u8])> = Vec::new();
    for b in BUILTINS {
        if b.action != "audio.play" {
            continue;
        }
        for (rel, content) in b.files {
            if let Some(name) = rel.strip_prefix("presets/") {
                out.push((name.to_string(), *content));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub fn preset_display_name(file: &str) -> String {
    let stem = file.rsplit_once('.').map(|(a, _)| a).unwrap_or(file);
    let mut s = stem;
    while let Some(c) = s.chars().next() {
        if c.is_ascii_digit() || c == '_' || c == '-' || c == ' ' {
            s = &s[c.len_utf8()..];
        } else {
            break;
        }
    }
    if s.is_empty() {
        file.to_string()
    } else {
        s.to_string()
    }
}

pub fn presets_cache_dir() -> PathBuf {
    tools_dir().join("audio.play").join("presets")
}

fn is_audio_file_name(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else { return false };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "wav" | "mp3" | "m4a" | "ogg" | "aac" | "flac"
    )
}

/// 本地已有可用缓存（至少一个非空音频文件）→ true；不访问网络。
pub fn has_presets_cache() -> bool {
    let Ok(rd) = std::fs::read_dir(presets_cache_dir()) else { return false };
    for e in rd.flatten() {
        let p = e.path();
        let name = p.file_name().and_then(|x| x.to_str()).unwrap_or("");
        if p.is_file()
            && is_audio_file_name(name)
            && std::fs::metadata(&p).map(|m| m.len() > 0).unwrap_or(false)
        {
            return true;
        }
    }
    false
}

fn safe_preset_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
        && is_audio_file_name(name)
}

fn url_encode_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// 确保本机预设音频缓存存在：
/// - 已有缓存 → 直接返回 Ok(false)，不向中心服务发任何请求
/// - 没有缓存 → 向 hub 拉取 `/api/presets` + `/api/presets/file?name=...` 写入本地缓存，返回 Ok(true)
pub fn ensure_presets_cache(hub: &str) -> Result<bool, String> {
    if has_presets_cache() {
        return Ok(false);
    }
    let base = hub.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("未配置 hub 地址".into());
    }
    let (code, body) = crate::http::request(
        "GET",
        &format!("{base}/api/presets"),
        None,
        std::time::Duration::from_secs(5),
    )?;
    if code != 200 {
        return Err(format!("获取预设清单失败: HTTP {code}"));
    }
    let v: Value = serde_json::from_str(&body).map_err(|e| format!("预设清单解析失败: {e}"))?;
    let arr = v
        .get("presets")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for item in arr {
        let file = item.get("file").and_then(|x| x.as_str()).unwrap_or("").to_string();
        if !safe_preset_name(&file) {
            continue;
        }
        let url = format!(
            "{base}/api/presets/file?name={}",
            url_encode_component(&file)
        );
        let (c, bytes) = crate::http::request_bytes(
            "GET",
            &url,
            None,
            std::time::Duration::from_secs(10),
        )?;
        if c != 200 {
            return Err(format!("下载预设 {file} 失败: HTTP {c}"));
        }
        files.push((file, bytes));
    }
    if files.is_empty() {
        return Err("中心服务没有可用的预设音频".into());
    }
    let dir = presets_cache_dir();
    let parent = dir.parent().ok_or("预设缓存路径无效")?;
    std::fs::create_dir_all(parent).map_err(|e| format!("创建缓存目录失败: {e}"))?;
    let tmp = parent.join(format!("presets.tmp.{}", std::process::id()));
    if tmp.exists() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    std::fs::create_dir_all(&tmp).map_err(|e| format!("创建临时缓存目录失败: {e}"))?;
    for (name, bytes) in &files {
        if let Err(e) = std::fs::write(tmp.join(name), bytes) {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(format!("写入预设缓存 {name} 失败: {e}"));
        }
    }
    if dir.exists() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    if let Err(e) = std::fs::rename(&tmp, &dir) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(format!("保存预设缓存失败: {e}"));
    }
    Ok(true)
}

// --- 参数校验 -------------------------------------------------------------

fn validate(action: &str, tool: &Tool, params: &Value) -> Result<(), String> {
    let obj = match params {
        Value::Null => Map::new(),
        Value::Object(m) => m.clone(),
        _ => return Err("params 必须是对象".into()),
    };
    for k in obj.keys() {
        if !tool.params.contains_key(k) {
            return Err(format!("{action}: 未声明的参数 {k}"));
        }
    }
    for (k, spec) in &tool.params {
        let ty = spec.get("type").and_then(|v| v.as_str()).unwrap_or("string");
        let required = spec.get("required").and_then(|v| v.as_bool()).unwrap_or(true);
        let Some(pv) = obj.get(k) else {
            if required {
                return Err(format!("{action}: 缺少参数 {k}"));
            }
            continue;
        };
        match ty {
            "int" => {
                let n = pv
                    .as_i64()
                    .or_else(|| pv.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
                    .ok_or_else(|| format!("{action}: 参数 {k} 必须是整数"))?;
                if let Some(min) = spec.get("min").and_then(|v| v.as_i64()) {
                    if n < min {
                        return Err(format!("{action}: 参数 {k} 不能小于 {min}"));
                    }
                }
                if let Some(max) = spec.get("max").and_then(|v| v.as_i64()) {
                    if n > max {
                        return Err(format!("{action}: 参数 {k} 不能大于 {max}"));
                    }
                }
            }
            "string" => {
                let s = pv.as_str().ok_or_else(|| format!("{action}: 参数 {k} 必须是字符串"))?;
                if let Some(max) = spec.get("max_len").and_then(|v| v.as_u64()) {
                    if s.chars().count() as u64 > max {
                        return Err(format!("{action}: 参数 {k} 超长（上限 {max} 字符）"));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn interpolate(tok: &str, params: &Value) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = tok;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(j) = tail.find('}') else {
            return Err(format!("模板占位符没闭合: {tok}"));
        };
        let name = &tail[1..j];
        let Some(v) = params.get(name) else {
            return Err(format!("模板用到了未提供的参数: {name}"));
        };
        let s = match v {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        };
        out.push_str(&s);
        rest = &tail[j + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

// --- 执行 -----------------------------------------------------------------

/// 执行一条命令，返回统一结构 `{code, msg, result}`。永不 panic、永不返回 Err：
/// 失败也落到 `Outcome { code: 非0, msg: 原因, result: null }`。
pub fn exec(action: &str, params: &Value) -> Outcome {
    let tools = load();
    let Some(tool) = tools.get(action) else {
        return Outcome::err(CODE_UNSUPPORTED, format!("本机没有工具: {action}"));
    };
    if let Err(e) = validate(action, tool, params) {
        return Outcome::err(CODE_PARAM, e);
    }

    // 可选参数：缺省时用声明里的 default，否则 string 类型给空串（模板里可以照写 {screen}）
    let mut eff: Map<String, Value> = match params {
        Value::Object(m) => m.clone(),
        _ => Map::new(),
    };
    for (k, spec) in &tool.params {
        if !eff.contains_key(k) {
            if let Some(d) = spec.get("default") {
                eff.insert(k.clone(), d.clone());
            } else if !spec.get("required").and_then(|v| v.as_bool()).unwrap_or(true) {
                eff.insert(k.clone(), Value::String(String::new()));
            }
        }
    }
    let eff_params = Value::Object(eff);

    let cmd_dir = tools_dir().join(action).to_string_lossy().replace('\\', "/");
    let tools_base = tools_dir().to_string_lossy().replace('\\', "/");
    let template = tool.exec_argv();
    if template.is_empty() {
        return Outcome::err(
            CODE_UNSUPPORTED,
            format!("{action}: 当前平台({})没有定义 exec", std::env::consts::OS),
        );
    }
    let argv: Vec<String> = match template
        .iter()
        .map(|t| t.replace("{CMD_DIR}", &cmd_dir).replace("{TOOLS_DIR}", &tools_base))
        .map(|t| interpolate(&t, &eff_params))
        .collect::<Result<Vec<String>, String>>()
    {
        Ok(a) => a,
        Err(e) => return Outcome::err(CODE_PARAM, e),
    };
    if argv[0].trim().is_empty() {
        return Outcome::err(CODE_PARAM, "exec 首个元素为空");
    }
    run_argv(&argv, tool.timeout_ms)
}

/// 把进程 stdout 解析成 `{code,msg,result}`：
/// 先试整段，再试最后一行（脚本里可能还打了别的东西）。解析不了返回 None。
fn parse_outcome(s: &str) -> Option<Outcome> {
    if s.is_empty() {
        return None;
    }
    let last = s.lines().last().unwrap_or("").trim().to_string();
    for cand in [s.to_string(), last] {
        if cand.is_empty() {
            continue;
        }
        if let Ok(Value::Object(m)) = serde_json::from_str::<Value>(&cand) {
            if let Some(code) = m.get("code").and_then(|x| x.as_i64()) {
                return Some(Outcome {
                    code,
                    msg: m.get("msg").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    result: m.get("result").cloned().unwrap_or(Value::Null),
                });
            }
        }
    }
    None
}

fn run_argv(argv: &[String], timeout_ms: u64) -> Outcome {
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return Outcome::err(CODE_SPAWN, format!("启动命令失败: {e}")),
    };

    let mut so = child.stdout.take();
    let mut se = child.stderr.take();
    let t_out = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(s) = so.as_mut() {
            let _ = s.read_to_end(&mut b);
        }
        b
    });
    let t_err = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(s) = se.as_mut() {
            let _ = s.read_to_end(&mut b);
        }
        b
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= Duration::from_millis(timeout_ms) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Outcome::err(CODE_TIMEOUT, format!("执行超时（{timeout_ms}ms）"));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Outcome::err(CODE_SPAWN, format!("等待进程失败: {e}")),
        }
    };
    let out = String::from_utf8_lossy(&t_out.join().unwrap_or_default()).trim().to_string();
    let err = String::from_utf8_lossy(&t_err.join().unwrap_or_default()).trim().to_string();

    // 1) 命令自己按约定输出了 {code,msg,result}（整段 stdout 或最后一行）→ 直接用它
    if let Some(o) = parse_outcome(&out) {
        return o;
    }
    // 2) 没按格式 → 用退出码 + 文本包成统一结构
    let exit = status.code().unwrap_or(if status.success() { 0 } else { 1 }) as i64;
    if status.success() {
        Outcome { code: 0, msg: truncate(&out, 500), result: Value::Null }
    } else {
        let msg = if !err.is_empty() { err } else if !out.is_empty() { out } else { format!("退出码 {exit}") };
        Outcome::err(if exit == 0 { 1 } else { exit }, truncate(&msg, 500))
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let t: String = s.chars().take(n).collect();
        format!("{t}…")
    }
}
