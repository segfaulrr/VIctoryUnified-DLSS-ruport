<#
    Victory Launcher — локальный хост интерфейса.

    Поднимает HTTP-сервер на 127.0.0.1 (порт выбирается свободный), отдаёт
    index.html и небольшой API, затем открывает страницу в Edge или Chrome
    в режиме приложения. Ничего не устанавливает: нужен только PowerShell 5.1
    и браузер на Chromium, оба есть в Windows 10 и 11.

    Сервер слушает через TcpListener, а не HttpListener: второму нужна
    регистрация адреса правами администратора, первому — нет.

    Параметры:
      -Root   папка слоя VIctory (где лежат scripts\play-3070.ps1)
      -Game   путь к исполняемому файлу игры
      -NoOpen не открывать браузер (для отладки: адрес печатается в консоль)
#>

[CmdletBinding()]
param(
    [string]$Root,
    [string]$Game,
    [switch]$NoOpen
)

$LauncherVersion = '1.0.0'
$ErrorActionPreference = 'Stop'
try {
    # Консоль Windows по умолчанию однобайтовая: без этого русский текст в
    # сообщениях превращается в мусор.
    [Console]::OutputEncoding = [Text.Encoding]::UTF8
    $OutputEncoding = [Text.Encoding]::UTF8
} catch { }
$here = Split-Path -Parent $MyInvocation.MyCommand.Path

# Журнал работы рядом со скриптом: если что-то не заводится, этот файл и
# надо присылать — в нём видно и ошибки разбора, и каждый шаг.
try { Start-Transcript -Path (Join-Path $here 'launcher.log') -Force | Out-Null } catch { }

# ─────────────────────────── настройки ───────────────────────────

$stateFile = Join-Path $here 'launcher-state.json'

$default = [ordered]@{
    root      = ''
    game      = ''
    profile   = 'Авто'
    dlssFg    = $true
    prewarm   = $true
    rayTracing = $false
    console   = 'series-s'
    updateRepo = 'segfaulrr/brokem1'
    runner    = ''
}

function Read-State {
    if (Test-Path -LiteralPath $script:stateFile) {
        try {
            $raw = Get-Content -LiteralPath $script:stateFile -Raw -Encoding UTF8
            $obj = $raw | ConvertFrom-Json
            $out = [ordered]@{}
            foreach ($k in $script:default.Keys) {
                $out[$k] = if ($null -ne $obj.$k) { $obj.$k } else { $script:default[$k] }
            }
            return $out
        } catch { }
    }
    $copy = [ordered]@{}
    foreach ($k in $script:default.Keys) { $copy[$k] = $script:default[$k] }
    return $copy
}

function Write-State($s) {
    try {
        ($s | ConvertTo-Json -Depth 4) | Set-Content -LiteralPath $script:stateFile -Encoding UTF8
    } catch { }
}

$state = Read-State
if ($Root) { $state.root = $Root }
if ($Game) { $state.game = $Game }

# Если папка слоя не задана — пробуем ту, что на уровень выше скрипта.
if (-not $state.root) {
    $guess = Split-Path -Parent $here
    if (Test-Path -LiteralPath (Join-Path $guess 'scripts\play-3070.ps1')) { $state.root = $guess }
}

# Путь к игре — вытащим из Play-GTA6.cmd, если он уже настроен.
if (-not $state.game -and $state.root) {
    $cmdFile = Join-Path $state.root 'Play-GTA6.cmd'
    if (Test-Path -LiteralPath $cmdFile) {
        $line = Get-Content -LiteralPath $cmdFile | Where-Object { $_ -match '^\s*set\s+"GAME=' } | Select-Object -First 1
        if ($line) { $state.game = (($line -split '=', 2)[1]).TrimEnd('"') }
    }
}

# ─────────────────────────── железо ───────────────────────────

function Get-Hardware {
    $gpuName = ''
    $vramGB  = 0
    try {
        $key = 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}'
        foreach ($k in (Get-ChildItem $key -ErrorAction SilentlyContinue)) {
            $p = Get-ItemProperty $k.PSPath -ErrorAction SilentlyContinue
            $q = $p.'HardwareInformation.qwMemorySize'
            if (($q -is [int64] -or $q -is [int] -or $q -is [uint64]) -and [uint64]$q -gt 0) {
                $gb = [math]::Round([uint64]$q / 1GB, 1)
                if ($gb -gt $vramGB) {
                    $vramGB = $gb
                    if ($p.DriverDesc) { $gpuName = [string]$p.DriverDesc }
                }
            }
        }
    } catch { }

    if (-not $gpuName) {
        try {
            $c = Get-CimInstance Win32_VideoController -ErrorAction SilentlyContinue |
                 Sort-Object -Property AdapterRAM -Descending | Select-Object -First 1
            if ($c) { $gpuName = [string]$c.Name }
        } catch { }
    }

    $ramGB = 0; $cpu = ''; $cores = 0
    try {
        $cs = Get-CimInstance Win32_ComputerSystem -ErrorAction SilentlyContinue
        if ($cs) { $ramGB = [math]::Round($cs.TotalPhysicalMemory / 1GB, 1) }
        $pr = Get-CimInstance Win32_Processor -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($pr) { $cpu = ([string]$pr.Name).Trim(); $cores = [int]$pr.NumberOfLogicalProcessors }
    } catch { }

    # Профиль по видеопамяти — те же пороги, что в наших скриптах.
    $buffers = 1024; $windows = 512; $mip = 1; $tier = '8 ГБ'
    if     ($vramGB -ge 23) { $buffers = 4096; $windows = 2048; $mip = 0; $tier = '24 ГБ' }
    elseif ($vramGB -ge 15) { $buffers = 2048; $windows = 1024; $mip = 0; $tier = '16 ГБ' }
    elseif ($vramGB -ge 11) { $buffers = 2048; $windows = 1024; $mip = 0; $tier = '12 ГБ' }
    elseif ($vramGB -ge 7.5){ $buffers = 1024; $windows = 512;  $mip = 0; $tier = '8 ГБ'  }
    elseif ($vramGB -ge 5.5){ $buffers = 1024; $windows = 512;  $mip = 1; $tier = '6 ГБ'  }
    else                    { $buffers = 512;  $windows = 256;  $mip = 2; $tier = '4 ГБ'  }
    if     ($ramGB -ge 24) { $windows = [Math]::Max($windows, 1024) }
    elseif ($ramGB -lt 14) { $windows = [Math]::Min($windows, 256) }

    $streamline = $false
    if ($script:state.root) {
        $streamline = Test-Path -LiteralPath (Join-Path $script:state.root 'streamline\sl.interposer.dll')
    }

    $exe = ''
    if ($script:state.root) {
        foreach ($d in @((Join-Path $script:state.root 'target\release'), $script:state.root)) {
            if (-not (Test-Path -LiteralPath $d)) { continue }
            $e = Get-ChildItem -LiteralPath $d -Filter 'victory*.exe' -File -ErrorAction SilentlyContinue |
                 Sort-Object Length -Descending | Select-Object -First 1
            if ($e) { $exe = $e.FullName; break }
        }
    }

    [ordered]@{
        gpu        = $gpuName
        vramGB     = $vramGB
        cpu        = $cpu
        cores      = $cores
        ramGB      = $ramGB
        tier       = $tier
        buffers    = $buffers
        windows    = $windows
        mipDrop    = $mip
        streamline = $streamline
        exe        = $exe
        runner     = $(if ($r = Find-Runner $script:state.root) { $r.name } else { '' })
        runners    = @(@(Find-Runners $script:state.root) | ForEach-Object { $_.name })
        root       = $script:state.root
        game       = $script:state.game
        gameOk     = [bool]($script:state.game -and (Test-Path -LiteralPath $script:state.game))
    }
}

# ─────────────────────── состояние игры ───────────────────────

function Get-GameStatus {
    $p = $null
    try {
        $p = Get-Process -ErrorAction SilentlyContinue |
             Where-Object { $_.ProcessName -like 'victory*' -and $_.MainWindowTitle } |
             Select-Object -First 1
    } catch { }
    if (-not $p) {
        $any = $null
        try {
            $any = Get-Process -ErrorAction SilentlyContinue |
                   Where-Object { $_.ProcessName -like 'victory*' } | Select-Object -First 1
        } catch { }
        return [ordered]@{ running = [bool]$any; fps = 0; ms = 0; draws = 0; title = '' }
    }
    $t = $p.MainWindowTitle
    $fps = 0; $ms = 0; $draws = 0
    if ($t -match '([\d.]+)\s*FPS\s*\|\s*([\d.]+)\s*ms\s*\|\s*(\d+)\s*draws') {
        $fps = [double]$matches[1]; $ms = [double]$matches[2]; $draws = [int]$matches[3]
    }
    [ordered]@{ running = $true; fps = $fps; ms = $ms; draws = $draws; title = $t }
}

# ─────────────────── чем запускать ───────────────────

# Паки собраны по-разному, и подстраиваться под каждый по имени бессмысленно.
# Поэтому находим все скрипты запуска, какие есть, а у PowerShell-скриптов
# ещё и читаем их блок param: какие доводы он принимает, те и передаём.
function Get-ScriptParams($path) {
    $head = ''
    try { $head = (Get-Content -LiteralPath $path -TotalCount 80 -ErrorAction SilentlyContinue) -join "`n" } catch { }
    $gameArg = ''
    if ($head -match '\$Game\b') { $gameArg = '-Game' }
    elseif ($head -match '\$Exe\b') { $gameArg = '-Exe' }
    [ordered]@{
        game    = $gameArg
        mip     = [bool]($head -match '\$MipDrop\b')
        buffers = [bool]($head -match '\$CardBuffersMB\b')
        windows = [bool]($head -match '\$CardWindowsMB\b')
        console = [bool]($head -match '\$Console\b')
        dlss    = [bool]($head -match '\$DlssFg\b')
        prewarm = [bool]($head -match '\$Prewarm\b')
        rt      = [bool]($head -match '\$RayTracing\b')
        build   = [bool]($head -match '\$Build\b')
    }
}

function Find-Runners($root) {
    $out = @()
    if (-not $root -or -not (Test-Path -LiteralPath $root)) { return $out }
    foreach ($dir in @((Join-Path $root 'scripts'), $root)) {
        if (-not (Test-Path -LiteralPath $dir)) { continue }
        $files = Get-ChildItem -LiteralPath $dir -File -ErrorAction SilentlyContinue |
                 Where-Object { $_.Name -match '^(?i)play.*\.(ps1|cmd|bat)$' } | Sort-Object Name
        foreach ($f in $files) {
            $kind = if ($f.Extension -ieq '.ps1') { 'ps1' } else { 'cmd' }
            $rel = $f.FullName.Substring($root.Length).TrimStart('\')
            $out += [ordered]@{ kind = $kind; path = $f.FullName; name = $rel }
        }
    }
    if (-not $out) {
        foreach ($d in @((Join-Path $root 'target\release'), $root)) {
            if (-not (Test-Path -LiteralPath $d)) { continue }
            $e = Get-ChildItem -LiteralPath $d -Filter 'victory*.exe' -File -ErrorAction SilentlyContinue |
                 Sort-Object Length -Descending | Select-Object -First 1
            if ($e) { $out += [ordered]@{ kind = 'exe'; path = $e.FullName; name = $e.Name }; break }
        }
    }
    $out
}

# Выбор по тому, как собран пак. У дерева исходников слой лежит в
# target\release или target\diag, и там правильный выбор — PowerShell-скрипт:
# он принимает профиль памяти и прочие доводы. У готового пака такой папки
# нет, слой лежит в корне под своим именем, и скрипт форка просто скажет
# «No ...\target\diag\victory.exe. Build it first» — там надо брать .cmd
# самого пака, у которого пути прошиты внутри.
function Test-TargetBuild($root) {
    foreach ($d in @('target\release', 'target\diag')) {
        $p = Join-Path $root $d
        if (Test-Path -LiteralPath $p) {
            if (Get-ChildItem -LiteralPath $p -Filter 'victory*.exe' -File -ErrorAction SilentlyContinue) { return $true }
        }
    }
    $false
}

function Find-Runner($root) {
    $all = @(Find-Runners $root)
    if (-not $all) { return $null }
    $want = $script:state.runner
    if ($want) {
        $hit = $all | Where-Object { $_.name -eq $want } | Select-Object -First 1
        if ($hit) { return $hit }
    }
    $fromSource = Test-TargetBuild $root
    $order = if ($fromSource) { @('ps1', 'cmd', 'exe') } else { @('cmd', 'ps1', 'exe') }
    foreach ($k in $order) {
        $hit = $all | Where-Object { $_.kind -eq $k } | Select-Object -First 1
        if ($hit) { return $hit }
    }
    $all[0]
}

# ─────────────────────────── запуск ───────────────────────────

$script:lastLaunch = ''

function Start-Game($s) {
    if (-not $s.root)  { return @{ ok = $false; message = 'Не задана папка слоя. Нажмите «Выбрать папку…».' } }
    if (-not $s.game -or -not (Test-Path -LiteralPath $s.game)) {
        return @{ ok = $false; message = 'Не найден исполняемый файл игры. Нажмите «Выбрать папку…».' }
    }
    $run = Find-Runner $s.root
    if (-not $run) {
        return @{ ok = $false; message = "В папке $($s.root) нет ни скрипта запуска, ни victory.exe. Похоже, указана не та папка." }
    }
    try {
        $live = Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -like 'victory*' }
        if ($live) { return @{ ok = $false; message = "Слой уже запущен ($($live[0].ProcessName))." } }
    } catch { }

    $hw = Get-Hardware
    $tier = if ($s.profile -eq 'Авто') { $hw.tier } else { $s.profile }
    $buffers = $hw.buffers; $windows = $hw.windows; $mip = $hw.mipDrop
    switch ($tier) {
        '8 ГБ'  { $buffers = 1024; $windows = 512;  $mip = 0 }
        '12 ГБ' { $buffers = 2048; $windows = 1024; $mip = 0 }
        '16 ГБ' { $buffers = 2048; $windows = 1024; $mip = 0 }
    }
    $fg = ($s.dlssFg -and $hw.streamline)

    switch ($run.kind) {
        'ps1' {
            $pr = Get-ScriptParams $run.path
            if (-not $pr.game) {
                return @{ ok = $false; message = "Скрипт $($run.name) не принимает путь к игре. Выберите другой в списке." }
            }
            $argLine = '-NoProfile -ExecutionPolicy Bypass -NoExit -File "{0}" {1} "{2}"' -f $run.path, $pr.game, $s.game
            if ($pr.mip)     { $argLine += " -MipDrop $mip" }
            if ($pr.buffers) { $argLine += " -CardBuffersMB $buffers" }
            if ($pr.windows) { $argLine += " -CardWindowsMB $windows" }
            if ($pr.console) { $argLine += " -Console $($s.console)" }
            if ($pr.build -and (Test-Path -LiteralPath (Join-Path $s.root 'target\release'))) { $argLine += ' -Build release' }
            if ($pr.dlss -and $fg)            { $argLine += ' -DlssFg' }
            if ($pr.prewarm -and $s.prewarm)  { $argLine += ' -Prewarm' }
            if ($pr.rt -and $s.rayTracing)    { $argLine += ' -RayTracing' }
            $file = 'powershell.exe'
        }
        'cmd' {
            $argLine = '"{0}"' -f $s.game
            $file = $run.path
        }
        default {
            return @{ ok = $false; message = "Нашёлся только $($run.name) без скрипта запуска. Положите рядом скрипт пака или выберите другую папку." }
        }
    }

    $script:lastLaunch = "$file $argLine"
    try {
        Start-Process -FilePath $file -ArgumentList $argLine -WorkingDirectory $s.root | Out-Null
        return @{ ok = $true; message = "Запуск через $($run.name)."; command = $script:lastLaunch }
    } catch {
        return @{ ok = $false; message = "Не удалось запустить: $($_.Exception.Message)" }
    }
}

# ─────────────────── Streamline по запросу ───────────────────

function Get-Streamline {
    $root = $script:state.root
    if (-not $root) { return @{ ok = $false; message = 'Сначала укажите папку слоя.' } }
    $sc = Join-Path $root 'scripts\get-streamline.ps1'
    if (-not (Test-Path -LiteralPath $sc)) {
        return @{ ok = $false; message = 'В паке нет scripts\get-streamline.ps1 — библиотеки придётся положить вручную в папку streamline.' }
    }
    try {
        $o = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $sc 2>&1 | Select-Object -Last 6
        $ok = Test-Path -LiteralPath (Join-Path $root 'streamline\sl.interposer.dll')
        $msg = 'Скрипт отработал, но sl.interposer.dll не появился.'
        if ($ok) { $msg = 'Streamline на месте.' }
        return @{ ok = $ok; message = $msg; log = @($o | ForEach-Object { [string]$_ }) }
    } catch {
        return @{ ok = $false; message = "Не вышло: $($_.Exception.Message)" }
    }
}

# ─────────────────────── журнал последнего запуска ───────────────────────

function Get-LastLog($take = 60) {
    if (-not $state.root) { return @() }
    $dir = Join-Path $state.root 'runs'
    if (-not (Test-Path -LiteralPath $dir)) { return @() }
    $f = Get-ChildItem -LiteralPath $dir -Filter '*.log' -ErrorAction SilentlyContinue |
         Sort-Object LastWriteTime | Select-Object -Last 1
    if (-not $f) { return @() }
    try {
        return @(Get-Content -LiteralPath $f.FullName -Tail $take -ErrorAction SilentlyContinue)
    } catch { return @() }
}

# ─────────────────── выбор папки и автопоиск ───────────────────

# Диалог выбора папки через оболочку Windows: не требует ни WinForms, ни
# однопоточного режима, которого у сервера нет.
function Select-Folder($title) {
    try {
        $sh = New-Object -ComObject Shell.Application
        $f = $sh.BrowseForFolder(0, $title, 0)
        if ($f) { return [string]$f.Self.Path }
    } catch { }
    ''
}

# Папку игры узнаём по shaders.rpf: имя исполняемого файла у сборок разное,
# а этот архив лежит в ней всегда. Папку слоя — по scripts\play-3070.ps1.
function Find-Install($start) {
    $res = [ordered]@{ ok = $false; root = ''; game = ''; notes = @() }
    if (-not $start -or -not (Test-Path -LiteralPath $start)) {
        $res.notes += 'папка не найдена'
        return $res
    }
    $rpf = Get-ChildItem -LiteralPath $start -Filter 'shaders.rpf' -Recurse -Depth 4 -File -ErrorAction SilentlyContinue |
           Select-Object -First 1
    if ($rpf) {
        $dir = $rpf.Directory.FullName
        $exe = Get-ChildItem -LiteralPath $dir -Filter '*.exe' -File -ErrorAction SilentlyContinue |
               Sort-Object Length -Descending | Select-Object -First 1
        if ($exe) { $res.game = $exe.FullName; $res.notes += "игра: $($exe.Name)" }
        else { $res.notes += 'рядом с shaders.rpf нет исполняемого файла' }
    } else {
        $res.notes += 'shaders.rpf не найден — это не папка игры'
    }
    $play = Get-ChildItem -LiteralPath $start -Filter 'play-3070.ps1' -Recurse -Depth 4 -File -ErrorAction SilentlyContinue |
            Select-Object -First 1
    if ($play) {
        $res.root = Split-Path -Parent (Split-Path -Parent $play.FullName)
        $res.notes += 'слой VIctory найден'
    } else {
        $vic = Get-ChildItem -LiteralPath $start -Filter 'victory.exe' -Recurse -Depth 4 -File -ErrorAction SilentlyContinue |
               Select-Object -First 1
        if ($vic) {
            $d = $vic.Directory.FullName
            if ((Split-Path -Leaf $d) -eq 'release') { $d = Split-Path -Parent (Split-Path -Parent $d) }
            $res.root = $d
            $res.notes += 'victory.exe найден, но без scripts\play-3070.ps1'
        } else {
            $res.notes += 'слой не найден'
        }
    }
    $res.ok = [bool]($res.root -or $res.game)
    $res
}

# ─────────────────────────── обновления ───────────────────────────

# Запрос к GitHub идёт без единого слова о пользователе: заголовок с именем
# программы нужен самому GitHub, он отклоняет запросы без него.
$script:ua = "victory-launcher/$LauncherVersion"

function Get-UpdateInfo {
    $repo = $script:state.updateRepo
    if (-not $repo) { return [ordered]@{ ok = $false; message = 'Репозиторий обновлений не задан.' } }
    try {
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        $r = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases/latest" `
             -Headers @{ 'User-Agent' = $script:ua; 'Accept' = 'application/vnd.github+json' } `
             -TimeoutSec 20
    } catch {
        return [ordered]@{ ok = $false; message = "GitHub не ответил: $($_.Exception.Message)" }
    }
    $tag = ([string]$r.tag_name).TrimStart('v')
    $asset = $r.assets | Where-Object { $_.name -like '*.zip' } | Select-Object -First 1
    $newer = $false
    try {
        $a = [version]($tag -replace '[^0-9.]', '')
        $b = [version]$LauncherVersion
        $newer = $a -gt $b
    } catch { $newer = ($tag -and $tag -ne $LauncherVersion) }
    [ordered]@{
        ok        = $true
        current   = $LauncherVersion
        latest    = $tag
        newer     = $newer
        notes     = [string]$r.body
        published = [string]$r.published_at
        asset     = if ($asset) { [string]$asset.browser_download_url } else { '' }
        assetName = if ($asset) { [string]$asset.name } else { '' }
    }
}

# Скачивает архив, раскладывает во временную папку и оставляет .cmd, который
# подменит файлы после выхода лаунчера: заменить их на ходу нельзя, они заняты.
function Start-UpdateApply {
    $info = Get-UpdateInfo
    if (-not $info.ok) { return $info }
    if (-not $info.newer) { return [ordered]@{ ok = $false; message = 'Установлена последняя версия.' } }
    if (-not $info.asset) { return [ordered]@{ ok = $false; message = 'В выпуске нет архива .zip.' } }

    $tmp = Join-Path $env:TEMP ('victory-launcher-update-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Path $tmp -Force | Out-Null
    $zip = Join-Path $tmp $info.assetName
    try {
        Invoke-WebRequest -Uri $info.asset -OutFile $zip -UseBasicParsing `
            -Headers @{ 'User-Agent' = $script:ua } -TimeoutSec 180
        Expand-Archive -LiteralPath $zip -DestinationPath (Join-Path $tmp 'files') -Force
    } catch {
        return [ordered]@{ ok = $false; message = "Не удалось скачать выпуск: $($_.Exception.Message)" }
    }

    # Архив может быть с одной папкой внутри — находим, где лежит index.html.
    $root = Join-Path $tmp 'files'
    $found = Get-ChildItem -LiteralPath $root -Recurse -Filter 'index.html' -ErrorAction SilentlyContinue |
             Select-Object -First 1
    if (-not $found) { return [ordered]@{ ok = $false; message = 'В архиве нет index.html — не похоже на лаунчер.' } }
    $from = Split-Path -Parent $found.FullName

    $swap = Join-Path $tmp 'apply-update.cmd'
    $body = @"
@echo off
rem Ждём, пока лаунчер закроется и отпустит свои файлы.
timeout /t 3 /nobreak >nul
xcopy /E /Y /I "$from\*" "$here" >nul
start "" "$here\Start-Launcher.cmd"
exit
"@
    Set-Content -LiteralPath $swap -Value $body -Encoding oem
    Start-Process -FilePath $swap -WindowStyle Hidden | Out-Null
    [ordered]@{ ok = $true; message = "Выпуск $($info.latest) скачан. Лаунчер закроется и откроется заново." }
}

# ─────────────────────────── HTTP ───────────────────────────

$mime = @{
    '.html' = 'text/html; charset=utf-8'
    '.css'  = 'text/css; charset=utf-8'
    '.js'   = 'application/javascript; charset=utf-8'
    '.json' = 'application/json; charset=utf-8'
    '.svg'  = 'image/svg+xml'
    '.png'  = 'image/png'
    '.webp' = 'image/webp'
    '.ico'  = 'image/x-icon'
}

function Send-Response($stream, [int]$code, [string]$type, [byte[]]$body, [switch]$NoCache) {
    $status = switch ($code) { 200 { 'OK' } 404 { 'Not Found' } 405 { 'Method Not Allowed' } default { 'OK' } }
    $head = "HTTP/1.1 $code $status`r`n"
    $head += "Content-Type: $type`r`n"
    $head += "Content-Length: $($body.Length)`r`n"
    $head += "Cache-Control: no-store`r`n"
    $head += "Connection: close`r`n`r`n"
    $hb = [Text.Encoding]::ASCII.GetBytes($head)
    $stream.Write($hb, 0, $hb.Length)
    if ($body.Length) { $stream.Write($body, 0, $body.Length) }
    $stream.Flush()
}

function Send-Json($stream, $obj) {
    $json = $obj | ConvertTo-Json -Depth 6 -Compress
    Send-Response $stream 200 'application/json; charset=utf-8' ([Text.Encoding]::UTF8.GetBytes($json))
}

$listener = New-Object System.Net.Sockets.TcpListener -ArgumentList @([System.Net.IPAddress]::Loopback, 0)
$listener.Start()
$port = ([System.Net.IPEndPoint]$listener.Server.LocalEndPoint).Port
$url = "http://127.0.0.1:$port/"

Write-Host ''
Write-Host '  Victory Launcher' -ForegroundColor Magenta
Write-Host "  интерфейс: $url" -ForegroundColor DarkGray
Write-Host '  окно лаунчера закроется вместе с этим окном' -ForegroundColor DarkGray
Write-Host ''

# ─────────────────────── открыть браузер ───────────────────────

function Open-AppWindow($address) {
    # ${env:ProgramFiles(x86)} в фигурных скобках: без них имя переменной
    # обрывается на открывающей скобке.
    $pf86 = ${env:ProgramFiles(x86)}
    $candidates = @(
        (Join-Path $pf86 'Microsoft\Edge\Application\msedge.exe'),
        (Join-Path $env:ProgramFiles 'Microsoft\Edge\Application\msedge.exe'),
        (Join-Path $env:ProgramFiles 'Google\Chrome\Application\chrome.exe'),
        (Join-Path $pf86 'Google\Chrome\Application\chrome.exe'),
        (Join-Path $env:LOCALAPPDATA 'Google\Chrome\Application\chrome.exe')
    )
    foreach ($c in $candidates) {
        if ($c -and (Test-Path -LiteralPath $c)) {
            $profileDir = Join-Path $env:TEMP 'victory-launcher-profile'
            Start-Process -FilePath $c -ArgumentList @(
                "--app=$address",
                "--user-data-dir=$profileDir",
                '--window-size=1240,900',
                '--no-first-run',
                '--disable-features=Translate,PrivacySandboxSettings4'
            ) | Out-Null
            return $true
        }
    }
    try { Start-Process $address | Out-Null; return $true } catch { return $false }
}

if (-not $NoOpen) {
    if (-not (Open-AppWindow $url)) {
        Write-Host "  не нашёл браузер — откройте вручную: $url" -ForegroundColor Yellow
    }
}

# ─────────────────────────── цикл ───────────────────────────

$running = $true
try {
    while ($running) {
        $client = $listener.AcceptTcpClient()
        $client.ReceiveTimeout = 5000
        $client.SendTimeout = 15000
        $stream = $client.GetStream()
        try {
            # Заголовки читаем побайтно до пустой строки: тело может быть любым.
            $buf = New-Object System.Collections.Generic.List[byte]
            $one = New-Object byte[] 1
            $headerEnd = $false
            while (-not $headerEnd) {
                $n = $stream.Read($one, 0, 1)
                if ($n -le 0) { break }
                $buf.Add($one[0])
                if ($buf.Count -ge 4) {
                    $c = $buf.Count
                    if ($buf[$c-4] -eq 13 -and $buf[$c-3] -eq 10 -and $buf[$c-2] -eq 13 -and $buf[$c-1] -eq 10) {
                        $headerEnd = $true
                    }
                }
            }
            if (-not $headerEnd) { continue }

            $headText = [Text.Encoding]::ASCII.GetString($buf.ToArray())
            $lines = $headText -split "`r`n"
            $parts = $lines[0] -split ' '
            $method = $parts[0]
            $path = if ($parts.Count -gt 1) { $parts[1] } else { '/' }
            $path = ($path -split '\?')[0]

            $len = 0
            foreach ($l in $lines) {
                if ($l -match '^(?i)content-length:\s*(\d+)') { $len = [int]$matches[1] }
            }
            $bodyText = ''
            if ($len -gt 0) {
                $bb = New-Object byte[] $len
                $got = 0
                while ($got -lt $len) {
                    $r = $stream.Read($bb, $got, $len - $got)
                    if ($r -le 0) { break }
                    $got += $r
                }
                $bodyText = [Text.Encoding]::UTF8.GetString($bb, 0, $got)
            }

            switch -Regex ($path) {

                '^/api/hw$' {
                    Send-Json $stream (Get-Hardware)
                    break
                }

                '^/api/status$' {
                    $st = Get-GameStatus
                    $st['lastLaunch'] = $script:lastLaunch
                    Send-Json $stream $st
                    break
                }

                '^/api/settings$' {
                    if ($method -eq 'POST' -and $bodyText) {
                        try {
                            $in = $bodyText | ConvertFrom-Json
                            foreach ($k in @($script:default.Keys)) {
                                if ($null -ne $in.$k) { $script:state[$k] = $in.$k }
                            }
                            Write-State $script:state
                        } catch { }
                    }
                    Send-Json $stream $script:state
                    break
                }

                '^/api/launch$' {
                    $res = Start-Game $script:state
                    Send-Json $stream $res
                    break
                }

                '^/api/log$' {
                    Send-Json $stream @{ lines = @(Get-LastLog 80) }
                    break
                }

                '^/api/streamline$' {
                    Send-Json $stream (Get-Streamline)
                    break
                }

                '^/api/browse$' {
                    $picked = Select-Folder 'Папка с игрой или со слоем VIctory'
                    if ($picked) {
                        $found = Find-Install $picked
                        if ($found.root) { $script:state.root = $found.root }
                        if ($found.game) { $script:state.game = $found.game }
                        Write-State $script:state
                        $found['picked'] = $picked
                        Send-Json $stream $found
                    } else {
                        Send-Json $stream @{ ok = $false; notes = @('выбор отменён'); picked = '' }
                    }
                    break
                }

                '^/api/detect$' {
                    $start = ''
                    if ($bodyText) { try { $start = ($bodyText | ConvertFrom-Json).path } catch { } }
                    if (-not $start) { $start = $script:state.root }
                    $found = Find-Install $start
                    if ($found.root) { $script:state.root = $found.root }
                    if ($found.game) { $script:state.game = $found.game }
                    Write-State $script:state
                    Send-Json $stream $found
                    break
                }

                '^/api/update$' {
                    Send-Json $stream (Get-UpdateInfo)
                    break
                }

                '^/api/update/apply$' {
                    $res = Start-UpdateApply
                    Send-Json $stream $res
                    if ($res.ok) { $running = $false }
                    break
                }

                '^/api/quit$' {
                    Send-Json $stream @{ ok = $true }
                    $running = $false
                    break
                }

                default {
                    $rel = $path.TrimStart('/')
                    if (-not $rel) { $rel = 'index.html' }
                    $rel = $rel -replace '\.\.', ''
                    $file = Join-Path $here $rel
                    if (Test-Path -LiteralPath $file -PathType Leaf) {
                        $ext = [IO.Path]::GetExtension($file).ToLower()
                        $type = if ($mime.ContainsKey($ext)) { $mime[$ext] } else { 'application/octet-stream' }
                        Send-Response $stream 200 $type ([IO.File]::ReadAllBytes($file))
                    } else {
                        Send-Response $stream 404 'text/plain; charset=utf-8' ([Text.Encoding]::UTF8.GetBytes('нет такого файла'))
                    }
                }
            }
        } catch {
            Write-Host "  ошибка запроса: $($_.Exception.Message)" -ForegroundColor DarkYellow
        } finally {
            try { $stream.Close() } catch { }
            try { $client.Close() } catch { }
        }
    }
} finally {
    $listener.Stop()
    Write-Host '  лаунчер остановлен' -ForegroundColor DarkGray
    try { Stop-Transcript | Out-Null } catch { }
}
