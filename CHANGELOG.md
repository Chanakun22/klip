# Changelog

All notable changes to **Klip** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.0.0] - 2026-12-17

### Added
- Global `Win+V` (with `Alt+V` fallback) non-activating overlay (`WS_EX_NOACTIVATE`) that preserves target app focus and caret.
- Multi-format clipboard capture: Text, Code, Link, Color swatches, Images (PNG/DIB/Snipping Tool), and Files (`CF_HDROP` with image thumbnails).
- Instant Thai + English fuzzy search powered by SQLite FTS5 trigram index, in-memory `HotCache`, and `nucleo-matcher`.
- Privacy guards respecting Windows `ExcludeClipboardContentFromMonitorProcessing` and `CanIncludeInClipboardHistory`, plus customizable excluded apps.
- Quick Look preview sheet with JSON formatting and URL UTM-tracking stripper.
- Per-user Windows Startup (`HKCU\...\Run` with `--autostart`) and configurable unpinned history retention (24h / 7d / 30d / Never).
- Per-user Windows NSIS installer (`Klip_1.0.0_x64-setup.exe`) with embedded WebView2 bootstrapper (no Administrator UAC required).
- System Tray menu with direct Settings access, pause/resume toggle, and live process-tree RAM telemetry.

### Performance
- Dynamic `WH_MOUSE_LL` hook lifecycle (installed only while overlay is visible; 0% idle mouse CPU overhead).
- Suppressed hidden WebView2 `clipboard-updated` IPC wakeups on `Ctrl+C`.
- Release builds disable background trace logging unless `KLIP_TRACE=1` is set.
- Removed CPU-bound CSS `backdrop-filter` under `--disable-gpu` mode for smooth low-spec rendering.

### Accessibility & UX
- WCAG 2.1 AA contrast tokens, WAI-ARIA `listbox`/`tablist`/`dialog`/`switch` semantics, `aria-live` toasts, and `Home`/`End` keyboard navigation.
- Clear paused-capture status banner with 1-click resume.
