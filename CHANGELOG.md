# Changelog

All notable changes to **Klip** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [2.1.1] - 2026-12-17

### Changed
- **Compact Single-Line Clip Cards**: Enforced uniform single-line titles (`50px` row height at Medium scale, `4px` inter-row spacing) with tighter vertical padding, `1px` crisp hairline borders, `24px` kind icons, and `32px` image thumbnails — increasing visible items per viewport from ~4.7 to ~7 with O(1) drift-free scroll offsets.
- **Overlay Visual Polish**: Elevated card surfaces, standalone filter pill chips, and a sunken search bar for cleaner visual hierarchy in both light and dark modes.

### Fixed
- **Thai-Safe Width-Aware Truncation**: Replaced fixed 68-char preview truncation with advance-width budgeting and `Wrapping::None` on both plain and highlighted search text, preventing orphaned Thai combining marks and dangling leading vowels (`เ แ โ ใ ไ`) before `…`, verified against `cosmic-text` shaping across Small/Medium/Large font scales.

## [2.1.0] - 2026-12-17

### Added
- **Native Rust UI (`iced 0.13` + `tiny-skia` + `cosmic-text`)**: Replaced Tauri + WebView2 with a pure native Windows 10/11 binary (~7.2 MB standalone, zero WebView2 runtime, ultra-low RAM footprint).
- **Multi-language UI (`i18n`)**: Full Thai and English localization across the main overlay, context menu, Quick Look, Settings, toasts, relative timestamps, and System Tray menu — defaults to **Windows Display Language** via `GetUserPreferredUILanguages(MUI_LANGUAGE_NAME)` with RFC 4647 BCP 47 lookup and live language switching.
- **Font Size Setting (`Small` / `Medium` / `Large`)**: Unified semantic `TypeScale` with proportional row heights, scroll-offset coupling, and safe Thai diacritic line-height clearance (`1.32`).
- **Context Action Menu & Undoable Delete**: Right-click menu with contextual descriptions and 5-second `Ctrl+Z` undo banner preserving image blobs during the undo window.
- **Native App Icon & GitHub Release Pipeline**: Multi-resolution Windows `.ico` (`16/24/32/48/256px`), updated System Tray icon, `SHA256SUMS.txt` checksums, and GitHub Build Provenance Attestations.

### Fixed
- **Thai Semibold Fallback Bug**: Resolved `cosmic-text` weight-600 fallback to `Angsana New` (which shrank active Thai filter tabs by ~24%) by switching emphasized UI text to `Weight::Bold`, aligning cleanly with `Leelawadee UI Bold` across all weights with zero `.notdef` glyphs.
- **Settings & Overlay Stability**: Dedicated full-window Settings view, fixed `tiny-skia` partial-damage shadow stacking, and hover-wheel forwarding in `WS_EX_NOACTIVATE` mode.

### Removed
- Removed legacy v1 Tauri / React / WebView2 frontend and Node.js build dependency.

## [1.0.0] - 2026-12-17

### Added
- Global `Win+V` (with `Alt+V` fallback) non-activating overlay (`WS_EX_NOACTIVATE`) that preserves target app focus and caret.
- Multi-format clipboard capture: Text, Code, Link, Color swatches, Images (PNG/DIB/Snipping Tool), and Files (`CF_HDROP` with image thumbnails).
- Instant Thai + English fuzzy search powered by SQLite FTS5 trigram index, in-memory `HotCache`, and `nucleo-matcher`.
- Privacy guards respecting Windows `ExcludeClipboardContentFromMonitorProcessing` and `CanIncludeInClipboardHistory`, plus customizable excluded apps.
- Quick Look preview sheet with JSON formatting and URL UTM-tracking stripper.
- Per-user Windows Startup (`HKCU\...\Run` with `--autostart`) and configurable unpinned history retention (24h / 7d / 30d / Never).
- System Tray menu with direct Settings access, pause/resume toggle, and live process-tree RAM telemetry.
