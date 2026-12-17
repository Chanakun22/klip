$ErrorActionPreference = "Stop"
$targetDir = "$env:LOCALAPPDATA\klip-target"
$env:CARGO_TARGET_DIR = $targetDir

Write-Host "Building Klip native release binary (iced 0.13 + tiny-skia + cosmic-text, zero WebView2)..." -ForegroundColor Cyan
cargo build --release --manifest-path src-tauri/Cargo.toml

$exe = Join-Path $targetDir "release\klip.exe"
$outDir = Join-Path $PSScriptRoot "dist-bin"
$dst = Join-Path $outDir "klip.exe"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

# Stop any running instance so Windows releases the binary file lock before overwrite
$running = Get-Process klip -ErrorAction SilentlyContinue
if ($running) {
    Write-Host "Stopping running Klip instance(s)..." -ForegroundColor Yellow
    $running | Stop-Process -Force
    Start-Sleep -Milliseconds 350
}

Copy-Item -Force $exe $dst

Write-Host "Launching Klip (Press Win+V or Alt+V)..." -ForegroundColor Green
Start-Process $dst
