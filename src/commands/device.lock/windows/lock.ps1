param([string]$Op = "status", [string]$Target = "builtin")
# Device lock: calls the externally deployed windowLock.exe (WMI/PnP/ i8042prt driver start)
# op=status|list : read-only JSON status (no UAC)
# op=on|off      : lock/unlock; target=builtin or group/key/substring (UAC prompt on the machine)
# Output: the tool's own unified JSON {code,msg,result} (pretty multi-line is fine)
$ErrorActionPreference = 'Stop'

function OutJ($o) { Write-Output ($o | ConvertTo-Json -Depth 6 -Compress) }

function Find-Exe {
    $cands = @()
    if ($env:BROADCAST_DEVICELOCK_EXE) { $cands += $env:BROADCAST_DEVICELOCK_EXE }
    $cands += @(
        "D:/Program Files/device_lock/windowLock.exe",
        "C:/Program Files/device_lock/windowLock.exe",
        "C:/Users/86150/bin/windowLock.exe"
    )
    if ($env:USERPROFILE) { $cands += (Join-Path $env:USERPROFILE "bin/windowLock.exe") }
    if ($env:ProgramFiles) { $cands += (Join-Path $env:ProgramFiles "device_lock/windowLock.exe") }
    foreach ($c in $cands) { if ($c -and (Test-Path $c)) { return $c } }
    $cmd = Get-Command windowLock.exe -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    return $null
}

$exe = Find-Exe
if (-not $exe) {
    OutJ @{ code = 4; msg = 'windowLock not installed'; result = $null }
    exit 0
}

$opn = $Op.ToLower()
$argList = @()
if ($opn -eq "status" -or $opn -eq "list") {
    $argList = @("-$opn")
} elseif ($opn -eq "on" -or $opn -eq "off") {
    $sel = $Target
    if (-not $sel -or -not $sel.Trim()) { $sel = "builtin" }
    $argList = @("-$opn", $sel.Trim())
} else {
    OutJ @{ code = 2; msg = 'bad op (status|list|on|off)'; result = $null }
    exit 0
}

try {
    $out = & $exe @argList | Out-String
    $txt = ($out -as [string]).Trim()
    if ($txt) { Write-Output $txt }
    else { OutJ @{ code = 1; msg = 'windowLock no output'; result = $null } }
} catch {
    OutJ @{ code = 1; msg = ('windowLock failed: ' + $_.Exception.Message); result = $null }
}
exit 0
