function Set-VictoryMemoryOptions {
    param([System.Collections.IDictionary]$Settings, [switch]$Full)
    $Settings['VICTORY_SLOT_EVICT'] = '1'
    $Settings['VICTORY_ALLOCATOR_TRIM'] = '1'
    $Settings['VICTORY_BUDGET_PACK'] = '1'
    $Settings['VICTORY_PRELUDE_POOL'] = '1'
    $Settings['VICTORY_TEARING'] = '1'
    if ($Full) {
        $Settings['VICTORY_GPU_DETILE'] = '1'
        $Settings['VICTORY_GPU_DETILE_VERIFY'] = '0'
        $Settings['VICTORY_GPU_DETILE_OUT_MB'] = '512'
        $Settings['VICTORY_GPU_DETILE_RAW_MB'] = '512'
        $Settings['VICTORY_GPU_DETILE_TRIM'] = '1'
        $Settings['VICTORY_BINDLESS_FEEDBACK'] = '1'
        $Settings['VICTORY_SLOT_EVICT_PERCENT'] = '60'
        $Settings['VICTORY_SLOT_EVICT_LOW_PERCENT'] = '50'
        $Settings['VICTORY_STAGE_POOL_MB'] = '64'
        $Settings['VICTORY_CARD_WINDOW_UPLOAD_MB'] = '256'
    }
}

function Get-VictorySeriesSPicture {
    param([string]$Dlss, [string]$SavedHeight, [bool]$SeriesS, [bool]$ExplicitDlss = $false)
    $modes = @{ '1080' = 'dlaa'; '720' = 'quality'; '626' = 'balanced'; '540' = 'performance' }
    if ($SeriesS -and $Dlss -ne 'off' -and !$ExplicitDlss -and $modes.ContainsKey($SavedHeight)) {
        $Dlss = $modes[$SavedHeight]
    }
    $height = switch ($Dlss) {
        'dlaa' { '1080' }
        'balanced' { '626' }
        'performance' { '540' }
        default { '720' }
    }
    [pscustomobject]@{ Dlss = $Dlss; Height = $height }
}
