# Find-Game.ps1 - the folder with game_scarlett_master.exe: given, remembered (game-path.txt), next to this
# pack, or picked once in a folder window (or typed in the console if no window can be shown).
function Test-GameDir([string]$d) { $d -and (Test-Path -LiteralPath (Join-Path $d 'game_scarlett_master.exe')) }

function Find-GameDir([string]$pack, [string]$given) {
    $settingsDir = Join-Path $env:LOCALAPPDATA 'VIctory-RTX-Pack'
    [void][IO.Directory]::CreateDirectory($settingsDir)
    $remembered = Join-Path $settingsDir 'game-path.txt'
    $dir = $given
    if (-not (Test-GameDir $dir) -and (Test-Path $remembered)) { $dir = (Get-Content $remembered -Raw).Trim() }
    if (-not (Test-GameDir $dir)) {
        foreach ($d in @((Join-Path (Split-Path $pack -Parent) 'Game'), (Split-Path $pack -Parent), $pack)) {
            if (Test-GameDir $d) { $dir = $d; break }
        }
    }
    while (-not (Test-GameDir $dir)) {
        Write-Host ''
        Write-Host 'Укажите папку игры, в которой лежит game_scarlett_master.exe (ваша копия Xbox Series 1.0.2.1).'
        Write-Host 'Point to the game folder that contains game_scarlett_master.exe.'
        $picked = $null
        try {
            Add-Type -AssemblyName System.Windows.Forms
            $dialog = New-Object System.Windows.Forms.FolderBrowserDialog
            $dialog.Description = 'Папка игры с game_scarlett_master.exe / Game folder with game_scarlett_master.exe'
            $dialog.ShowNewFolderButton = $false
            $owner = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }
            if ($dialog.ShowDialog($owner) -eq [System.Windows.Forms.DialogResult]::OK) { $picked = $dialog.SelectedPath }
            $owner.Dispose()
        } catch {}
        if (-not $picked) {
            $picked = Read-Host 'Вставьте путь к папке и нажмите Enter (например D:\Games\GTA6) / Paste the folder path and press Enter'
            if ($null -eq $picked) { Write-Host 'No game folder: start it with -GameDir "D:\Path\To\Game"'; exit 2 }
        }
        $dir = $picked.Trim('"', ' ')
        if (-not (Test-GameDir $dir)) { Write-Host "В папке $dir нет game_scarlett_master.exe / not found there." }
    }
    Set-Content -Path $remembered -Value $dir -Encoding UTF8
    (Resolve-Path -LiteralPath $dir).Path
}
