$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$vcamDir = Join-Path $repoRoot "vcam-filter"
$outDir = Join-Path $repoRoot "src-tauri\resources"
$buildDir = Join-Path $vcamDir "build"

New-Item -ItemType Directory -Force -Path $outDir | Out-Null
New-Item -ItemType Directory -Force -Path $buildDir | Out-Null

$vswhere = "C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe"
if (-not (Test-Path $vswhere)) {
    throw "vswhere.exe not found at $vswhere. Please install Visual Studio 2022 C++ Build Tools."
}

$vsPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath | Select-Object -First 1
if (-not $vsPath) {
    throw "Visual Studio C++ x64 Build Tools not found."
}

$vcvars = Join-Path $vsPath "VC\Auxiliary\Build\vcvars64.bat"
if (-not (Test-Path $vcvars)) {
    throw "vcvars64.bat not found at $vcvars"
}

$dllOut = Join-Path $outDir "mincapture-vcam64.dll"
$testOut = Join-Path $buildDir "test_vcam_com.exe"
$srcCpp = Join-Path $vcamDir "mincapture_vcam.cpp"
$defFile = Join-Path $vcamDir "mincapture_vcam.def"
$testCpp = Join-Path $vcamDir "test_vcam_com.cpp"

$batPath = Join-Path $buildDir "compile.bat"
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$cmd = @"
@echo off
chcp 65001 >nul
call "$vcvars" >nul
if errorlevel 1 exit /b %errorlevel%
cl.exe /nologo /std:c++20 /O2 /MT /EHsc /W3 /LD "$srcCpp" /Fo"$buildDir\mincapture_vcam.obj" /Fe"$dllOut" /link /DEF:"$defFile" /IMPLIB:"$buildDir\mincapture_vcam.lib" strmiids.lib ole32.lib oleaut32.lib advapi32.lib winmm.lib
if errorlevel 1 exit /b %errorlevel%
cl.exe /nologo /std:c++20 /O2 /MT /EHsc /W3 "$testCpp" /Fo"$buildDir\test_vcam_com.obj" /Fe"$testOut" /link strmiids.lib ole32.lib
if errorlevel 1 exit /b %errorlevel%
"@
[System.IO.File]::WriteAllText($batPath, $cmd, $utf8NoBom)

cmd.exe /c "`"$batPath`""
if ($LASTEXITCODE -ne 0) {
    throw "MSVC compilation failed with exit code $LASTEXITCODE"
}

Write-Host "Built DLL: $dllOut ($((Get-Item $dllOut).Length) bytes)"
Write-Host "Running DirectShow COM end-to-end verification harness..."
& $testOut $dllOut
if ($LASTEXITCODE -ne 0) {
    throw "DirectShow COM verification failed with exit code $LASTEXITCODE"
}
