param([int]$Preset)
# 播放预设音频：presets/ 目录下按文件名排序，Preset 为 1-based 序号
# 输出 {"code":0,"msg":"ok","result":{"preset":N,"file":"..."}}
$ErrorActionPreference = 'Stop'
function OutJ($o) { Write-Output ($o | ConvertTo-Json -Depth 6 -Compress) }
try {
    $root = Split-Path -Parent $PSScriptRoot
    $pdir = Join-Path $root 'presets'
    if (-not (Test-Path $pdir)) {
        OutJ @{ code = 4; msg = 'no presets dir'; result = $null }
        exit 0
    }
    $files = @(Get-ChildItem -Path $pdir -File | Sort-Object Name)
    if ($files.Count -eq 0) {
        OutJ @{ code = 4; msg = 'no preset files'; result = $null }
        exit 0
    }
    if ($Preset -lt 1 -or $Preset -gt $files.Count) {
        OutJ @{ code = 2; msg = ("preset out of range 1.." + $files.Count); result = $null }
        exit 0
    }
    $f = $files[$Preset - 1]
    Add-Type -AssemblyName PresentationCore
    $player = New-Object System.Windows.Media.MediaPlayer
    $player.Open([Uri]$f.FullName)
    $player.Play()
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while (-not $player.NaturalDuration.HasTimeSpan -and $sw.ElapsedMilliseconds -lt 3000) {
        Start-Sleep -Milliseconds 100
    }
    if ($player.NaturalDuration.HasTimeSpan) {
        $ms = [int]$player.NaturalDuration.TimeSpan.TotalMilliseconds
    } else { $ms = 5000 }
    Start-Sleep -Milliseconds ($ms + 150)
    $player.Stop()
    $player.Close()
    OutJ @{ code = 0; msg = 'ok'; result = @{ preset = $Preset; file = $f.Name; ms = $ms } }
} catch {
    OutJ @{ code = 1; msg = ('play failed: ' + $_.Exception.Message); result = $null }
}
exit 0
