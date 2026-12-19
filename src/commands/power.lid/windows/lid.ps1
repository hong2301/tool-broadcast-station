param([string]$Op = "status")
# Lid sleep control (laptops only).
# op=status : query current AC/DC LIDACTION values
# op=on     : open -> lid close does nothing (LIDACTION = 0, no sleep on lid close)
# op=off    : close -> lid close does Sleep (LIDACTION = 1, normal lid sleep)
# Output unified JSON {"code":0,"msg":"ok","result":{...}}
$ErrorActionPreference = 'Stop'
function OutJ($o) { Write-Output ($o | ConvertTo-Json -Depth 8 -Compress) }

$SUB = '4f971e89-eebd-4455-a8de-9e59040e7347'
$SET = '5ca83367-6e45-459f-a27b-476b1d01c936'

function Read-Lid {
    $raw = (& powercfg /query SCHEME_CURRENT $SUB $SET 2>&1 | Out-String)
    $ms = [regex]::Matches($raw, '0x([0-9A-Fa-f]{8})')
    if ($ms.Count -lt 2) { return $null }
    $ac = [Convert]::ToInt32($ms[$ms.Count - 2].Groups[1].Value, 16)
    $dc = [Convert]::ToInt32($ms[$ms.Count - 1].Groups[1].Value, 16)
    return @{ ac = $ac; dc = $dc }
}

function Make-Status($v, [string]$op) {
    return @{
        supported   = $true
        no_sleep    = (($v.ac -eq 0) -and ($v.dc -eq 0))
        lid_sleep   = (($v.ac -eq 1) -and ($v.dc -eq 1))
        keep_awake  = (($v.ac -eq 0) -and ($v.dc -eq 0))
        ac          = $v.ac
        dc          = $v.dc
        op          = $op
    }
}

try {
    if ($Op -notin @('status', 'on', 'off')) {
        OutJ @{ code = 2; msg = 'bad op (status|on|off)'; result = $null }
        exit 0
    }
    $cur = Read-Lid
    if ($null -eq $cur) {
        OutJ @{ code = 4; msg = 'not a laptop (no lid action)'; result = @{ supported = $false; op = $Op } }
        exit 0
    }
    if ($Op -eq 'status') {
        OutJ @{ code = 0; msg = 'ok'; result = (Make-Status $cur 'status') }
        exit 0
    }

    $want = if ($Op -eq 'on') { 0 } else { 1 }
    if ($cur.ac -ne $want -or $cur.dc -ne $want) {
        $null = & powercfg /setacvalueindex SCHEME_CURRENT $SUB $SET $want 2>&1
        $rc1 = $LASTEXITCODE
        $null = & powercfg /setdcvalueindex SCHEME_CURRENT $SUB $SET $want 2>&1
        $rc2 = $LASTEXITCODE
        if ($rc1 -ne 0 -or $rc2 -ne 0) {
            OutJ @{ code = 1; msg = "powercfg set failed (rc=$rc1/$rc2; need admin?)"; result = (Make-Status $cur $Op) }
            exit 0
        }
        $actRaw = (& powercfg /getactivescheme 2>&1 | Out-String)
        $gm = [regex]::Match($actRaw, '[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}')
        if ($gm.Success) { $null = & powercfg /setactive $gm.Value 2>&1 }
    }

    $now = Read-Lid
    if ($null -eq $now) {
        OutJ @{ code = 1; msg = 'lid action query failed after set'; result = $null }
        exit 0
    }
    $st = Make-Status $now $Op
    if ($now.ac -ne $want -or $now.dc -ne $want) {
        OutJ @{ code = 1; msg = 'set not effective'; result = $st }
        exit 0
    }
    OutJ @{ code = 0; msg = 'ok'; result = $st }
} catch {
    OutJ @{ code = 1; msg = ('lid control failed: ' + $_.Exception.Message); result = $null }
}
exit 0
