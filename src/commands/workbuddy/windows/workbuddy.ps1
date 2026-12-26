param([string]$Op = "status")
# WorkBuddy launcher (status / on / off).
# Output unified JSON {"code":0,"msg":"ok","result":{...}}
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
$ErrorActionPreference = 'Stop'
function OutJ($o) { Write-Output ($o | ConvertTo-Json -Depth 6 -Compress) }

function Find-WorkBuddy {
    $cands = @()
    if ($env:BROADCAST_WORKBUDDY_EXE) { $cands += $env:BROADCAST_WORKBUDDY_EXE }
    if ($env:LOCALAPPDATA) {
        $root = Join-Path $env:LOCALAPPDATA 'Programs\WorkBuddy'
        $cands += (Join-Path $root 'WorkBuddy.exe')
        $vdir = Join-Path $root 'versions'
        try {
            Get-ChildItem $vdir -Directory -ErrorAction SilentlyContinue | Sort-Object Name -Descending | ForEach-Object {
                $cands += (Join-Path $_.FullName 'WorkBuddy-app.exe')
            }
        } catch {}
    }
    foreach ($root in @($env:ProgramFiles, ${env:ProgramFiles(x86)})) {
        if ($root) {
            $cands += (Join-Path $root 'WorkBuddy\WorkBuddy.exe')
            $cands += (Join-Path $root 'WorkBuddy\WorkBuddy-app.exe')
        }
    }
    try {
        $w = (& where.exe WorkBuddy 2>$null | Select-Object -First 1)
        if ($w) { $cands += $w }
    } catch {}
    foreach ($r in @('HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
                     'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall',
                     'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall')) {
        try {
            Get-ChildItem $r -ErrorAction SilentlyContinue | ForEach-Object {
                $p = Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue
                if ($p -and $p.DisplayName -match 'WorkBuddy') {
                    if ($p.InstallLocation) {
                        $cands += (Join-Path $p.InstallLocation 'WorkBuddy.exe')
                        $cands += (Join-Path $p.InstallLocation 'WorkBuddy-app.exe')
                    }
                    if ($p.DisplayIcon) {
                        $ic = ($p.DisplayIcon -replace ',.*$','').Trim('"')
                        if ($ic) { $cands += $ic }
                    }
                }
            }
        } catch {}
    }
    foreach ($c in $cands) {
        if ($c -and (Test-Path -LiteralPath $c -PathType Leaf)) {
            return (Get-Item -LiteralPath $c).FullName
        }
    }
    return $null
}

function Get-WorkProcs {
    # Electron app processes: WorkBuddy-app (main/renderer/gpu...) and launcher WorkBuddy
    return @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -ieq 'WorkBuddy-app' -or $_.Name -ieq 'WorkBuddy' })
}

$exe = Find-WorkBuddy
if (-not $exe) {
    OutJ @{ code = 4; msg = 'WorkBuddy 未安装'; result = @{ installed = $false; running = $false; op = $Op } }
    exit 0
}

if ($Op -notin @('status', 'on', 'off')) {
    OutJ @{ code = 2; msg = 'bad op (status|on|off)'; result = $null }
    exit 0
}

function Get-Status([string]$op) {
    $procs = Get-WorkProcs
    $version = ''
    try { $version = (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion } catch {}
    if (-not $version) { try { $version = (Get-Item -LiteralPath $exe).VersionInfo.FileVersion } catch {} }
    $res = [ordered]@{
        installed = $true
        running   = ($procs.Count -gt 0)
        op        = $op
        path      = $exe
        processes = $procs.Count
    }
    if ($version) { $res.version = $version }
    return $res
}

try {
    if ($Op -eq 'status') {
        OutJ @{ code = 0; msg = 'ok'; result = (Get-Status 'status') }
        exit 0
    }

    if ($Op -eq 'on') {
        $cur = Get-Status 'on'
        if ($cur.running) {
            OutJ @{ code = 0; msg = 'ok'; result = $cur }
            exit 0
        }
        try { Start-Process -FilePath $exe | Out-Null } catch {
            OutJ @{ code = 1; msg = ('启动失败: ' + $_.Exception.Message); result = (Get-Status 'on') }
            exit 0
        }
        $ok = $false
        $i = 0
        while ($i -lt 25) {
            Start-Sleep -Milliseconds 200
            if ((Get-WorkProcs).Count -gt 0) { $ok = $true; break }
            $i++
        }
        if (-not $ok) {
            OutJ @{ code = 1; msg = '启动后未检测到 WorkBuddy 进程'; result = (Get-Status 'on') }
            exit 0
        }
        OutJ @{ code = 0; msg = 'ok'; result = (Get-Status 'on') }
        exit 0
    }

    # op = off
    $procs = Get-WorkProcs
    if ($procs.Count -gt 0) { $procs | Stop-Process -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 800
    $left = Get-WorkProcs
    if ($left.Count -gt 0) {
        $left | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 400
    }
    $now = Get-Status 'off'
    if ($now.running) {
        OutJ @{ code = 1; msg = '关闭失败：WorkBuddy 仍在运行'; result = $now }
        exit 0
    }
    OutJ @{ code = 0; msg = 'ok'; result = $now }
} catch {
    OutJ @{ code = 1; msg = ('WorkBuddy 操作失败: ' + $_.Exception.Message); result = $null }
}
exit 0
