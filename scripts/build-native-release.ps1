param(
    [switch]$RebuildVcam,
    [switch]$SkipInstaller,
    [switch]$SkipTests
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

# Read canonical workspace version from Cargo.toml
$cargoRaw = [System.IO.File]::ReadAllText((Join-Path $root "Cargo.toml"))
$verMatch = [regex]::Match($cargoRaw, '(?m)^version\s*=\s*"([^"]+)"')
if (-not $verMatch.Success) {
    throw "Unable to read workspace version from Cargo.toml"
}
$appVersion = $verMatch.Groups[1].Value
Write-Host "==> Building MinCapture Native v$appVersion" -ForegroundColor Magenta

Write-Host "==> [1/5] Checking Virtual Camera COM Driver (mincapture-vcam64.dll)..." -ForegroundColor Cyan
$vcamDll = Join-Path $root "src-tauri\resources\mincapture-vcam64.dll"
if ($RebuildVcam -or -not (Test-Path $vcamDll)) {
    & powershell -ExecutionPolicy Bypass -File (Join-Path $root "scripts\build-vcam.ps1")
    if ($LASTEXITCODE -ne 0) { throw "Virtual Camera DLL build failed" }
}
else {
    Write-Host "    Found existing $vcamDll ($((Get-Item $vcamDll).Length) bytes)"
}

if (-not $SkipTests) {
    Write-Host "==> [2/5] Running Rust workspace unit tests..." -ForegroundColor Cyan
    cargo test --workspace --lib
    if ($LASTEXITCODE -ne 0) { throw "Rust workspace unit tests failed" }

    $dotnetTestProj = Join-Path $root "native-ui\MinCapture.App.Tests\MinCapture.App.Tests.csproj"
    if (Test-Path $dotnetTestProj) {
        Write-Host "==> [2/5] Running .NET Native UI tests..." -ForegroundColor Cyan
        dotnet test $dotnetTestProj -c Release
        if ($LASTEXITCODE -ne 0) { throw ".NET Native UI tests failed" }
    }
}

Write-Host "==> [3/5] Building Rust Core FFI (mincapture_ffi.dll --release)..." -ForegroundColor Cyan
cargo build -p mincapture-ffi --release
if ($LASTEXITCODE -ne 0) { throw "Rust mincapture-ffi release build failed" }

$ffiDll = Join-Path $root "target\release\mincapture_ffi.dll"
if (-not (Test-Path $ffiDll)) { throw "Missing $ffiDll after cargo build" }

Write-Host "==> [4/5] Publishing Avalonia 11 Native UI (.NET 10 win-x64 ReadyToRun)..." -ForegroundColor Cyan
$publishDir = Join-Path $root "dist-native\publish"
if (Test-Path $publishDir) { Remove-Item -Recurse -Force $publishDir }

dotnet publish (Join-Path $root "native-ui\MinCapture.App\MinCapture.App.csproj") `
    -c Release `
    -r win-x64 `
    --self-contained true `
    -p:PublishReadyToRun=true `
    -p:DebugType=None `
    -p:DebugSymbols=false `
    -o $publishDir
if ($LASTEXITCODE -ne 0) { throw "dotnet publish failed" }

Copy-Item $ffiDll (Join-Path $publishDir "mincapture_ffi.dll") -Force

# Copy DirectML.dll emitted by ort-sys (required load-time dependency of mincapture_ffi.dll)
$directMlDll = Join-Path $root "target\release\DirectML.dll"
if (Test-Path $directMlDll) {
    Copy-Item $directMlDll (Join-Path $publishDir "DirectML.dll") -Force
    Write-Host "    Bundled DirectML.dll ($(([math]::Round((Get-Item $directMlDll).Length / 1MB, 2))) MB)"
}
else {
    Write-Warning "DirectML.dll not found in target\release; ensure target Windows machines have DirectML installed."
}

# App-local MSVC C++ Redistributable CRT DLLs (supported by Microsoft for self-contained x64 apps)
$vswhere = "C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe"
if (Test-Path $vswhere) {
    $vsPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if ($vsPath) {
        $crtDir = Get-ChildItem -Path (Join-Path $vsPath "VC\Redist\MSVC") -Recurse -Directory -Filter "Microsoft.VC14*.CRT" -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match '\\x64\\' } |
            Sort-Object FullName -Descending |
            Select-Object -First 1 -ExpandProperty FullName
        if ($crtDir) {
            foreach ($dllName in @("vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll", "msvcp140_1.dll")) {
                $src = Join-Path $crtDir $dllName
                if (Test-Path $src) {
                    Copy-Item $src (Join-Path $publishDir $dllName) -Force
                }
            }
            Write-Host "    Bundled app-local MSVC x64 CRT DLLs from $crtDir"
        }
    }
}

New-Item -ItemType Directory -Force -Path (Join-Path $publishDir "resources") | Out-Null
Copy-Item $vcamDll (Join-Path $publishDir "resources\mincapture-vcam64.dll") -Force

if (-not $SkipInstaller) {
    Write-Host "==> [5/5] Packaging Windows 11 Native NSIS Setup Installer (v$appVersion)..." -ForegroundColor Cyan
    $makensis = @(
        (Get-Command makensis -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source),
        "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe",
        "C:\Program Files (x86)\NSIS\makensis.exe",
        "C:\Program Files\NSIS\makensis.exe"
    ) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1

    if (-not $makensis) {
        throw "makensis.exe not found; install NSIS or pass -SkipInstaller"
    }

    & $makensis /V2 "/DAPP_VERSION=$appVersion" (Join-Path $root "native-ui\installer\MinCaptureNative.nsi")
    if ($LASTEXITCODE -ne 0) { throw "NSIS packaging failed" }

    $setup = Join-Path $root "dist-native\MinCapture_Native_${appVersion}_x64-setup.exe"
    if (-not (Test-Path $setup)) { throw "Expected installer not found: $setup" }
    $sizeMb = [math]::Round((Get-Item $setup).Length / 1MB, 2)
    Write-Host ""
    Write-Host "SUCCESS! Native Release Installer created:" -ForegroundColor Green
    Write-Host "  $setup ($sizeMb MB)" -ForegroundColor Green
}
