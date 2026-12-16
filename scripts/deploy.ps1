# 广播站 v0.2 部署脚本（Windows）
#
# 做五件事：停旧进程 → 拷 exe 到部署目录 → --init → --install 写自启 → 启动
#
# 用法（PowerShell）：
#   # comet（中心 hub，部署到 C:/Program Files/broadcast_station）
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts/deploy.ps1 -Role hub -Name comet -Target "C:/Program Files/broadcast_station"
#
#   # sun（终端 agent，部署到 D:/Program Files/broadcast_station）
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts/deploy.ps1 -Role agent -Name sun -Hub http://192.168.31.238:45790
#
# 说明：
# - 已存在 ~/.broadcast_station/config.json 时默认保留配置（不重新 init），要覆盖加 -Force
# - 开机自启不带参数，启动时读已有配置
# - hub 的入站 TCP 45790 防火墙规则需要管理员权限，失败会打印提示

param(
    [ValidateSet("hub", "agent")] [string]$Role = "agent",
    [string]$Name = $env:COMPUTERNAME,
    [string]$Hub = "",
    [string]$Target = "D:/Program Files/broadcast_station",
    [string]$Source = "",
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
if (-not $Source) { $Source = Join-Path $PSScriptRoot "..\dist\broadcast_station.exe" }
if (-not (Test-Path $Source)) { throw "找不到 exe: $Source" }
New-Item -ItemType Directory -Force -Path $Target | Out-Null
$dest = Join-Path $Target "broadcast_station.exe"

# 停旧进程（先停 v0.1 遗留的、再停本目录的）
Get-CimInstance Win32_Process -Filter "Name='broadcast_station.exe'" | ForEach-Object {
    try { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue } catch {}
}
Start-Sleep -Milliseconds 500

Copy-Item $Source $dest -Force

$cfgPath = Join-Path $env:USERPROFILE ".broadcast_station\config.json"
if ((Test-Path $cfgPath) -and (-not $Force)) {
    Write-Output "已存在配置 $cfgPath，保留不重新 init（要重设加 -Force）"
} else {
    $initArgs = @("--init", "--role", $Role, "--name", $Name)
    if ($Role -eq "agent") {
        if (-not $Hub) { throw "agent 需要 -Hub http://<hub-ip>:45790" }
        $initArgs += @("--hub", $Hub)
    }
    & $dest @initArgs
}

& $dest --install
Start-Process -FilePath $dest -WorkingDirectory $Target -WindowStyle Hidden
Start-Sleep -Seconds 1

if ($Role -eq "hub") {
    try {
        New-NetFirewallRule -DisplayName "broadcast_station hub" -Direction Inbound -Protocol TCP -LocalPort 45790 -Action Allow -ErrorAction Stop | Out-Null
        Write-Output "已添加防火墙入站规则 TCP 45790"
    } catch {
        Write-Output "⚠ 防火墙规则添加失败（需要管理员 PowerShell）：$($_.Exception.Message)"
    }
}

Write-Output "完成。部署目录：$Target"
Write-Output "日志：$Target\logs\broadcast_station.log"
