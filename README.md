<div align="center">

<img src="src-tauri/icons/icon.png" alt="Klip Icon" width="88" height="88" />

# Klip

**Fast, calm, privacy-first native Rust clipboard manager for Windows 10 & 11.**

Zero WebView2 · ~7.7 MB portable binary · Instant Thai & English fuzzy search · 0-FPS idle

[![CI](https://github.com/Chanakun22/klip/actions/workflows/ci.yml/badge.svg)](https://github.com/Chanakun22/klip/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Chanakun22/klip?label=Download&color=0A84FF)](https://github.com/Chanakun22/klip/releases/latest)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011-0078D6?logo=windows&logoColor=white)](https://github.com/Chanakun22/klip/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)

[**English**](README.md) · [**ภาษาไทย**](README.th.md) · [**Changelog**](CHANGELOG.md)

<br />

<img src="https://raw.githubusercontent.com/Chanakun22/klip/main/docs/assets/social-preview.png?v=2.3.1" alt="Klip Preview" width="820" />

</div>

---

## Highlights

- **Instant `Win+V` Overlay (Zero Focus Steal):** Native Win32 `WS_EX_NOACTIVATE` overlay with Windows 11 rounded corners — opens in **Fixed**, **Cursor-anchored**, or **Free-drag** mode without stealing focus from your active app.
- **Quiet Utility Interface (v2.3):** Search-first merged top bar with overflow menu (`⋯`), compact `History` / `Pinned` + type filter strip, dense `52px` single-line rows (7–8 clips above the fold), conditional `Keep open` / `Paused` chips, and 4-tab Settings (`General`, `Display`, `Privacy`, `Data`).
- **Tactile Feedback & Zero Layout Shift:** Fixed-height (`30px`) unified footer arbitrates `Undo (5s→1s)`, `Toast`, `Paste Session`, and live **`Shift` / `Ctrl`** shortcut hints with **0px list shift**. Actions trigger a brief `650ms` inline row commit flash (`Copy`, `Pin`, `Paste`) at **0-FPS idle**.
- **Rapid Multi-Paste Workflow:** `keep_open_after_paste` stays on by default with ephemeral **`Pasted` / `Next`** badges that auto-reset on any external copy or after 60s hidden.
- **Rich Clipboard Classification:** Automatically detects **Text**, **Code**, **Links**, **Color Swatches** (`#HEX` / `rgb()`), **Images / Screenshots**, and **Files (`CF_HDROP`)** with rounded RGBA thumbnails.
- **Millisecond Thai & English Fuzzy Search:** SQLite FTS5 trigram indexing + in-memory `HotCache` + `nucleo-matcher`, with bundled **IBM Plex Sans Thai** fonts and grapheme-safe highlight alignment.
- **Smart Transforms & Quick Look:** Hover a row and press `Space` to inspect full content, pretty-print JSON, strip tracking parameters (`?utm_*`), or paste as plain text (`Shift+Enter`).
- **Privacy First & Built-in Self-Updater:** 100% local SQLite storage with zero telemetry, respects Windows privacy clipboard formats, and auto-ignores password managers (`1Password`, `Bitwarden`, `KeePass`, `KeePassXC`, `Dashlane`, `LastPass`). Background updates check GitHub Releases via WinHTTP and verify `SHA256SUMS.txt` using Windows CNG before atomic swap.

---

## Quick Start

1. Download **`klip-vX.Y.Z-windows-x64.zip`** (portable archive containing `klip.exe`) or standalone **`klip-vX.Y.Z-windows-x64.exe`** from [**GitHub Releases**](https://github.com/Chanakun22/klip/releases/latest).
2. Run the executable — no installer or Administrator rights required.
3. Press **`Win+V`** (or **`Alt+V`**) from anywhere to open Klip.

> **Verify integrity:** Every release ships with `SHA256SUMS.txt` and GitHub Build Provenance Attestations:
> ```powershell
> gh attestation verify klip-vX.Y.Z-windows-x64.exe --owner Chanakun22
> ```

> **Portable / isolated profile:** Set `KLIP_DATA_DIR` to run Klip with an isolated database and config without modifying Windows startup entries.

---

## Keyboard Shortcuts & Gestures

| Action | Shortcut / Gesture |
| :--- | :--- |
| Open / Close Klip | `Win+V` or `Alt+V` (or click System Tray icon) |
| Paste immediately | Click row or press `Enter` |
| Quick-paste item 1–9 | `Ctrl+1` … `Ctrl+9` (hold `Ctrl` to preview badges & hint) |
| Paste as Plain Text | `Shift+Click`, `Shift+Enter`, or `Ctrl+Shift+1`…`9` (hold `Shift` for live hint) |
| Quick Look preview | Hover a row and press `Space` (or from Context Menu) |
| Context menu (Copy only / JSON / Strip UTM) | Right-click item or hover `⋯` button |
| Pin / Unpin item | Hover Pin icon or `Ctrl+P` |
| Delete item (5s countdown Undo) | `Delete`, then `Ctrl+Z` to restore |
| Focus search bar | `Ctrl+F` (or just start typing) |
| Open Settings (4-tab) | Overflow menu (`⋯`) → Settings, `Ctrl+,`, or Tray → Settings |
| Dismiss top layer / hide overlay | `Esc` or click outside |

---

## Architecture at a Glance

- **UI & Rendering:** `iced 0.13` (`tiny-skia` software renderer, `cosmic-text`, zero shadows for partial-damage safety, WCAG AA & 1.4.11 verified Light/Dark palettes).
- **Platform Layer:** Pure Win32 (`windows` 0.58) — `WS_EX_NOACTIVATE` overlay, Stage-1/Stage-2 keyboard hook routing, self-healing `HKCU\...\Run` startup sync, WinHTTP + CNG updater.
- **Storage & Search:** Bundled SQLite (`rusqlite` + FTS5), `blake3` content-addressed blob storage, `nucleo-matcher` fuzzy ranking.
- **Localization:** Full Thai & English UI (auto-detected from Windows Display Language via `GetUserPreferredUILanguages`).

---

## Build from Source

**Requirements:** Windows 10/11 (x64) and [Rust stable toolchain](https://rustup.rs/) (MSVC).

```powershell
# Build release binary and launch Klip
.\run-klip.ps1

# Or build manually (LTO + stripped, ~7.7 MB)
cargo build --release --manifest-path src-tauri/Cargo.toml
```

### Verification (CI Parity)

```powershell
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo test --manifest-path src-tauri/Cargo.toml --test interaction_and_contract
cargo test --manifest-path src-tauri/Cargo.toml --test font_and_i18n
```

---

## Security & Privacy

Klip stores all clipboard history locally and sends no telemetry. Network access is used exclusively by the optional GitHub Releases update check (`Chanakun22/klip`). See [SECURITY.md](SECURITY.md) for vulnerability reporting and security guarantees.

## License

Released under the [MIT License](LICENSE).
