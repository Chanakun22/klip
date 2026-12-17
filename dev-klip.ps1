$ErrorActionPreference = "Stop"
$env:CARGO_TARGET_DIR = "$env:LOCALAPPDATA\klip-target"
cargo run --manifest-path src-tauri/Cargo.toml
