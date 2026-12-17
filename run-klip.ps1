$ErrorActionPreference = "Stop"
$targetDir = "$env:LOCALAPPDATA\klip-target"
$env:CARGO_TARGET_DIR = $targetDir

Write-Host "Building Klip native release binary (iced 0.13 + tiny-skia + cosmic-text, zero WebView2)..." -ForegroundColor Cyan
cargo build --release --manifest-path src-tauri/Cargo.toml

$exe = Join-Path $targetDir "release\klip.exe"
$outDir = Join-Path $PSScriptRoot "dist-bin"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
Copy-Item -Force $exe (Join-Path $outDir "klip.exe")

Write-Host "Launching Klip (Press Win+V or Alt+V)..." -ForegroundColor Green
Start-Process (Join-Path $outDir "klip.exe")
