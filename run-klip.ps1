$ErrorActionPreference = "Stop"
$targetDir = "$env:LOCALAPPDATA\klip-target"
$env:CARGO_TARGET_DIR = $targetDir

Write-Host "Building Klip frontend..." -ForegroundColor Cyan
npm run build

Write-Host "Building Klip native release binary (GUI subsystem, no CMD)..." -ForegroundColor Cyan
cargo build --release --manifest-path src-tauri/Cargo.toml --features tauri/custom-protocol

$exe = Join-Path $targetDir "release\klip.exe"
$outDir = Join-Path $PSScriptRoot "dist-bin"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
Copy-Item -Force $exe (Join-Path $outDir "klip.exe")

$wv2 = Get-ChildItem -Path (Join-Path $targetDir "release\build") -Filter "WebView2Loader.dll" -Recurse -ErrorAction SilentlyContinue | Where-Object { $_.FullName -match "x64" } | Select-Object -First 1
if ($wv2) {
    Copy-Item -Force $wv2.FullName (Join-Path $outDir "WebView2Loader.dll")
}

Write-Host "Launching Klip silently to System Tray (Press Win+V or Alt+V)..." -ForegroundColor Green
Start-Process (Join-Path $outDir "klip.exe")
