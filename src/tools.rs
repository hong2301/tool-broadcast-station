//! 工具（可执行命令）层。
//!
//! 设计约束：**具体的工具实现不在广播站源码里维护**，而是放在本机
//! `<config_dir>/tools.json`（可执行的命令白名单）+ 它引用的脚本。
//! 广播站只负责：校验参数 → 把模板里的 `{param}` 替换掉 → 以 argv 方式直接
//! 执行（**不经过 shell**）→ 收集 stdout/stderr → 回执。
//!
//! 所以「加一个能力」= 改本机 tools.json，不用改广播站、不用重新编译。

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Tool {
    #[serde(default)]
    pub desc: String,
    /// 参数声明：{"level": {"type":"int","min":0,"max":100}}
    #[serde(default)]
    pub params: Map<String, Value>,
    /// 命令模板，argv 数组；元素里可含 `{param}` 占位符
    pub exec: Vec<String>,
    #[serde(default = "default_timeout")]
    pub timeout_ms: u64,
}

fn default_timeout() -> u64 {
    10_000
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

/// 首次运行生成默认 tools.json + 脚本。已存在则不动。
pub fn ensure_default() -> std::io::Result<()> {
    let p = crate::config::tools_path();
    if p.exists() {
        return Ok(());
    }
    let dir = tools_dir();
    let d = dir.to_string_lossy().replace('\\', "/");

    let v = if cfg!(target_os = "windows") {
        // 两个 PowerShell 脚本（纯 ASCII，中文只通过参数传，避免编码问题）
        std::fs::write(dir.join("set_volume.ps1"), WIN_SET_VOLUME)?;
        std::fs::write(dir.join("speak.ps1"), WIN_SPEAK)?;
        json!({
            "audio.volume": {
                "desc": "设置系统音量（0-100）",
                "params": { "level": { "type": "int", "min": 0, "max": 100 } },
                "exec": ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass",
                         "-File", format!("{d}/set_volume.ps1"), "{level}"],
                "timeout_ms": 15000
            },
            "audio.speak": {
                "desc": "用系统语音朗读一段文字",
                "params": { "text": { "type": "string", "max_len": 1000 } },
                "exec": ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass",
                         "-File", format!("{d}/speak.ps1"), "{text}"],
                "timeout_ms": 120000
            }
        })
    } else if cfg!(target_os = "macos") {
        json!({
            "audio.volume": {
                "desc": "设置系统音量（0-100）",
                "params": { "level": { "type": "int", "min": 0, "max": 100 } },
                "exec": ["osascript", "-e", "set volume output volume {level}"],
                "timeout_ms": 5000
            },
            "audio.speak": {
                "desc": "用系统语音朗读一段文字",
                "params": { "text": { "type": "string", "max_len": 1000 } },
                "exec": ["say", "{text}"],
                "timeout_ms": 120000
            }
        })
    } else {
        json!({})
    };
    std::fs::write(p, serde_json::to_string_pretty(&v).unwrap_or_default())
}

// --- Windows 脚本（ASCII only）--------------------------------------------

const WIN_SET_VOLUME: &str = r#"param([int]$Level)
$Level = [Math]::Max(0, [Math]::Min(100, $Level))
$code = @'
using System;
using System.Runtime.InteropServices;
[Guid("5CDF2C82-841E-4546-9722-0CF74078229A"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioEndpointVolume {
    int f0(); int f1(); int f2(); int f3();
    int SetMasterVolumeLevelScalar(float fLevel, Guid pguidEventContext);
    int f5();
    int GetMasterVolumeLevelScalar(out float pfLevel);
    int f7(); int f8(); int f9(); int f10();
    int SetMute(bool bMute, Guid pguidEventContext);
    int GetMute(out bool pbMute);
}
[Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDevice {
    int Activate(ref Guid id, int clsCtx, IntPtr activationParams, [MarshalAs(UnmanagedType.IUnknown)] out object a);
}
[Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDeviceEnumerator {
    int f0();
    int GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice endpoint);
}
[ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
class MMDeviceEnumeratorComObject { }
public class BsAudio {
    static IAudioEndpointVolume Vol() {
        var enumerator = new MMDeviceEnumeratorComObject() as IMMDeviceEnumerator;
        IMMDevice dev = null;
        Marshal.ThrowExceptionForHR(enumerator.GetDefaultAudioEndpoint(0, 1, out dev));
        var epvid = typeof(IAudioEndpointVolume).GUID;
        object o = null;
        Marshal.ThrowExceptionForHR(dev.Activate(ref epvid, 23, IntPtr.Zero, out o));
        return o as IAudioEndpointVolume;
    }
    public static void Set(float v) {
        Marshal.ThrowExceptionForHR(Vol().SetMasterVolumeLevelScalar(v, Guid.Empty));
    }
    public static float Get() {
        float v;
        Marshal.ThrowExceptionForHR(Vol().GetMasterVolumeLevelScalar(out v));
        return v;
    }
}
'@
Add-Type -TypeDefinition $code
[BsAudio]::Set($Level / 100.0)
Write-Output ("volume=" + $Level)
"#;

const WIN_SPEAK: &str = r#"param([string]$Text)
Add-Type -AssemblyName System.Speech
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
$s.Speak($Text)
Write-Output "spoken"
"#;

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

pub fn exec(action: &str, params: &Value) -> Result<String, String> {
    let tools = load();
    let tool = tools.get(action).ok_or_else(|| format!("本机没有工具: {action}"))?;
    validate(action, tool, params)?;

    let argv: Vec<String> = tool
        .exec
        .iter()
        .map(|t| interpolate(t, params))
        .collect::<Result<_, _>>()?;
    if argv.is_empty() || argv[0].trim().is_empty() {
        return Err("tools.json 里 exec 为空".into());
    }
    run_argv(&argv, tool.timeout_ms)
}

fn run_argv(argv: &[String], timeout_ms: u64) -> Result<String, String> {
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
    let mut child = cmd.spawn().map_err(|e| format!("启动命令失败: {e}"))?;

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
                    return Err(format!("执行超时（{}ms）", timeout_ms));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(format!("等待进程失败: {e}")),
        }
    };
    let out = String::from_utf8_lossy(&t_out.join().unwrap_or_default()).trim().to_string();
    let err = String::from_utf8_lossy(&t_err.join().unwrap_or_default()).trim().to_string();
    let text = if out.is_empty() { err.clone() } else { out };
    if !status.success() {
        return Err(format!(
            "退出码 {:?}: {}",
            status.code(),
            truncate(&format!("{} {}", text, err), 500)
        ));
    }
    Ok(truncate(&text, 1000))
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let t: String = s.chars().take(n).collect();
        format!("{t}…")
    }
}
