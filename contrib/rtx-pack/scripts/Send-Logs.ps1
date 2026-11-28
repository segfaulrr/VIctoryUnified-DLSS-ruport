# Send-Logs.ps1 - packs the last run's logs and a short summary of this PC into a zip on the Desktop,
# for sending to whoever asked for them. Nothing is sent anywhere by this script.
# User folders (C:\Users\name) and the computer name are replaced by <user> and <pc> in the copies.
#   Send-Logs.cmd            the newest run
#   Send-Logs.cmd -Runs 3    the three newest runs
param([int]$Runs = 1, [string]$To = '')
$ErrorActionPreference = 'Stop'
$home_ = Join-Path $env:LOCALAPPDATA 'VIctory-RTX-Pack'
$logs = Join-Path $home_ 'logs'
$picked = @(Get-ChildItem (Join-Path $logs 'play-*.log') -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First $Runs)
$prepare = Get-ChildItem -LiteralPath $logs -Filter 'prepare-*.log' -File -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
$badFiles = @(foreach ($cache in @('cache','cache-memory-stack')) {
    $file = Join-Path $home_ "$cache\pipelines\warm-bad.txt"
    if ([IO.File]::Exists($file) -and ([IO.FileInfo]$file).Length) { Get-Item -LiteralPath $file }
})
if (!$picked -and !$prepare -and !$badFiles) { Write-Host "No play or preload logs in $home_ yet."; exit 1 }

$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$work = Join-Path ([IO.Path]::GetTempPath()) ('victory-logs-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null

function Hide-Names([string]$text) {
    # Any user folder (C:\Users\name\...), then the computer's name as a word of its own.
    $text = $text -replace '(?i)([A-Za-z]:\\Users\\)[^\\/"\r\n]+', '$1<user>'
    if ($env:COMPUTERNAME) {
        $text = $text -replace ('(?i)(?<![A-Za-z0-9])' + [regex]::Escape($env:COMPUTERNAME) + '(?![A-Za-z0-9])'), '<pc>'
    }
    $text
}

function Copy-Hidden([string]$from, [string]$to) {
    $stream = [IO.File]::Open($from, 'Open', 'Read', [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete)
    try {
        $reader = [IO.StreamReader]::new($stream, [Text.Encoding]::UTF8, $true)
        try { $text = $reader.ReadToEnd() } finally { $reader.Dispose() }
    } finally { $stream.Dispose() }
    $text = $text -replace '\x1b\[[0-9;]*m', ''
    [IO.File]::WriteAllText($to, (Hide-Names $text), [Text.UTF8Encoding]::new($false))
}

foreach ($log in $picked) {
    Copy-Hidden $log.FullName (Join-Path $work $log.Name)
    foreach ($suffix in @('.memory.csv', '.minute.csv')) {
        $csv = [IO.Path]::ChangeExtension($log.FullName, $suffix)
        if (Test-Path $csv) { Copy-Hidden $csv (Join-Path $work (Split-Path $csv -Leaf)) }
    }
}
if ($prepare) { Copy-Hidden $prepare.FullName (Join-Path $work $prepare.Name) }
foreach ($file in $badFiles) {
    Copy-Hidden $file.FullName (Join-Path $work ($file.Directory.Parent.Name + '-warm-bad.txt'))
}
$data = Join-Path $home_ 'data\7952987A'
$crashes = Join-Path $data 'crashes.log'
if (Test-Path $crashes) { Copy-Hidden $crashes (Join-Path $work 'crashes.log') }
Get-ChildItem (Join-Path $data 'temp\*.crash.log') -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending |
    Select-Object -First 2 | ForEach-Object { Copy-Hidden $_.FullName (Join-Path $work $_.Name) }

# The PC: what decides where memory should live.
$pc = New-Object System.Collections.Generic.List[string]
try {
    $os = Get-CimInstance Win32_OperatingSystem
    $pc.Add("Windows: $($os.Caption) $($os.Version) build $($os.BuildNumber)")
    $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
    $pc.Add("CPU: $($cpu.Name.Trim()), $($cpu.NumberOfCores) cores / $($cpu.NumberOfLogicalProcessors) threads, $($cpu.Description)")
    $ram = Get-CimInstance Win32_PhysicalMemory
    $pc.Add("RAM: $([math]::Round(($ram | Measure-Object Capacity -Sum).Sum / 1GB)) GB, $($ram.Count) sticks at $(($ram | Select-Object -First 1).ConfiguredClockSpeed) MT/s")
    $pc.Add("Page file: $((Get-CimInstance Win32_PageFileUsage | ForEach-Object { "$($_.Name -replace '^.:\\','?:\') $($_.AllocatedBaseSize) MB" }) -join ', ')")
    foreach ($v in Get-CimInstance Win32_VideoController) { $pc.Add("Video: $($v.Name), driver $($v.DriverVersion)") }
} catch { $pc.Add("PC summary failed: $_") }
$smi = Get-Command nvidia-smi -ErrorAction SilentlyContinue
if ($smi) {
    try {
        $pc.Add('nvidia-smi: ' + (& $smi.Source --query-gpu=name,memory.total,driver_version,pcie.link.gen.max,pcie.link.gen.current,pcie.link.width.current --format=csv,noheader 2>$null))
        $bar = & $smi.Source -q 2>$null | Select-String -Pattern 'BAR1 Memory Usage' -Context 0, 3
        if ($bar) { $pc.Add('BAR1 (Resizable BAR: Total = card memory means on, 256 MiB means off):'); $bar.Context.PostContext | ForEach-Object { $pc.Add("  $($_.Trim())") } }
    } catch {}
}
try {
    $hags = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\GraphicsDrivers' -Name HwSchMode -ErrorAction Stop).HwSchMode
    $pc.Add("Hardware-accelerated GPU scheduling: $(if ($hags -eq 2) { 'on' } else { 'off' })")
} catch {}
$pc.Add("Pack exe: $((Get-ChildItem (Join-Path (Split-Path $PSScriptRoot -Parent) 'victory*.exe') | ForEach-Object { "$($_.Name) $($_.Length) bytes $($_.LastWriteTime.ToString('yyyy-MM-dd HH:mm'))" }) -join '; ')")
[IO.File]::WriteAllText((Join-Path $work 'pc.txt'), (Hide-Names ($pc -join "`r`n")), [Text.UTF8Encoding]::new($false))

$desktop = if ($To) { $To } else { [Environment]::GetFolderPath('Desktop') }
$zip = Join-Path $desktop "VIctory-logs-$stamp.zip"
Compress-Archive -Path (Join-Path $work '*') -DestinationPath $zip -CompressionLevel Optimal
Get-ChildItem -LiteralPath $work -File | ForEach-Object { [IO.File]::Delete($_.FullName) }
[IO.Directory]::Delete($work)
Write-Host ''
Write-Host "Ready: $zip ($([math]::Round((Get-Item $zip).Length / 1MB, 1)) MB)"
Write-Host 'Inside: available play, memory, crash and preload logs, skipped pipeline reasons if recorded, and pc.txt.'
Write-Host 'Your Windows user name and computer name are replaced by <user> and <pc>. Send this file to whoever asked for it.'
