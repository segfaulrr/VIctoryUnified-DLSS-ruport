# The rank is a direct gameplay wait or the time a usable deferred pipeline was missing.
function Save-VictoryDriveWaits([string]$Log) {
    $output = [IO.Path]::ChangeExtension($Log, 'series-s-waits.txt')
    if ([IO.File]::Exists($output)) { return }
    $ansi = [regex]'\x1b\[[0-9;]*m'
    $event = [regex]'\bvictory_gpu::pipeline::make:\s+frame waited on a host pipeline\b.*?\bkey="?([0-9a-f]{32})"?(?=\s).*?\belapsed_us=(\d{1,12})(?=\s|$)'
    $deferred = [regex]'\bvictory_gpu::pipeline::make:\s+cold gameplay pipeline finished after a deferred draw\b.*?\bkey="?([0-9a-f]{32})"?(?=\s).*?\bunavailable_us=(\d{1,12})(?=\s).*?\bready=true\b'
    $seriesS = $false
    $inWorld = $false
    $worst = @{}
    $reader = [IO.File]::OpenText($Log)
    try {
        while ($null -ne ($line = $reader.ReadLine())) {
            if ($line.StartsWith('console') -and $line -cmatch '^console\s+Xbox Series ([SX])\s*$') {
                if ($Matches[1] -eq 'X') { return }
                $seriesS = $true
                $inWorld = $false
                continue
            }
            if (!$seriesS) { continue }
            if ($line.Contains('draws/frame') -and $line.Contains('victory_gpu::host')) {
                if ($ansi.Replace($line, '') -cmatch '\bvictory_gpu::host:\s+[0-9.]+ fps,.*?\b(\d+) draws/frame') {
                    $inWorld = [long]$Matches[1] -gt 300
                }
                continue
            }
            if ($line.Contains('cold gameplay pipeline finished after a deferred draw')) {
                # The first miss was in gameplay even if the worker finished in a loading screen.
                $hit = $deferred.Match($ansi.Replace($line, ''))
            } elseif ($inWorld -and $line.Contains('frame waited on a host pipeline')) {
                $hit = $event.Match($ansi.Replace($line, ''))
            } else { continue }
            if (!$hit.Success) { continue }
            $key = $hit.Groups[1].Value
            $micros = [long]$hit.Groups[2].Value
            if ($micros -ge 100000 -and $micros -gt [long]$worst[$key]) { $worst[$key] = $micros }
        }
    } finally { $reader.Dispose() }
    if (!$worst.Count) { return }
    $ranked = $worst.GetEnumerator() | Sort-Object @{Expression='Value';Descending=$true},Key | Select-Object -First 32
    $rows = @($ranked | ForEach-Object { '{0} {1}' -f $_.Key,$_.Value })
    $tmp = $output + '.' + [guid]::NewGuid().ToString('N') + '.tmp'
    try {
        [IO.File]::WriteAllLines($tmp, [string[]]$rows, [Text.UTF8Encoding]::new($false))
        [IO.File]::SetLastWriteTimeUtc($tmp, [IO.File]::GetLastWriteTimeUtc($Log))
        try { [IO.File]::Move($tmp, $output) }
        catch [IO.IOException] { if (![IO.File]::Exists($output)) { throw } }
    } finally {
        if ([IO.File]::Exists($tmp)) { [IO.File]::Delete($tmp) }
    }
}

function Get-VictoryDriveWaitKeys([string]$Directory, [string[]]$Pinned, [int]$Capacity = 32) {
    $slots = $Capacity - $Pinned.Count
    if ($slots -le 0 -or ![IO.Directory]::Exists($Directory)) { return }
    $records = @{}
    $latest = @{}
    # Reports are written once after a Series S session finishes. Read bounded summaries at launch.
    $reports = Get-ChildItem -LiteralPath $Directory -File -Filter '*.series-s-waits.txt' |
        Sort-Object LastWriteTimeUtc,Name -Descending | Select-Object -First 8
    foreach ($report in $reports) {
        if ($report.Length -gt 2048) { continue }
        $seen = @{}
        foreach ($row in [IO.File]::ReadAllLines($report.FullName)) {
            if ($row -cnotmatch '^([0-9a-f]{32}) (\d{1,12})$') { continue }
            $key = $Matches[1]
            $micros = [long]$Matches[2]
            if ($micros -lt 100000 -or $key -in $Pinned) { continue }
            if (!$records.ContainsKey($key)) {
                $records[$key] = [pscustomobject]@{ Key=$key; Runs=0; WorstUs=[long]0 }
            }
            $record = $records[$key]
            if (!$seen.ContainsKey($key)) { $record.Runs++ }
            $seen[$key] = [Math]::Max([long]$seen[$key], $micros)
            $record.WorstUs = [Math]::Max($record.WorstUs, $micros)
        }
        if (!$latest.Count -and $seen.Count) { $latest = $seen }
    }
    # Reserve half the adaptive slots for the last route. Older half-second stalls
    # otherwise displace fresh stalls even when they stopped the same draw repeatedly.
    $recent = @($latest.GetEnumerator() | Sort-Object @{Expression='Value';Descending=$true},Key |
        Select-Object -First ([int][Math]::Ceiling($slots / 2.0)) -ExpandProperty Key)
    $recent
    $records.Values | Where-Object { $_.Key -notin $recent } |
        Sort-Object @{Expression='Runs';Descending=$true},@{Expression='WorstUs';Descending=$true},Key |
        Select-Object -First ($slots - $recent.Count) -ExpandProperty Key
}
