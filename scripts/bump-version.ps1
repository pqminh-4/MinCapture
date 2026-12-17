param(
    [Parameter(Mandatory = $true, Position = 0)]
    [string]$NewVersion
)

$ErrorActionPreference = "Stop"

$clean = $NewVersion.Trim().TrimStart("v")
if ($clean -notmatch '^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$') {
    throw "Invalid SemVer version '$NewVersion'. Expected format: X.Y.Z (e.g. 0.2.0)"
}
$winQuad = ($clean -split '-')[0] + ".0"

$repoRoot = Split-Path -Parent $PSScriptRoot
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

# 1. Root Cargo.toml ([workspace.package] version — shared by mincapture-core, mincapture-iced, mincapture-ffi, src-tauri)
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

# 4. native-ui/MinCapture.App/MinCapture.App.csproj
$csprojPath = Join-Path $repoRoot "native-ui\MinCapture.App\MinCapture.App.csproj"
$csprojRaw = [System.IO.File]::ReadAllText($csprojPath)
$csprojNext = [regex]::Replace($csprojRaw, '(<Version>)[^<]+(</Version>)', "`${1}$clean`${2}", 1)
[System.IO.File]::WriteAllText($csprojPath, $csprojNext, $utf8NoBom)

# 5. native-ui/MinCapture.App/app.manifest
$manifestPath = Join-Path $repoRoot "native-ui\MinCapture.App\app.manifest"
if (Test-Path $manifestPath) {
    $manRaw = [System.IO.File]::ReadAllText($manifestPath)
    $manNext = [regex]::Replace($manRaw, '(assemblyIdentity\s+version=")[^"]+(")', "`${1}$winQuad`${2}", 1)
    [System.IO.File]::WriteAllText($manifestPath, $manNext, $utf8NoBom)
}

# 6. native-ui/installer/MinCaptureNative.nsi
$nsiPath = Join-Path $repoRoot "native-ui\installer\MinCaptureNative.nsi"
$nsiRaw = [System.IO.File]::ReadAllText($nsiPath)
$nsiNext = [regex]::Replace($nsiRaw, '(!define APP_VERSION\s+")[^"]+(")', "`${1}$clean`${2}", 1)
[System.IO.File]::WriteAllText($nsiPath, $nsiNext, $utf8NoBom)

# 7. Refresh workspace Cargo.lock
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
Write-Host "  - Cargo.toml (workspace -> mincapture-core, mincapture-iced, mincapture-ffi, src-tauri)"
Write-Host "  - Cargo.lock"
Write-Host "  - package.json"
Write-Host "  - src-tauri/tauri.conf.json"
Write-Host "  - native-ui/MinCapture.App/MinCapture.App.csproj"
Write-Host "  - native-ui/MinCapture.App/app.manifest ($winQuad)"
Write-Host "  - native-ui/installer/MinCaptureNative.nsi"
Write-Host ""
Write-Host "Next steps to publish a release:" -ForegroundColor Cyan
Write-Host "  git add Cargo.toml Cargo.lock package.json src-tauri/tauri.conf.json native-ui/MinCapture.App/MinCapture.App.csproj native-ui/MinCapture.App/app.manifest native-ui/installer/MinCaptureNative.nsi"
Write-Host "  git commit -m `"chore(release): bump version to v$clean`""
Write-Host "  git tag v$clean"
Write-Host "  git push origin main --tags"
