# Read only new complete ASCII records written by this driver and executable.
function Update-VictoryWarmCount($State, [string]$Path) {
    if (![IO.File]::Exists($Path)) { return }
    $file = [IO.File]::Open($Path, 'Open', 'Read', [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete)
    try {
        if ($file.Length -lt $State.Offset) { $State.Offset = 0; $State.Saved = 0 }
        $file.Position = $State.Offset
        $reader = [IO.StreamReader]::new($file, [Text.Encoding]::ASCII)
        try { $text = $reader.ReadToEnd() } finally { $reader.Dispose() }
        $end = $text.LastIndexOf([char]10) + 1
        if ($end) {
            $State.Saved += [regex]::Matches($text.Substring(0, $end), $State.Pattern).Count
            $State.Offset += $end
        }
    } finally { $file.Dispose() }
}

# Run the executable at its normal path so its existing driver cache applies.
function Invoke-VictoryPrepare([string]$Exe, [ValidateSet('shaders','preload')][string]$Mode,
    [string]$GameDir, [string]$Log, [ValidateRange(1,3600)][int]$HeartbeatSeconds = 10) {
    $info = New-Object Diagnostics.ProcessStartInfo
    $info.FileName = $Exe
    $info.WorkingDirectory = Split-Path -LiteralPath $Exe
    # The validated directory may contain spaces or end in a backslash (a drive root).
    $info.Arguments = $Mode + ' "' + [regex]::Replace($GameDir, '(\\+)$', '$1$1') + '"'
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $writer = [IO.StreamWriter]::new($Log, $false, [Text.UTF8Encoding]::new($false))
    $writer.AutoFlush = $true
    $process = $null
    try {
        $doneFile = Join-Path $env:VICTORY_CACHE_DIR 'pipelines\warm-done.txt'
        $baseline = if ([IO.File]::Exists($doneFile)) { ([IO.FileInfo]$doneFile).Length } else { 0 }
        $progress = @{Offset = [long]$baseline; Saved = 0; Pattern = ''}
        $process = [Diagnostics.Process]::Start($info)
        $reads = [Collections.ArrayList]::new()
        foreach ($reader in @($process.StandardOutput, $process.StandardError)) {
            [void]$reads.Add([pscustomobject]@{ Reader=$reader; Pending=$reader.ReadLineAsync() })
        }
        $stage = 'перевод шейдеров'
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $lastMessage = 0
        $next = $HeartbeatSeconds * 1000
        while ($reads.Count) {
            $remaining = [int][Math]::Max([long]0, $next - $clock.ElapsedMilliseconds)
            $tasks = [Threading.Tasks.Task[]]@($reads | ForEach-Object { $_.Pending })
            $which = [Threading.Tasks.Task]::WaitAny($tasks, $remaining)
            if ($which -ge 0) {
                $stream = $reads[$which]
                $line = $stream.Pending.GetAwaiter().GetResult()
                if ($null -eq $line) {
                    $reads.RemoveAt($which)
                } else {
                    Write-Host $line
                    $writer.WriteLine($line)
                    $lastMessage = $clock.ElapsedMilliseconds
                    if ($line -match '^\d+ pipelines known, \d+ made before \(([a-f0-9]+),.*; (\d+) to make,') {
                        $stage = "конвейеры драйвера (в очереди при старте $($Matches[2]))"
                        $progress.Pattern = '(?m)^' + $Matches[1] + ' [a-f0-9]{32}\r?$'
                    } elseif ($line -match '^into the pipeline library: (\d+)') {
                        $stage = "библиотека DX12 ($($Matches[1]) конвейеров)"
                        $progress.Pattern = ''
                    }
                    $stream.Pending = $stream.Reader.ReadLineAsync()
                }
            }
            if ($reads.Count -and $clock.ElapsedMilliseconds -ge $next) {
                $extra = ''
                if ($progress.Pattern) {
                    try {
                        Update-VictoryWarmCount $progress $doneFile
                        $extra = ", новых записей в кэше $($progress.Saved)"
                    } catch [IO.IOException] { $extra = ', файл кэша занят' }
                }
                $status = '[preload] {0} | прошло {1} с, последнее сообщение программы {2} с назад{3}' -f $stage,
                    [int]$clock.Elapsed.TotalSeconds, [int](($clock.ElapsedMilliseconds - $lastMessage) / 1000), $extra
                Write-Host $status
                $writer.WriteLine($status)
                $next = $clock.ElapsedMilliseconds + $HeartbeatSeconds * 1000
            }
        }
        $process.WaitForExit()
        $writer.WriteLine('Exit code: ' + $process.ExitCode)
        return $process.ExitCode
    } finally {
        if ($process) {
            try { if (!$process.HasExited) { $process.Kill() } }
            catch [InvalidOperationException] { }
            finally { $process.Dispose() }
        }
        $writer.Dispose()
    }
}
