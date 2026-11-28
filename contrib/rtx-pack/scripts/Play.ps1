param(
    [switch]$SeriesX,
    [ValidateSet('off', 'dlaa', 'quality', 'balanced', 'performance')][string]$Dlss = 'quality',
    [switch]$FrameGen,
    [string]$GameDir = '',
    [switch]$GamepadOnly,
    [switch]$MemoryLog,
    [switch]$MemoryStack,
    # Which build: auto (Zen 3 build on AMD Ryzen 5000 and newer, else the portable one), zen3 or generic.
    [ValidateSet('auto', 'zen3', 'avx2', 'generic')][string]$Cpu = 'auto',
    # Emulator settings for a test, e.g. -Set VICTORY_CARD_WINDOWS_MB=700,VICTORY_WIDE_SPIN=0
    [string[]]$Set = @()
)
$ErrorActionPreference = 'Stop'
$preload = $env:VICTORY_PRELOAD -eq '1'
$pack = Split-Path $PSScriptRoot -Parent
. (Join-Path $PSScriptRoot 'Pick-Exe.ps1')
$exe = Get-VictoryExe $pack $Cpu
# The game folder: given, remembered, beside this folder, or picked once in a folder window.
. (Join-Path $PSScriptRoot 'Find-Game.ps1')
$GameDir = Find-GameDir $pack $GameDir
$title = Join-Path $GameDir 'game_scarlett_master.exe'

$running = @(Get-Process -Name victory,victory-zen3,victory-avx2,victory-generic,game_scarlett_master -ErrorAction SilentlyContinue)
if ($running) { Write-Host "The game is already running (PID $($running.Id -join ', '))."; exit 3 }

$home_ = Join-Path $env:LOCALAPPDATA 'VIctory-RTX-Pack'
$settings = [ordered]@{
    VICTORY_GAME_DIR = $GameDir
    VICTORY_CACHE_DIR = Join-Path $home_ 'cache'
    VICTORY_DATA_DIR = Join-Path $home_ 'data'
    # foxhound's play-foxhound.ps1 set
    VICTORY_THIN = '1'; VICTORY_JOIN_PARTS = '8'; VICTORY_RELAY = '2'; VICTORY_RELAY_COPY = '1'; VICTORY_WIDE_BACK = '1'
    VICTORY_CARD_REHASH_RUNS = '1'; VICTORY_JOIN_COPIES = '1'; VICTORY_CARD_STEPS = '2'; VICTORY_CARD_AWAKE = '1'
    VICTORY_CARD_BUFFERS_MIN_KB = '64'; VICTORY_INDIRECT_WINDOW = '1'; VICTORY_INDIRECT_BATCH = '2'
    VICTORY_UPLOAD_AHEAD = '1'; VICTORY_SHOW_AFTER = '1'; VICTORY_MAP_THREADS = '1'
    VICTORY_WC_NO_BACK = '1'; VICTORY_WC_NO_BACK_MIN_KB = '1024'
    VICTORY_SOFT_VIEWS = 'copies'
    VICTORY_TEXTURE_POOL = '1'; VICTORY_RIPE_BLOCKS = '0'; VICTORY_TEXTURE_NO_WAIT = '1'; VICTORY_TEXTURE_CATCHUP = '0'
    VICTORY_TEXTURE_STAGE_MS = '16'; VICTORY_LEVELS_ON_DEMAND = '0'
    VICTORY_PRELUDE_UPLOADS = '1'; VICTORY_SHOW_NEW_LATER = '1'; VICTORY_POOL_SMALL = '1'; VICTORY_TABLED_REREAD = '1'
    VICTORY_QUEUE_HOST_TEXTURES = '0'
    VICTORY_HEAP_SYNC_FIRST = '1'; VICTORY_SYNC_IN_PLACE = '1'; VICTORY_SPANS_QUICK = '1'; VICTORY_SYNC_FINE = '1'
    VICTORY_HEAP_SYNC_AT_SUBMIT = '1'
    VICTORY_AMBIENT = '0.8'; VICTORY_AMBIENT_AIR = '1.5'; VICTORY_AMBIENT_SPECULAR = '1'
    VICTORY_EARLY_DEPTH = '1'
    VICTORY_PIPELINE_BOOK = '1'
    # One allowance per source frame. Generated presents must not reset it.
    VICTORY_WORLD_PIPELINE_WAIT_MS = '8'
    # The opt-in MaxFPS profile was compared with this driver query cache off and on.
    VICTORY_TEXTURE_ALLOCATION_CACHE = '1'
    # ChatGPT's measured additions (in this build)
    VICTORY_SCRATCH_BALANCE = '1'; VICTORY_SCRATCH_LARGE_RESERVE_MIB = '64'
    VICTORY_VIEW_LOOKUP_CACHE = '1'; VICTORY_PLACED_SHAPE_CACHE = '1'
    VICTORY_STREAMLINE_PRESENT = '1'
    # Stores and copies into guarded memory done beside the guards (no VirtualProtect, no lock), and the
    # worker pool kept awake 100 us between jobs: +1.4 and +2.4 FPS on an RTX 5070 + Ryzen 9 5950X
    VICTORY_STORE_BESIDE = '1'; VICTORY_COPY_BESIDE = '1'; VICTORY_WIDE_SPIN = '100'
    # Write faults of the game's threads open guarded memory without the guards' lock, and the lock is
    # waited for awake 30 us before sleeping: the game's threads waited 30-38 ms a frame for it, 7-8 after
    VICTORY_FAULT_UNLOCKED = '1'; VICTORY_GUARDS_SPIN = '30'
    # Antigravity + ChatGPT ABBA-verified CPU submission & frame-pacing stack (Wave 1 + Wave 2b 3949412:
    # CARD_STEPS_FAST + FILL_PLAN, parallel sync+check, fast batch steps, adaptive chunked refresh, async landed list recycle,
    # low-priority async D3D12 drop thread POOL_DROP_ASYNC, atomic WIDE_FAST + fused Batch::prepare_runs,
    # bounded exact RecentWrites journal cache, persistent static sampler order, AES-NI texture digest)
    VICTORY_CARD_STEPS_FAST = '1'; VICTORY_CARD_SYNC_FAST = '2'; VICTORY_BATCH_STEPS_FAST = '1'
    VICTORY_REFRESH_CHUNKED = '1'; VICTORY_LAND_ASYNC = '1'
    VICTORY_POOL_DROP_ASYNC = '1'; VICTORY_WIDE_FAST = '1'; VICTORY_RECENT_WRITES = '1'; VICTORY_SAMPLER_ORDER = '1'
    # Wave 3 (Antigravity, ABBA on the new save: +0.95 FPS, p99 109 -> 81 ms, frames >=100 ms 6 -> 1)
    VICTORY_LAND_LOCKFREE = '1'; VICTORY_WATCH_ASK_FAST = '1'; VICTORY_GUARD_HOLES_FAST = '1'
    # Sony pads over USB or Bluetooth, including the DS4 USB adapter. Rumble also works alongside an Xbox pad.
    VICTORY_DUALSENSE = '1'
    # No 30 FPS cap (both host clock and title frame rate unlocked)
    VICTORY_FRAME_INTERVAL_US = '1000'; VICTORY_FRAME_INTERVAL_MS = '1'; VICTORY_TITLE_FPS = '0'
    # "PLAYER (A)" on the start screen pressed inside the emulator (no keyboard takeover)
    VICTORY_KEYS = '12:Enter,16:Enter,20:Enter'
    # Keyboard and mouse as on PC: the mouse is the camera, Caps Lock switches walking / driving,
    # the keys are in kbm-profile.txt beside Play.cmd (edit it, restart the game)
    VICTORY_KBM = '1'; VICTORY_KBM_PROFILE = Join-Path $pack 'kbm-profile.txt'
    VICTORY_LOG = 'info'
}
. (Join-Path $PSScriptRoot 'Memory-Options.ps1')
Set-VictoryMemoryOptions -Settings $settings -Full:$MemoryStack
if ($MemoryStack) { $settings.VICTORY_CACHE_DIR = Join-Path $home_ 'cache-memory-stack' }
# F1 settings menu persistence: saves immediately to victory-settings[-seriesx].txt and applies at next start.
$useSeriesX = [bool]$SeriesX
$useDlss = $Dlss
$useFrameGen = [bool]$FrameGen
$res = '1440'
$menuFile = Join-Path $home_ $(if ($SeriesX) { 'victory-settings-seriesx.txt' } else { 'victory-settings.txt' })
$menuPlay = Join-Path $pack 'scripts\Play.ps1'
$restartArgs = @()
if ($SeriesX) { $restartArgs += '-SeriesX' }
if ($MemoryStack) { $restartArgs += '-MemoryStack' }
if ($MemoryLog) { $restartArgs += '-MemoryLog' }
if ($GamepadOnly) { $restartArgs += '-GamepadOnly' }
if ($Cpu -ne 'auto') { $restartArgs += "-Cpu $Cpu" }
$settings['VICTORY_MENU_ARGS'] = $restartArgs -join ' '
$settings['VICTORY_MENU_FILE'] = $menuFile
$settings['VICTORY_MENU_PLAY'] = $menuPlay
$menuValues = @{
    VICTORY_MENU_CONSOLE = if ($useSeriesX) { 'series-x' } else { 'series-s' }
    VICTORY_MENU_S_RES = ''
    VICTORY_MENU_RES = $res
    VICTORY_MENU_DLSS = $useDlss
    VICTORY_MENU_FPS = '1000'
    VICTORY_MENU_FRAMEGEN = if ($useFrameGen) { '2' } else { '0' }
}
$menuChoices = @{
    VICTORY_MENU_CONSOLE = @('series-s', 'series-x')
    VICTORY_MENU_S_RES = @('1080', '720', '626', '540')
    VICTORY_MENU_RES = @('1440', '1080to1440', '4k')
    VICTORY_MENU_DLSS = @('off', 'dlaa', 'quality', 'balanced', 'performance')
    VICTORY_MENU_FPS = @('1000', '120', '60', '30')
    VICTORY_MENU_FRAMEGEN = @('0', '2', '3', '4', '5', '6')
}
$menuDirect = @(
    'VICTORY_FPS_LINE', 'VICTORY_PANEL', 'VICTORY_FULLSCREEN', 'VICTORY_MOUSE_CAPTURE',
    'VICTORY_IME_ENGLISH', 'VICTORY_DLSS_PRESET', 'VICTORY_AMBIENT', 'VICTORY_AMBIENT_SPECULAR',
    'VICTORY_AMBIENT_AIR', 'VICTORY_BVH_BUILDER', 'VICTORY_WATER_LIGHT', 'VICTORY_LEAVE_OUT',
    'VICTORY_EARLY_DEPTH', 'VICTORY_WC_NO_BACK', 'VICTORY_SOFT_VIEWS', 'VICTORY_TEXTURE_NO_WAIT',
    'VICTORY_RELAY', 'VICTORY_CARD_STEPS', 'VICTORY_INDIRECT_BATCH', 'VICTORY_CARD_BUFFERS_MIN_KB',
    'VICTORY_PORT_CONSTANTS', 'VICTORY_TEARING'
)
if (Test-Path -LiteralPath $menuFile -PathType Leaf) {
    foreach ($line in [IO.File]::ReadAllLines($menuFile)) {
        if ($line -cnotmatch '^\s*(VICTORY_[A-Z0-9_]+)\s*=(.*)$') { continue }
        $mk = $Matches[1]; $mv = $Matches[2].Trim()
        if ($menuChoices.ContainsKey($mk) -and $menuChoices[$mk] -ccontains $mv) {
            $menuValues[$mk] = $mv
        } elseif ($menuDirect -ccontains $mk) {
            if ($mv -eq '') { $settings.Remove($mk) } else { $settings[$mk] = $mv }
        }
    }
    if (-not $PSBoundParameters.ContainsKey('SeriesX')) { $useSeriesX = ($menuValues.VICTORY_MENU_CONSOLE -eq 'series-x') }
    $res = $menuValues.VICTORY_MENU_RES
    if (-not $PSBoundParameters.ContainsKey('Dlss')) { $useDlss = $menuValues.VICTORY_MENU_DLSS }
    $mfps = [int]$menuValues.VICTORY_MENU_FPS
    if ($mfps -eq 1000) {
        $settings['VICTORY_FRAME_INTERVAL_US'] = '1000'
        $settings['VICTORY_FRAME_INTERVAL_MS'] = '1'
        $settings['VICTORY_TITLE_FPS'] = '0'
    } else {
        $settings['VICTORY_FRAME_INTERVAL_US'] = [string][int][Math]::Round(1000000 / $mfps)
        $settings['VICTORY_FRAME_INTERVAL_MS'] = (1000.0 / $mfps).ToString('0.######', [Globalization.CultureInfo]::InvariantCulture)
        $settings['VICTORY_TITLE_FPS'] = [string]$mfps
    }
    if (-not $PSBoundParameters.ContainsKey('FrameGen')) {
        $useFrameGen = ($useDlss -ne 'off' -and $menuValues.VICTORY_MENU_FRAMEGEN -ne '0')
    } else {
        $useFrameGen = ($useDlss -ne 'off' -and [bool]$FrameGen)
    }
    if ($useFrameGen) {
        $settings['VICTORY_FRAMEGEN_X'] = if ($menuValues.VICTORY_MENU_FRAMEGEN -ne '0') { $menuValues.VICTORY_MENU_FRAMEGEN } else { '2' }
    } else {
        $menuValues.VICTORY_MENU_FRAMEGEN = '0'
    }
}
$picture = Get-VictorySeriesSPicture $useDlss $menuValues.VICTORY_MENU_S_RES (!$useSeriesX) ($PSBoundParameters.ContainsKey('Dlss'))
$useDlss = $picture.Dlss
$menuValues.VICTORY_MENU_S_RES = $picture.Height
$menuValues.VICTORY_MENU_CONSOLE = if ($useSeriesX) { 'series-x' } else { 'series-s' }
$logs = Join-Path $home_ 'logs'
. (Join-Path $PSScriptRoot 'Local-Profile.ps1')
$waveRules = Get-VictoryWaveRules $home_
if ($waveRules) { $settings['VICTORY_REPLAYED_WAVE_RULES'] = $waveRules }
if (!$useSeriesX) {
    . (Join-Path $PSScriptRoot 'Drive-Waits.ps1')
    $pinsPath = Join-Path $home_ 'pso-pins-series-s.txt'
    $pins = @()
    if ([IO.File]::Exists($pinsPath)) {
        $pins = @([IO.File]::ReadLines($pinsPath) | ForEach-Object { $_.Trim() } |
            Where-Object { $_ -cmatch '^[0-9a-f]{32}$' } | Select-Object -Unique | Select-Object -First 20)
    }
    $learned = @(Get-VictoryDriveWaitKeys -Directory $logs -Pinned $pins -Capacity 33)
    $prefetch = $pins + $learned
    if ($prefetch.Count) { $settings['VICTORY_PREFETCH_KEYS'] = $prefetch -join ',' }
    $settings['VICTORY_PIPELINE_WAIT_TRACE'] = '1'
}
$menuValues.VICTORY_MENU_DLSS = $useDlss
if (-not $useFrameGen) { $menuValues.VICTORY_MENU_FRAMEGEN = '0' }
foreach ($mk in $menuValues.Keys) { $settings[$mk] = $menuValues[$mk] }
if ($useSeriesX) {
    if ($res -eq '1440') { $settings.VICTORY_NATIVE_1440P = '1' } elseif ($res -eq '1080to1440') { $settings.VICTORY_RENDER_1080P = '1' }
}
# (From Play.cmd a list comes as one string: split on commas.)
foreach ($pair in (($Set -join ',') -split ',' | Where-Object { $_ })) {
    $k, $v = $pair -split '=', 2
    if ($k -match '^VICTORY_[A-Z0-9_]+$' -and $null -ne $v) { $settings[$k] = $v; Write-Host "Set:   $k=$v" } else { Write-Host "Not a setting: $pair" }
}
if ($GamepadOnly) { $settings.Remove('VICTORY_KBM'); $settings.Remove('VICTORY_KBM_PROFILE') }
if ($useDlss -ne 'off') {
    $sl = Join-Path $pack '..\..\nvidia-sdk\Streamline\bin\x64'
    if (Test-Path (Join-Path $sl 'sl.interposer.dll')) {
        $settings.VICTORY_DLSS = '1'; $settings.VICTORY_DLSS_MODE = $useDlss; $settings.VICTORY_STREAMLINE_DIR = $sl
        if ($useFrameGen) {
            $settings.VICTORY_FRAMEGEN = '1'
            if (-not $settings.Contains('VICTORY_FRAMEGEN_X')) { $settings.VICTORY_FRAMEGEN_X = '2' }
            $settings.VICTORY_TEXTURE_ROOM_PERCENT = '80'
        }
    } else {
        Write-Host 'No NVIDIA DLSS files yet: running with the title''s own upscaling. Run Get-NVIDIA-DLSS.cmd once to get them.'
    }
}
if ($useSeriesX -eq $false -and !$settings.VICTORY_DLSS) { $settings.VICTORY_MENU_S_RES = '720' }
if ($settings.VICTORY_BINDLESS_FEEDBACK -eq '1') { $settings.VICTORY_CACHE_DIR = Join-Path $home_ 'cache-memory-stack' }
Get-ChildItem Env:VICTORY_* | ForEach-Object { Remove-Item "Env:$($_.Name)" }
foreach ($k in $settings.Keys) { Set-Item "Env:$k" $settings[$k] }
$console = if ($useSeriesX) { 'series-x' } else { 'series-s' }
New-Item -ItemType Directory -Force $logs | Out-Null
$log = Join-Path $logs ('play-{0}.log' -f (Get-Date -Format 'yyyyMMdd-HHmmss'))
if ($MemoryLog) {
    $env:VICTORY_PIPELINE_WAIT_TRACE = '1'
    $env:VICTORY_MEMORY_MINUTE = '1'
    $env:VICTORY_MEMORY_MINUTE_FILE = [IO.Path]::ChangeExtension($log, '.minute.csv')
    $env:VICTORY_MEMORY_LOG = '1'
    $env:VICTORY_MEMORY_LOG_FILE = [IO.Path]::ChangeExtension($log, '.memory.csv')
    Write-Host "Memory log: $env:VICTORY_MEMORY_LOG_FILE (play at least 5 minutes in the world, then Send-Logs.cmd)"
}
Write-Host "Game:  $title"
Write-Host "Mode:  $console, DLSS $(if ($settings.VICTORY_DLSS) { $useDlss } else { 'off' }), $(if ($settings.VICTORY_KBM) { 'keyboard and mouse as on PC (Caps Lock: walking / driving)' } else { 'gamepad' })"
Write-Host "Log:   $log"
Write-Host 'The first minutes in the world stutter while the card builds its pipelines; later starts are smoother.'
Push-Location $pack
try {
    if ($preload) {
        & $exe preload $GameDir
        if ($LASTEXITCODE -ne 0) { throw "Shader preload failed with exit code $LASTEXITCODE." }
    }
    $record = "RTX-Pack handoff | CPU=$([IO.Path]::GetFileName($exe)) | console=$console | DLSS=$($settings.VICTORY_DLSS_MODE) | guestFPS=$($settings.VICTORY_TITLE_FPS) | framegen=$($settings.VICTORY_FRAMEGEN) | detile=$($settings.VICTORY_GPU_DETILE) | feedback=$($settings.VICTORY_BINDLESS_FEEDBACK)"
    [IO.File]::WriteAllText($log, $record + [Environment]::NewLine, [Text.UTF8Encoding]::new($false))
    & cmd.exe /d /c "`"$exe`" run `"$title`" --console $console --execute >> `"$log`" 2>&1"
    $exitCode = $LASTEXITCODE
} finally { Pop-Location }
if (!$useSeriesX -and [IO.File]::Exists($log)) {
    try { Save-VictoryDriveWaits $log } catch { Write-Warning "Could not record pipeline waits: $_" }
}
Write-Host "Game closed. Log: $log"
exit $exitCode
