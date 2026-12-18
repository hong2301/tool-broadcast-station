//! 开机自启。自启直接跑 exe 本身（不带参数），启动后读已有配置
//! `~/.broadcast_station/config.json`，所以 **不需要重新配置**。
//!
//! - Windows：优先计划任务 `broadcast_station`（ONLOGON + 最高权限，免 UAC，需要管理员权限安装）；
//!   无法创建时回退 HKCU Run
//! - macOS：~/Library/LaunchAgents/com.broadcast_station.plist + launchctl

#[cfg(target_os = "windows")]
fn delete_run_key() -> bool {
    std::process::Command::new("reg")
        .args([
            "delete",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "broadcast_station",
            "/f",
        ])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
pub fn install(exe: &str) -> Option<String> {
    // 1) 首选：计划任务（最高权限）—— 用 ScheduledTasks cmdlet 设 Action（路径带空格不会被拆）；需要当前进程是管理员
    let ps = format!(
        "$ErrorActionPreference='Stop'; \
         $exe='{exe}'; \
         $act = New-ScheduledTaskAction -Execute $exe -WorkingDirectory (Split-Path -Parent $exe); \
         $trg = New-ScheduledTaskTrigger -AtLogOn -User \"$env:USERNAME\"; \
         $pri = New-ScheduledTaskPrincipal -UserId \"$env:USERNAME\" -LogonType Interactive -RunLevel Highest; \
         Register-ScheduledTask -TaskName broadcast_station -Action $act -Trigger $trg -Principal $pri -Force | Out-Null; \
         Write-Output 'TASK_OK'",
        exe = exe.replace('\'', "''")
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps])
        .output();
    if matches!(&out, Ok(o) if o.status.success()) {
        delete_run_key();
        return Some("计划任务 · 最高权限（登录后启动，免 UAC）".into());
    }
    // 2) 回退：schtasks（/TR 带引号）
    let tr = format!("\"{}\"", exe);
    let out = std::process::Command::new("schtasks")
        .args([
            "/Create",
            "/TN",
            "broadcast_station",
            "/TR",
            &tr,
            "/SC",
            "ONLOGON",
            "/RL",
            "HIGHEST",
            "/F",
        ])
        .output();
    if matches!(&out, Ok(o) if o.status.success()) {
        delete_run_key();
        return Some("计划任务 · 最高权限（登录后启动，免 UAC）".into());
    }
    // 3) 最后回退：HKCU Run（当前用户权限；windowLock 提权时仍会弹 UAC）
    delete_run_key();
    let out = std::process::Command::new("reg")
        .args([
            "add",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "broadcast_station",
            "/t",
            "REG_SZ",
            "/d",
            exe,
            "/f",
        ])
        .output();
    if matches!(&out, Ok(o) if o.status.success()) {
        return Some("HKCU Run · 当前用户权限（管理员运行 --install 可改为计划任务免 UAC）".into());
    }
    None
}

#[cfg(target_os = "windows")]
pub fn uninstall() -> bool {
    let task = std::process::Command::new("schtasks")
        .args(["/Delete", "/TN", "broadcast_station", "/F"])
        .output();
    let run = std::process::Command::new("reg")
        .args([
            "delete",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "broadcast_station",
            "/f",
        ])
        .output();
    matches!(task, Ok(ref o) if o.status.success())
        || matches!(run, Ok(ref o) if o.status.success())
}

#[cfg(target_os = "macos")]
fn plist_path() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    std::path::PathBuf::from(home).join("Library/LaunchAgents/com.broadcast_station.plist")
}

#[cfg(target_os = "macos")]
fn mac_uid() -> String {
    std::process::Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "501".into())
}

#[cfg(target_os = "macos")]
fn bootout(uid: &str) {
    let _ = std::process::Command::new("launchctl")
        .args(["bootout", &format!("gui/{uid}/com.broadcast_station")])
        .output();
}

#[cfg(target_os = "macos")]
pub fn install(exe: &str) -> Option<String> {
    let p = plist_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let workdir = std::path::Path::new(exe)
        .parent()
        .map(|d| d.display().to_string())
        .unwrap_or_else(|| "/".into());
    let body = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>com.broadcast_station</string>
<key>ProgramArguments</key><array><string>{exe}</string></array>
<key>WorkingDirectory</key><string>{workdir}</string>
<key>RunAtLoad</key><true/>
<key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
<key>StandardOutPath</key><string>/tmp/broadcast_station.out.log</string>
<key>StandardErrorPath</key><string>/tmp/broadcast_station.err.log</string>
</dict></plist>
"#
    );
    if std::fs::write(&p, body).is_err() {
        return None;
    }
    let uid = mac_uid();
    bootout(&uid);
    let out = std::process::Command::new("launchctl")
        .args(["bootstrap", &format!("gui/{uid}"), &p.display().to_string()])
        .output();
    if matches!(out, Ok(o) if o.status.success()) {
        Some("LaunchAgent".into())
    } else {
        None
    }
}

#[cfg(target_os = "macos")]
pub fn uninstall() -> bool {
    let uid = mac_uid();
    bootout(&uid);
    let p = plist_path();
    if p.exists() {
        std::fs::remove_file(&p).is_ok()
    } else {
        true
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn install(_exe: &str) -> Option<String> {
    None
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn uninstall() -> bool {
    false
}
