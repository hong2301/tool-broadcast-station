param()
# List preset audio files in sibling audio.play/presets (sorted by file name)
# Output: {"code":0,"msg":"ok","result":{"presets":[{"index":1,"file":"01_xxx.wav","name":"xxx"}]}}
$ErrorActionPreference = 'Continue'
function OutJ($o) { Write-Output ($o | ConvertTo-Json -Depth 6 -Compress) }
try {
    # tools/audio.presets/windows/list_presets.ps1 -> tools
    $tools = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
    $pdir = Join-Path $tools 'audio.play/presets'
    if (-not (Test-Path $pdir)) {
        OutJ @{ code = 0; msg = 'ok'; result = @{ presets = @() } }
        exit 0
    }
    $files = @(Get-ChildItem -Path $pdir -File |
        Where-Object { $_.Extension -match '^\.(wav|mp3|m4a|ogg|aac|flac)$' } |
        Sort-Object Name)
    $i = 0
    $list = @()
    foreach ($f in $files) {
        $i++
        $nm = [System.IO.Path]::GetFileNameWithoutExtension($f.Name) -replace '^\d+[_\-\s]*', ''
        if (-not $nm) { $nm = $f.Name }
        $list += @{ index = $i; file = $f.Name; name = $nm }
    }
    OutJ @{ code = 0; msg = 'ok'; result = @{ presets = @($list) } }
} catch {
    OutJ @{ code = 1; msg = ('list presets failed: ' + $_.Exception.Message); result = $null }
}
exit 0
