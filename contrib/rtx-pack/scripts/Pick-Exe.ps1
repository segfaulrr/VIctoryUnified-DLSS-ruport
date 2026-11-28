# Pick-Exe.ps1 - which of the three builds this PC runs.
#   victory-zen3.exe  compiled for AMD Zen 3 (-C target-cpu=znver3): AMD family 19h (Ryzen 5000 / 7000, Zen 3 and
#                     Zen 4) and 1Ah (Ryzen 9000, Zen 5), which have every instruction Zen 3 has.
#   victory-avx2.exe  compiled for any processor with AVX2 (-C target-cpu=x86-64-v3): Intel 4th gen (Haswell) and
#                     newer, AMD Ryzen 1000-3000.
#   victory.exe       the same source for any x86-64 processor.
function Test-Avx2 {
    # PF_AVX2_INSTRUCTIONS_AVAILABLE (40), Windows 10 and newer.
    try {
        if (-not ('VictoryCpu' -as [type])) {
            Add-Type -Namespace '' -Name 'VictoryCpu' -MemberDefinition '[DllImport("kernel32.dll")] public static extern bool IsProcessorFeaturePresent(uint feature);'
        }
        return [VictoryCpu]::IsProcessorFeaturePresent(40)
    } catch { return $false }
}

function Get-VictoryExe([string]$pack, [string]$cpu = 'auto') {
    $zen3 = Join-Path $pack 'victory-zen3.exe'
    $avx2 = Join-Path $pack 'victory-avx2.exe'
    $generic = Join-Path $pack 'victory.exe'
    if (!(Test-Path -LiteralPath $generic -PathType Leaf)) {
        $root = (Resolve-Path (Join-Path $pack '..\..')).Path
        $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
        if (![IO.Path]::IsPathRooted($target)) { $target = Join-Path $root $target }
        $generic = Join-Path $target 'release\victory.exe'
    }
    if ($cpu -eq 'auto') {
        $cpu = 'generic'
        try {
            $p = Get-CimInstance Win32_Processor | Select-Object -First 1
            # Description reads e.g. "AMD64 Family 25 Model 33 Stepping 0" (25 = 19h).
            if ($p.Manufacturer -eq 'AuthenticAMD' -and $p.Description -match 'Family (\d+)' -and [int]$Matches[1] -ge 25) { $cpu = 'zen3' }
        } catch {}
        if ($cpu -eq 'generic' -and (Test-Avx2)) { $cpu = 'avx2' }
    }
    $exe = switch ($cpu) {
        'zen3' { if (Test-Path $zen3) { $zen3 } else { $generic } }
        'avx2' { if (Test-Path $avx2) { $avx2 } else { $generic } }
        default { $generic }
    }
    if (!(Test-Path -LiteralPath $exe -PathType Leaf)) {
        throw 'Build the runtime at the repository root with cargo build --release --locked -p victory.'
    }
    $what = if ($exe -eq $zen3) { 'AMD Zen 3 and newer' } elseif ($exe -eq $avx2) { 'processors with AVX2' } else { 'any x86-64 processor' }
    Write-Host "Build: $(Split-Path $exe -Leaf) ($what)"
    $exe
}
