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

# 1. Root Cargo.toml ([workspace.package] version — shared by mincapture-core & src-tauri)
$rootCargoPath = Join-Path $repoRoot "Cargo.toml"
$rootCargoRaw = [System.IO.File]::ReadAllText($rootCargoPath)
$rootCargoNext = [regex]::Replace($rootCargoRaw, '(?m)^version\s*=\s*"[^"]+"', "version = `"$clean`"", 1)
[System.IO.File]::WriteAllText($rootCargoPath, $rootCargoNext, $utf8NoBom)

# 2. package.json
$pkgPath = Join-Path $repoRoot "package.json"
$pkgRaw = [System.IO.File]::ReadAllText($pkgPath)
$pkgNext = [regex]::Replace($pkgRaw, '("version"\s*:\s*")[^"]+(")', "`${1}$clean`${2}", 1)
[System.IO.File]::WriteAllText($pkgPath, $pkgNext, $utf8NoBom)

# 3. src-tauri/tauri.conf.json
$tauriConfPath = Join-Path $repoRoot "src-tauri\tauri.conf.json"
$tauriRaw = [System.IO.File]::ReadAllText($tauriConfPath)
$tauriNext = [regex]::Replace($tauriRaw, '("version"\s*:\s*")[^"]+(")', "`${1}$clean`${2}", 1)
[System.IO.File]::WriteAllText($tauriConfPath, $tauriNext, $utf8NoBom)

# 4. src/stores/useAppStore.ts & src/lib/tauri-runtime.ts (frontend fallback appVersion)
$appStorePath = Join-Path $repoRoot "src\stores\useAppStore.ts"
if (Test-Path $appStorePath) {
    $storeRaw = [System.IO.File]::ReadAllText($appStorePath)
    $storeNext = [regex]::Replace($storeRaw, '(appVersion:\s*")[^"]+(")', "`${1}$clean`${2}", 1)
    [System.IO.File]::WriteAllText($appStorePath, $storeNext, $utf8NoBom)
}
$runtimePath = Join-Path $repoRoot "src\lib\tauri-runtime.ts"
if (Test-Path $runtimePath) {
    $rtRaw = [System.IO.File]::ReadAllText($runtimePath)
    $rtNext = [regex]::Replace($rtRaw, '(PREVIEW_APP_VERSION\s*=\s*")[^"]+(")', "`${1}$clean`${2}", 1)
    [System.IO.File]::WriteAllText($runtimePath, $rtNext, $utf8NoBom)
}

# 5. Refresh workspace Cargo.lock
Push-Location $repoRoot
$prevEap = $ErrorActionPreference
$ErrorActionPreference = "Continue"
try {
    cargo update --workspace --offline 2>&1 | Out-Null
    if ($LASTEXITCODE -ne 0) {
        cargo update --workspace
        if ($LASTEXITCODE -ne 0) {
            throw "cargo update --workspace failed with exit code $LASTEXITCODE"
        }
    }
}
finally {
    $ErrorActionPreference = $prevEap
    Pop-Location
}

Write-Host "Synchronized version to v$clean across:" -ForegroundColor Green
Write-Host "  - Cargo.toml (workspace -> mincapture-core, src-tauri)"
Write-Host "  - Cargo.lock"
Write-Host "  - package.json"
Write-Host "  - src-tauri/tauri.conf.json"
Write-Host "  - src/stores/useAppStore.ts"
Write-Host "  - src/lib/tauri-runtime.ts"
Write-Host ""
Write-Host "Next steps to publish a release:" -ForegroundColor Cyan
Write-Host "  git add Cargo.toml Cargo.lock package.json src-tauri/tauri.conf.json src/stores/useAppStore.ts src/lib/tauri-runtime.ts"
Write-Host "  git commit -m `"chore(release): bump version to v$clean`""
Write-Host "  git tag v$clean"
Write-Host "  git push origin main --tags"
