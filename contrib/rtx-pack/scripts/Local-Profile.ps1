# The launcher and shader warm-up must use identical rules for their shared cache.
function Get-VictoryWaveRules([string]$SettingsDir) {
    $path = Join-Path $SettingsDir 'wave-profile.txt'
    if ([IO.File]::Exists($path)) { [IO.File]::ReadAllText($path).Trim() }
}
