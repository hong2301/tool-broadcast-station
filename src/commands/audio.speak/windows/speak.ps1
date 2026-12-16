param([string]$Text)
Add-Type -AssemblyName System.Speech
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
$s.Speak($Text)
Write-Output '{"code":0,"msg":"spoken","result":null}'
