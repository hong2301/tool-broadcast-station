param([string]$Op = "status")
# RustDesk launcher (status / on / off).
# Output unified JSON {"code":0,"msg":"ok","result":{...}}
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
$ErrorActionPreference = 'Stop'
function OutJ($o) { Write-Output ($o | ConvertTo-Json -Depth 6 -Compress) }

function Find-App {
    $cands = @()
    if ($env:BROADCAST_RUSTDESK_EXE) { $cands += $env:BROADCAST_RUSTDESK_EXE }
    if ($env:ProgramFiles) { $cands += (Join-Path $env:ProgramFiles 'RustDesk\rustdesk.exe') }
    if (${env:ProgramFiles(x86)}) { $cands += (Join-Path ${env:ProgramFiles(x86)} 'RustDesk\rustdesk.exe') }
    if ($env:LOCALAPPDATA) { $cands += (Join-Path $env:LOCALAPPDATA 'RustDesk\rustdesk.exe') }
    try {
        $w = (& where.exe rustdesk 2>$null | Select-Object -First 1)
        if ($w) { $cands += $w }
    } catch {}
    foreach ($root in @('HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
                        'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall',
                        'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall')) {
        try {
            Get-ChildItem $root -ErrorAction SilentlyContinue | ForEach-Object {
                $p = Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue
                if ($p -and $p.DisplayName -match 'RustDesk') {
                    if ($p.InstallLocation) { $cands += (Join-Path $p.InstallLocation 'rustdesk.exe') }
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

function Get-RustService {
    $s = Get-Service -Name 'RustDesk' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($s) { return $s }
    return (Get-Service -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -match 'RustDesk' } | Select-Object -First 1)
}

function Get-RustProcs {
    return @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -ieq 'rustdesk' })
}

$exe = Find-App
if (-not $exe) {
    OutJ @{ code = 4; msg = 'RustDesk 未安装'; result = @{ installed = $false; running = $false; op = $Op } }
    exit 0
}

if ($Op -notin @('status', 'on', 'off')) {
    OutJ @{ code = 2; msg = 'bad op (status|on|off)'; result = $null }
    exit 0
}

function Stop-DeskFlow {
    # Turning on RustDesk also closes DeskFlow (built-in, no external deskflow.off call).
    try {
        $ds = Get-Service -Name 'Deskflow' -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $ds) {
            $ds = Get-Service -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -match 'Deskflow|DeskFlow' } | Select-Object -First 1
        }
        if ($ds) {
            try { $ds.Refresh(); if ($ds.Status -ne 'Stopped') { Stop-Service -Name $ds.Name -Force -ErrorAction SilentlyContinue } } catch {}
        }
        $dprocs = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -ieq 'deskflow' -or $_.Name -ieq 'deskflow-core' -or $_.Name -ieq 'deskflow-daemon' })
        if ($dprocs.Count -gt 0) { $dprocs | Stop-Process -Force -ErrorAction SilentlyContinue }
        Start-Sleep -Milliseconds 500
        $dprocs = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -ieq 'deskflow' -or $_.Name -ieq 'deskflow-core' -or $_.Name -ieq 'deskflow-daemon' })
        if ($dprocs.Count -gt 0) {
            $dprocs | Stop-Process -Force -ErrorAction SilentlyContinue
            Start-Sleep -Milliseconds 300
        }
    } catch {}
}

function Get-Status([string]$op) {
    $procs = Get-RustProcs
    $svc = Get-RustService
    $svcState = $null
    $svcRunning = $false
    if ($svc) {
        try { $svc.Refresh(); $svcState = $svc.Status.ToString(); $svcRunning = ($svc.Status -eq 'Running') } catch {}
    }
    $version = ''
    try { $version = (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion } catch {}
    if (-not $version) { $version = (Get-Item -LiteralPath $exe).VersionInfo.FileVersion }
    $res = [ordered]@{
        installed = $true
        running   = (($procs.Count -gt 0) -or $svcRunning)
        op        = $op
        path      = $exe
        processes = $procs.Count
    }
    if ($version) { $res.version = $version }
    if ($svc) { $res.service = $svcState }
    return $res
}

try {
    if ($Op -eq 'status') {
        OutJ @{ code = 0; msg = 'ok'; result = (Get-Status 'status') }
        exit 0
    }

    if ($Op -eq 'on') {
        Stop-DeskFlow
        $st = Get-Status 'on'
        if ($st.running) {
            OutJ @{ code = 0; msg = 'ok'; result = $st }
            exit 0
        }
        $svc = Get-RustService
        if ($svc) {
            try { Start-Service -Name $svc.Name -ErrorAction Stop } catch {
                try { & sc.exe start $svc.Name | Out-Null } catch {}
            }
            $i = 0
            while ($i -lt 15) {
                Start-Sleep -Milliseconds 200
                try { $svc.Refresh(); if ($svc.Status -eq 'Running') { break } } catch {}
                $i++
            }
            # launch tray so the app runs in user session too (matches normal installed state)
            $hasTray = $false
            try {
                $hasTray = @(Get-CimInstance Win32_Process -Filter "Name='rustdesk.exe' OR Name='RustDesk.exe'" -ErrorAction SilentlyContinue | Where-Object { $_.CommandLine -match '--tray' }).Count -gt 0
            } catch {}
            if (-not $hasTray) {
                try { Start-Process -FilePath $exe -ArgumentList '--tray' | Out-Null } catch {}
            }
        } else {
            try { Start-Process -FilePath $exe | Out-Null } catch {
                OutJ @{ code = 1; msg = ('启动失败: ' + $_.Exception.Message); result = (Get-Status 'on') }
                exit 0
            }
        }
        $ok = $false
        $i = 0
        while ($i -lt 20) {
            Start-Sleep -Milliseconds 200
            $cur = Get-Status 'on'
            if ($cur.running) { $ok = $true; break }
            $i++
        }
        if (-not $ok) {
            OutJ @{ code = 1; msg = '启动后未检测到 RustDesk 进程'; result = (Get-Status 'on') }
            exit 0
        }
        OutJ @{ code = 0; msg = 'ok'; result = (Get-Status 'on') }
        exit 0
    }

    # op = off
    $svc = Get-RustService
    if ($svc) {
        try { Stop-Service -Name $svc.Name -Force -ErrorAction SilentlyContinue } catch {}
    }
    $procs = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -ieq 'rustdesk' -or $_.Name -ieq 'RuntimeBroker_rustdesk' })
    if ($procs.Count -gt 0) {
        $procs | Stop-Process -Force -ErrorAction SilentlyContinue
    }
    Start-Sleep -Milliseconds 800
    if ($svc) {
        try {
            $svc.Refresh()
            if ($svc.Status -eq 'Running') { Stop-Service -Name $svc.Name -Force -ErrorAction SilentlyContinue }
        } catch {}
    }
    $left = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -ieq 'rustdesk' -or $_.Name -ieq 'RuntimeBroker_rustdesk' })
    if ($left.Count -gt 0) {
        $left | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 400
    }
    $now = Get-Status 'off'
    if ($now.running) {
        OutJ @{ code = 1; msg = '关闭失败：RustDesk 仍在运行'; result = $now }
        exit 0
    }
    OutJ @{ code = 0; msg = 'ok'; result = $now }
} catch {
    OutJ @{ code = 1; msg = ('RustDesk 操作失败: ' + $_.Exception.Message); result = $null }
}
exit 0
