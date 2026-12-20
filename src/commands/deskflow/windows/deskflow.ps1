param([string]$Op = "status")
# DeskFlow launcher (status / on / off).
# Output unified JSON {"code":0,"msg":"ok","result":{...}}
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
$ErrorActionPreference = 'Stop'
function OutJ($o) { Write-Output ($o | ConvertTo-Json -Depth 6 -Compress) }

function Find-App {
    $cands = @()
    if ($env:BROADCAST_DESKFLOW_EXE) { $cands += $env:BROADCAST_DESKFLOW_EXE }
    foreach ($root in @($env:ProgramFiles, ${env:ProgramFiles(x86)})) {
        if ($root) {
            foreach ($d in @('Deskflow', 'DeskFlow')) {
                $cands += (Join-Path $root (Join-Path $d 'deskflow.exe'))
            }
        }
    }
    if ($env:LOCALAPPDATA) {
        $cands += (Join-Path $env:LOCALAPPDATA 'Programs\Deskflow\deskflow.exe')
        $cands += (Join-Path $env:LOCALAPPDATA 'Programs\DeskFlow\deskflow.exe')
    }
    try {
        $w = (& where.exe deskflow 2>$null | Select-Object -First 1)
        if ($w) { $cands += $w }
    } catch {}
    foreach ($root in @('HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
                        'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall',
                        'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall')) {
        try {
            Get-ChildItem $root -ErrorAction SilentlyContinue | ForEach-Object {
                $p = Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue
                if ($p -and $p.DisplayName -match 'Deskflow|DeskFlow') {
                    if ($p.InstallLocation) { $cands += (Join-Path $p.InstallLocation 'deskflow.exe') }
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

function Get-DeskService {
    $s = Get-Service -Name 'Deskflow' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($s) { return $s }
    return (Get-Service -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -match 'Deskflow|DeskFlow' } | Select-Object -First 1)
}

function Get-DeskProcs {
    # GUI (deskflow), core (deskflow-core), daemon service (deskflow-daemon)
    return @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -ieq 'deskflow' -or $_.Name -ieq 'deskflow-core' -or $_.Name -ieq 'deskflow-daemon' })
}

function Get-DeskActive {
    # active = GUI or core running (daemon alone is just the helper service)
    return @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -ieq 'deskflow' -or $_.Name -ieq 'deskflow-core' })
}

$exe = Find-App
if (-not $exe) {
    OutJ @{ code = 4; msg = 'DeskFlow 未安装'; result = @{ installed = $false; running = $false; op = $Op } }
    exit 0
}

if ($Op -notin @('status', 'on', 'off')) {
    OutJ @{ code = 2; msg = 'bad op (status|on|off)'; result = $null }
    exit 0
}

function Get-Status([string]$op) {
    $procs = Get-DeskProcs
    $active = Get-DeskActive
    $svc = Get-DeskService
    $svcState = $null
    if ($svc) {
        try { $svc.Refresh(); $svcState = $svc.Status.ToString() } catch {}
    }
    $version = ''
    try { $version = (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion } catch {}
    if (-not $version) { try { $version = (Get-Item -LiteralPath $exe).VersionInfo.FileVersion } catch {} }
    $res = [ordered]@{
        installed = $true
        running   = ($active.Count -gt 0)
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
        $cur = Get-Status 'on'
        if ($cur.running) {
            OutJ @{ code = 0; msg = 'ok'; result = $cur }
            exit 0
        }
        $svc = Get-DeskService
        if ($svc) {
            try {
                $svc.Refresh()
                if ($svc.Status -ne 'Running') { Start-Service -Name $svc.Name -ErrorAction Stop }
            } catch {
                try { & sc.exe start $svc.Name | Out-Null } catch {}
            }
            $i = 0
            while ($i -lt 15) {
                Start-Sleep -Milliseconds 200
                try { $svc.Refresh(); if ($svc.Status -eq 'Running') { break } } catch {}
                $i++
            }
        }
        # Start GUI (config startCoreWithGui=true starts core as needed)
        $hasGui = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -ieq 'deskflow' }).Count -gt 0
        if (-not $hasGui) {
            try { Start-Process -FilePath $exe | Out-Null } catch {
                OutJ @{ code = 1; msg = ('启动失败: ' + $_.Exception.Message); result = (Get-Status 'on') }
                exit 0
            }
        }
        $ok = $false
        $i = 0
        while ($i -lt 25) {
            Start-Sleep -Milliseconds 200
            if ((Get-DeskActive).Count -gt 0) { $ok = $true; break }
            $i++
        }
        if (-not $ok) {
            OutJ @{ code = 1; msg = '启动后未检测到 Deskflow 进程'; result = (Get-Status 'on') }
            exit 0
        }
        OutJ @{ code = 0; msg = 'ok'; result = (Get-Status 'on') }
        exit 0
    }

    # op = off
    $svc = Get-DeskService
    if ($svc) {
        try { Stop-Service -Name $svc.Name -Force -ErrorAction SilentlyContinue } catch {}
    }
    $procs = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -ieq 'deskflow' -or $_.Name -ieq 'deskflow-core' -or $_.Name -ieq 'deskflow-daemon' })
    if ($procs.Count -gt 0) { $procs | Stop-Process -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 800
    if ($svc) {
        try {
            $svc.Refresh()
            if ($svc.Status -eq 'Running') { Stop-Service -Name $svc.Name -Force -ErrorAction SilentlyContinue }
        } catch {}
    }
    $left = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -ieq 'deskflow' -or $_.Name -ieq 'deskflow-core' -or $_.Name -ieq 'deskflow-daemon' })
    if ($left.Count -gt 0) {
        $left | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 400
    }
    $now = Get-Status 'off'
    if ($now.running) {
        OutJ @{ code = 1; msg = '关闭失败：Deskflow 仍在运行'; result = $now }
        exit 0
    }
    if ($now.service -eq 'Running') {
        OutJ @{ code = 1; msg = '关闭失败：Deskflow 服务仍在运行'; result = $now }
        exit 0
    }
    OutJ @{ code = 0; msg = 'ok'; result = $now }
} catch {
    OutJ @{ code = 1; msg = ('Deskflow 操作失败: ' + $_.Exception.Message); result = $null }
}
exit 0
