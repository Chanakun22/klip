# Contributing to Klip

Thank you for your interest in contributing to **Klip**!

## Prerequisites
- Windows 10 or Windows 11 (x64)
- [Rust stable toolchain](https://rustup.rs/) (MSVC target)

## Local Development

```powershell
# Run tests (unit, contract, Thai font fallback & i18n)
cargo test

# Run Clippy lints
cargo clippy --all-targets

# Build and launch native release binary
.\run-klip.ps1
```

## Guidelines
- Follow [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) (`feat:`, `fix:`, `perf:`, `docs:`, `ci:`, `test:`).
- Keep Klip fast, lightweight, and dependency-lean (**Native Rust**, `iced 0.13`, `windows 0.58`, **Zero WebView2** / heavy runtimes).
- All UI text must go through `src/i18n.rs` (both Thai and English) and use `TypeScale` in `src/ui.rs`.
- Add or update unit/contract tests for any behavior change.
