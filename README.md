<div align="center">

<img src="src-tauri/icons/icon.png" alt="Klip Icon" width="88" height="88" />

# Klip

**Ultra-fast, privacy-first native Rust clipboard manager for Windows 10 & 11.**

Zero WebView2 · ~7 MB standalone binary · Instant Thai & English fuzzy search

[![CI](https://github.com/Chanakun22/klip/actions/workflows/ci.yml/badge.svg)](https://github.com/Chanakun22/klip/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Chanakun22/klip?label=Download&color=0A84FF)](https://github.com/Chanakun22/klip/releases/latest)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011-0078D6?logo=windows&logoColor=white)](https://github.com/Chanakun22/klip/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)

[**English**](README.md) · [**ภาษาไทย**](README.th.md) · [**Changelog**](CHANGELOG.md)

<br />

<img src="docs/assets/social-preview.png" alt="Klip Preview" width="820" />

</div>

---

## Why Klip?

- **Instant `Win+V` Overlay (Zero Focus Steal):** Uses a native `WS_EX_NOACTIVATE` Win32 overlay with Windows 11 Mica/Acrylic rounded corners — opens right where you work without stealing focus from your editor or browser.
- **100% Native Rust (Zero WebView2):** Built with `iced 0.13` + `tiny-skia` + `cosmic-text`. No Electron, no Edge WebView2 processes, minimal idle RAM and CPU.
- **Rich Clipboard Types:** Automatically classifies **Text**, **Code**, **Links**, **Color Swatches** (`#HEX` / `rgb()`), **Images / Screenshots**, and **Files (`CF_HDROP`)** with rounded thumbnails.
- **Millisecond Thai & English Fuzzy Search:** Powered by SQLite FTS5 trigram indexing + in-memory `HotCache` + `nucleo-matcher`.
- **Smart Transforms & Quick Look:** Press `Space` to inspect full content, pretty-print JSON, strip tracking parameters (`?utm_*`), or paste as plain text (`Shift+Enter`).
- **Privacy First:** Respects Windows privacy clipboard formats and automatically ignores password managers (`1Password`, `Bitwarden`, `KeePass`, `KeePassXC`, `Dashlane`, `LastPass`). 100% local storage, zero telemetry.
- **Customizable UI:** System-following **Dark / Light** theme, **Small / Medium / Large** font scale, and **Thai / English** UI (defaults to your Windows Display Language automatically).

---

## Quick Start

1. Download **`klip-vX.Y.Z-windows-x64.zip`** (portable archive with `klip.exe`) or standalone **`klip-vX.Y.Z-windows-x64.exe`** from [**GitHub Releases**](https://github.com/Chanakun22/klip/releases/latest).
2. Run the executable — no installer or Administrator rights required.
3. Press **`Win+V`** (or **`Alt+V`**) anywhere to open Klip.

> **Verify download integrity:** Every release includes `SHA256SUMS.txt` and GitHub Build Provenance Attestations (`gh attestation verify klip-vX.Y.Z-windows-x64.exe --owner Chanakun22`).

---

## Keyboard Shortcuts

| Action | Shortcut / Gesture |
| :--- | :--- |
| Open / Close Klip | `Win+V` or `Alt+V` (or click System Tray icon) |
| Paste immediately | Click item or press `Enter` |
| Paste as Plain Text | `Shift+Click` or `Shift+Enter` |
| Quick Look preview | `Space` |
| Context menu (Copy only / JSON / Strip UTM) | Right-click item |
| Pin / Unpin item | Pin icon or `Ctrl+P` |
| Delete item (5s Undo) | `Delete`, then `Ctrl+Z` to undo |
| Focus search bar | `Ctrl+F` (or just start typing) |
| Open Settings | Gear icon, `Ctrl+,`, or Tray → Settings |
| Close overlay / modal | `Esc` or click outside |

---

## Build from Source

**Requirements:** Windows 10/11 (x64) and [Rust stable toolchain](https://rustup.rs/) (MSVC).

```powershell
# Build release binary and launch Klip
.\run-klip.ps1

# Or build manually
cargo build --release --manifest-path src-tauri/Cargo.toml
```

### Run Tests & Lints

```powershell
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets
cargo test --manifest-path src-tauri/Cargo.toml
```

---

## License

Released under the [MIT License](LICENSE).
