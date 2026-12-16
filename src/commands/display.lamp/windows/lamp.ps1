param([string]$Op = "on", [string]$Screen = "all", [string]$Color = "white")
# Screen lamp: calls the externally deployed screen-lamp tool.
# op=on : turn off any existing lamps first, then launch one window per screen
#         (screen = "all" or "0" or "0,1")
# op=off: close all screen-lamp windows (tool's own `off`)
# Output unified JSON {"code":0,"msg":"started","result":{...}}
$ErrorActionPreference = 'Stop'
function OutJ($o) { Write-Output ($o | ConvertTo-Json -Depth 6 -Compress) }

function Find-Exe {
    $cands = @()
    if ($env:BROADCAST_LAMP_EXE) { $cands += $env:BROADCAST_LAMP_EXE }
    $cands += @("D:/Program Files/screen-lamp/screen-lamp.exe", "C:/Program Files/screen-lamp/screen-lamp.exe")
    if ($env:ProgramFiles) { $cands += (Join-Path $env:ProgramFiles "screen-lamp/screen-lamp.exe") }
    if (${env:ProgramFiles(x86)}) { $cands += (Join-Path ${env:ProgramFiles(x86)} "screen-lamp/screen-lamp.exe") }
    foreach ($c in $cands) { if ($c -and (Test-Path $c)) { return $c } }
    return $null
}

$exe = Find-Exe
if (-not $exe) {
    OutJ @{ code = 4; msg = 'screen-lamp not installed'; result = $null }
    exit 0
}

try {
    if ($Op -eq "off") {
        $out = & $exe off 2>&1 | Out-String
        $line = ($out -split "`r?`n" | Where-Object { $_.Trim() -ne '' } | Select-Object -Last 1)
        if ($line) { Write-Output $line.Trim() } else { OutJ @{ code = 0; msg = 'closed'; result = $null } }
        exit 0
    }
    if ($Op -ne "on") {
        OutJ @{ code = 2; msg = 'bad op (on|off)'; result = $null }
        exit 0
    }
    # 1) turn off existing lamp windows first (each `on` spawns a new process, they would stack)
    try { & $exe off *> $null } catch { }
    Start-Sleep -Milliseconds 800   # taskkill is async: wait until old screen-lamp processes are gone, otherwise the fresh `on` gets killed too

    # 2) parse screen list: "all" or "0" or "0,1"
    $targets = @()
    if ($Screen -eq "" -or $Screen -ieq "all") { $targets = @("all") }
    else {
        foreach ($p in ($Screen -split ",")) {
            $t = $p.Trim()
            if ($t -match '^\d+$') { $targets += $t }
            elseif ($t -ieq "all") { $targets = @("all"); break }
        }
    }
    if ($targets.Count -eq 0) {
        OutJ @{ code = 2; msg = 'bad screen (all|index[,index])'; result = $null }
        exit 0
    }
    foreach ($t in $targets) {
        $argList = @("on")
        if ($t -eq "all") { $argList += "--all" } else { $argList += @("--screen", $t) }
        if ($Color) { $argList += @("--color", $Color) }
        Start-Process -FilePath $exe -ArgumentList $argList -WindowStyle Normal | Out-Null
    }
    Start-Sleep -Milliseconds 250   # short settle so started windows are really up when we report
    OutJ @{ code = 0; msg = 'started'; result = @{ screens = ($targets -join ","); color = $Color } }
} catch {
    OutJ @{ code = 1; msg = ('screen-lamp failed: ' + $_.Exception.Message); result = $null }
}
exit 0
