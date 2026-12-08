param(
    [Parameter(Mandatory = $true, Position = 0)]
    [string]$NewVersion
)

$ErrorActionPreference = "Stop"

$clean = $NewVersion.Trim().TrimStart("v")
if ($clean -notmatch '^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$') {
    throw "Invalid SemVer version '$NewVersion'. Expected format: X.Y.Z (e.g. 0.2.0)"
}

$repoRoot = Split-Path -Parent $PSScriptRoot
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

# 1. package.json
$pkgPath = Join-Path $repoRoot "package.json"
$pkgRaw = [System.IO.File]::ReadAllText($pkgPath)
$pkgNext = [regex]::Replace($pkgRaw, '("version"\s*:\s*")[^"]+(")', "`${1}$clean`${2}", 1)
[System.IO.File]::WriteAllText($pkgPath, $pkgNext, $utf8NoBom)

# 2. src-tauri/tauri.conf.json
$tauriConfPath = Join-Path $repoRoot "src-tauri\tauri.conf.json"
$tauriRaw = [System.IO.File]::ReadAllText($tauriConfPath)
$tauriNext = [regex]::Replace($tauriRaw, '("version"\s*:\s*")[^"]+(")', "`${1}$clean`${2}", 1)
[System.IO.File]::WriteAllText($tauriConfPath, $tauriNext, $utf8NoBom)

# 3. src-tauri/Cargo.toml (update only [package] version)
$cargoPath = Join-Path $repoRoot "src-tauri\Cargo.toml"
$cargoRaw = [System.IO.File]::ReadAllText($cargoPath)
$cargoNext = [regex]::Replace($cargoRaw, '(?m)^version\s*=\s*"[^"]+"', "version = `"$clean`"", 1)
[System.IO.File]::WriteAllText($cargoPath, $cargoNext, $utf8NoBom)

Write-Host "Synchronized version to v$clean across:" -ForegroundColor Green
Write-Host "  - package.json"
Write-Host "  - src-tauri/tauri.conf.json"
Write-Host "  - src-tauri/Cargo.toml"
Write-Host ""
Write-Host "Next steps to publish an Auto-Update release:" -ForegroundColor Cyan
Write-Host "  git add package.json src-tauri/tauri.conf.json src-tauri/Cargo.toml src-tauri/Cargo.lock"
Write-Host "  git commit -m `"chore(release): bump version to v$clean`""
Write-Host "  git tag v$clean"
Write-Host "  git push origin main --tags"
