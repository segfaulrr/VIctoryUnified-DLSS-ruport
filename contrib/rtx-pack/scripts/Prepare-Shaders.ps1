# Prepare-Shaders.ps1 - translates every shader of your copy of the game into this build's cache once (a few
# minutes, all CPU cores), so the game does not translate them while you play. Once the game has run (it writes
# down the pipelines it creates while it loads, in the cache only: they hold the game's own code), it also builds
# all of the card's pipelines ahead (83,000: about half an hour on 16 cores), those the game uses first, so no
# frame waits for one later. Close the window whenever you like: it goes on where it stopped the next time.
#   Prepare-Shaders.cmd          as above
#   Prepare-Shaders.cmd -Quick   shaders only
param([string]$GameDir = '', [ValidateSet('auto', 'zen3', 'avx2', 'generic')][string]$Cpu = 'auto', [switch]$MemoryStack, [switch]$Quick)
$ErrorActionPreference = 'Stop'
$pack = Split-Path $PSScriptRoot -Parent
. (Join-Path $PSScriptRoot 'Pick-Exe.ps1')
$exe = Get-VictoryExe $pack $Cpu
. (Join-Path $PSScriptRoot 'Find-Game.ps1')
$GameDir = Find-GameDir $pack $GameDir
Write-Host 'Перевожу шейдеры, несколько минут (процессор будет загружен) / Translating shaders, a few minutes...'
$running = @(Get-Process -Name victory,victory-zen3,victory-avx2,victory-generic,game_scarlett_master -ErrorAction SilentlyContinue)
if ($running) { Write-Host 'Close the game first.'; exit 3 }
Get-ChildItem Env:VICTORY_* | ForEach-Object { Remove-Item "Env:$($_.Name)" }
$env:VICTORY_GAME_DIR = (Resolve-Path -LiteralPath $GameDir).Path
$env:VICTORY_CACHE_DIR = Join-Path $env:LOCALAPPDATA 'VIctory-RTX-Pack\cache'
if ($MemoryStack) {
    $env:VICTORY_BINDLESS_FEEDBACK = '1'
    $env:VICTORY_CACHE_DIR = Join-Path $env:LOCALAPPDATA 'VIctory-RTX-Pack\cache-memory-stack'
}
. (Join-Path $PSScriptRoot 'Local-Profile.ps1')
$waveRules = Get-VictoryWaveRules (Join-Path $env:LOCALAPPDATA 'VIctory-RTX-Pack')
if ($waveRules) { $env:VICTORY_REPLAYED_WAVE_RULES = $waveRules }
. (Join-Path $PSScriptRoot 'Preload-Progress.ps1')
$logs = Join-Path $env:LOCALAPPDATA 'VIctory-RTX-Pack\logs'
[void][IO.Directory]::CreateDirectory($logs)
$cacheName = if ($MemoryStack) { 'memory-stack' } else { 'standard' }
$log = Join-Path $logs ('prepare-{0}-{1}-{2}.log' -f $cacheName, (Get-Date -Format 'yyyyMMdd-HHmmss-fff'), $PID)
Write-Host "Лог подготовки / Preload log: $log"
Push-Location $pack
try {
    $book = Join-Path $env:VICTORY_CACHE_DIR 'pipelines\known-pipelines.bin'
    if ($Quick -or -not (Test-Path -LiteralPath $book)) {
        $result = Invoke-VictoryPrepare $exe 'shaders' $env:VICTORY_GAME_DIR $log
        if (-not $Quick -and $result -eq 0) {
            Write-Host ''
            Write-Host 'Шейдеры готовы. Конвейеры видеокарты соберутся при первой загрузке игры. После первой игры запустите'
            Write-Host 'Prepare-Shaders.cmd ещё раз: он соберёт их все заранее (можно закрыть в любой момент).'
            Write-Host 'Shaders done. Run Prepare-Shaders.cmd again after the first game: it builds every pipeline ahead.'
        }
    } else {
        Write-Host 'Собираю все конвейеры видеокарты, сначала нужные игре. Через пару минут можно закрыть окно и играть,'
        Write-Host 'остальное доделается в следующий раз. / Building every pipeline, the ones the game uses first.'
        Write-Host 'Каждые 10 секунд появится статус текущего этапа. Поддерживаемые шейдеры остаются в кэше.'
        $result = Invoke-VictoryPrepare $exe 'preload' $env:VICTORY_GAME_DIR $log
    }
}
finally { Pop-Location }
if ($result -ne 0) { exit $result }
Write-Host 'Done.'
