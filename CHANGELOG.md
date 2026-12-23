# Changelog

All notable changes to **Klip** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [2.3.3] - 2026-12-23

### Changed
- **Header-Surface Window Dragging**: Removed the grip-only icon from inside the search bar and enabled dragging from empty surface space across the header and filter strip (`mouse_area` with `Grab` cursor) while keeping all interactive controls (`search_input`, `⋯`, `×`, tabs, dropdown, and status chips) clickable on the first press.
- **Position-Mode Drag Gating**: Allowed header dragging only in `cursor` (Near Mouse) and `free` (Free Move) modes via `is_header_draggable`, keeping `fixed` mode locked to its anchor. Dragging in `cursor` mode is ephemeral for the current open session and does not overwrite `saved_window_pos` (`should_persist_drag_pos`).

## [2.3.2] - 2026-12-22

### Added
- **Pinned/Unpinned Hairline Divider**: Added a 1px horizontal rule (`border_hairline`, `15px` total visual gap with `10px` side inset) between pinned items and copied history in the main list. It appears only when both groups have items and stays hidden inside the `Pinned` filter. Scroll-offset math (`compute_scroll_offset`) compensates for the divider height so keyboard navigation stays aligned.

### Changed
- **Flat Repository Layout**: Moved the Rust crate from `src-tauri/` to the repository root (`Cargo.toml`, `src/`, `tests/`, `fonts/`, `icons/`, `build.rs`, `clippy.toml`) and updated CI/release workflows, scripts, and documentation paths to match.
- **Theme Tokens & Thai Labels**: Adjusted light-mode amber text contrast (`rgb(154, 72, 0)`), unified corner radii and borderless secondary surfaces in `ui_theme.rs`, and simplified Thai labels in `i18n.rs` (removing English parenthetical tags on theme/position options and changing Quick Look `Plain` to `ข้อความล้วน`).
- **Telemetry & Overlay Cleanup**: Removed leftover `msedgewebview2.exe` role checks from `win32_telemetry.rs` and updated comments in `win32_overlay.rs` to match the native `iced` binary.

## [2.3.1] - 2026-12-22

### Added
- **Live Quasimode Feedforward (`Shift` & `Ctrl`)**: Holding `Shift` or `Ctrl` immediately morphs the footer hint (localized TH/EN) in `accent_text` to preview Plain-Text paste mode or `1–9` quick-paste shortcuts, reverting cleanly on key release.
- **Inline Row Commit Flash (Locus of Attention)**: `CopyOnly`, `TogglePin`, and visible-overlay `PasteCompleted` trigger a brief `650ms` one-shot `success_soft` / `success` highlight directly on the acted-upon clip row with sequence-guarded cleanup (0-FPS idle, WCAG AA & 1.4.11 verified).
- **1Hz Discrete Undo Countdown**: `PendingUndo` now displays remaining seconds (`Undo (5s)` → `1s`) using 1-second discrete ticks (5 redraws total across the undo window, 0-FPS idle when expired).

### Changed
- **Zero-Layout-Shift Unified Footer Slot**: Consolidated Undo, Toast, Paste Session, and live shortcut hints into a single fixed-height (`30px`) footer bar on the main overlay (`resolve_footer_slot`), eliminating vertical layout jumps in the clip list during transient actions.

## [2.3.0] - 2026-12-21

### Added
- **Search-First "Quiet Utility" Overlay Redesign**: Merged top search bar with clear button, inline overflow menu (`⋯`) grouping low-frequency window controls (`Keep open`, `Pause/Resume`, `Settings`, `Check/Install update`), compact filter strip (`History` / `Pinned` + inline type picker for `All / Text / Image / Code / Link / Color / File`), and conditional active status chips (`Keep open`, `Paused`) shown only when enabled.
- **4-Tab Segmented Settings**: Reorganized Settings into `General`, `Display`, `Privacy`, and `Data` tabs with zero endless scrolling while keeping every existing control intact.
- **Cursor-Anchored Placement & Paste Tracking**: Added `compute_cursor_pos` window placement mode (`cursor`) with screen-edge flip and work-area clamping, persisted `paste_count` / `last_pasted_at` schema columns (idempotent migration), defaulted `keep_open_after_paste` to `true`, and added a live Windows E2E test harness (`tests/live_windows_e2e.rs`).

### Changed
- **Higher Row Density & Modern Minimal Palette**: Reduced row height from `60px` to `52px` (`2px` spacing) with borderless unselected rows so 7–8 clips fit cleanly above the fold, refined Light/Dark WCAG AA palette (`light.success` raised for stronger contrast) while preserving `tiny-skia` zero-shadow safety.
- **Ephemeral Paste Session Lifecycle**: `session_pasted` (`Pasted` / `Next` badges) now resets automatically on a genuine external clipboard copy (`SELF_PASTE_SEQ`-filtered) or after 60 seconds of inactivity while hidden (sliding window on rapid `Win+V` toggles).

### Fixed
- **Hover-Only Spacebar Quick Look**: `Space` now opens Quick Look only when hovering a clip row (or from an open Context Menu / closing an open Quick Look), and the Stage-1 Win32 keyboard hook no longer swallows `Space` in other apps when not hovering a row.
- **Space-Free `windres` Staging**: Updated `src-tauri/build.rs` to stage `icon.ico` into `%TEMP%\klip-winres` so GNU `windres` works reliably when workspace paths contain spaces.

## [2.2.1] - 2026-12-18

### Fixed
- **Storage & Search Correctness**: Protected content-addressed image/thumbnail blobs from self-deletion when re-copying an expired clip, acquired `hot_cache.write()` while holding the SQLite write lock to prevent cross-thread cache inversion, retained FTS5 matches occurring past character 1024 during Stage-3 scoring, aligned legacy `settings.json` `launchAtStartup` default with `AppSettings::default()` (`true`), and switched `make_preview` to UAX #29 grapheme clusters.
- **Win32 Clipboard, Hotkey & Overlay Reliability**: Fixed UIPI elevation detection when `OpenProcess` succeeds but `OpenProcessToken` returns access denied, validated cached paste targets with `IsWindow` and verified `SetForegroundWindow` before `SendInput(Ctrl+V)`, closed the `SELF_PASTE_SEQ` TOCTOU window after `OpenClipboard`, freed `HGLOBAL` on lock/`SetClipboardData` failure, dynamically unregistered/re-registered `Win+V` on Settings toggle with key-repeat suppression in `WH_KEYBOARD_LL`, fixed `HKEY` leak in `set_autostart_enabled`, and checked `GetMessageW(...) > 0` across message pumps.
- **Native UI (`iced`) Stability & Thai UX**: Eliminated Rust 2021 `cmd_queue` `MutexGuard` retention across the wake command loop, routed updater errors to toasts instead of overwriting `self.error`, refreshed clip list/images when closing Settings opened from Tray, reverted unsaved Language/Font Size previews on hide, switched Stage-2 `Ctrl+*` shortcuts to physical key codes so they work on Thai keyboard layouts, guarded `ImageDecoded` completions with a cache generation counter, prevented UTF-8 boundary panics in `parse_css_color`, and added Quick Look fallback when full-res decode fails.
- **Self-Updater Hygiene**: Deferred `cleanup_previous_update()` until after the single-instance mutex check, propagated `WinHttpSetOption` redirect-policy errors, and skipped malformed/comment lines in `SHA256SUMS.txt`.

## [2.2.0] - 2026-12-17

### Added
- **In-App Self-Updater (WinHTTP + CNG SHA-256)**: Added a zero-dependency Windows updater that checks `Chanakun22/klip` GitHub Releases in the background (5s delayed startup, 6h interval) and on demand in Settings, surfaces a compact `↑ vX.Y.Z` button in the footer only when a newer stable release exists, verifies `SHA256SUMS.txt` via Windows CNG `BCryptHash` and HTTPS host allowlist across redirects, atomically swaps the running executable via `MoveFileExW` with rollback, releases the single-instance mutex before relaunch, and cleans up `.old` backups on next launch.

### Fixed
- **Thai & Unicode Search Highlight Alignment**: Fixed a coordinate space mismatch where `nucleo-matcher` emitted UAX #29 Extended Grapheme Cluster indices while `build_highlighted_text` sliced by Unicode scalar values (`char`), causing highlights to shift left after Thai combining marks (`ถ้`, `ด้`), decomposed accents (`cafe\u{0301}`), or ZWJ emoji. Also normalized multi-word `match_indices` (`sort_unstable` + `dedup`), guarded localized image titles from stale indices, and prevented synthetic truncation ellipses (`…`) from being highlighted.

## [2.1.3] - 2026-12-17

### Added
- **Bundled IBM Plex Sans Thai Fonts**: Embedded `IBMPlexSansThai-Regular.ttf` and `IBMPlexSansThai-Bold.ttf` directly into the binary for consistent, crisp Thai & English typography on every Windows 10/11 system.
- **Self-Healing Startup Registration**: Added startup reconciliation against `HKCU\...\Run` and `StartupApproved\Run` so moving or renaming the portable binary keeps Windows startup in sync while respecting Task Manager overrides.
- **Isolated Data Directory Override**: Added `KLIP_DATA_DIR` environment variable support for portable/isolated profiles without touching user startup registry entries.

### Changed
- **Versioned Standalone Release Asset & Tag Parity Gate**: Renamed standalone GitHub Release executable to `klip-vX.Y.Z-windows-x64.exe` (keeping canonical `klip.exe` inside `klip-vX.Y.Z-windows-x64.zip`), enforced tag-to-`Cargo.toml` version parity in CI, and updated `README.md` / `README.th.md` and `docs/assets/social-preview.png` with an authentic capture of the Fluent 2 overlay.

### Fixed
- **Windows PE Version & Icon Resource Embedding**: Made `build.rs` fail fast and fixed GNU `windres` resource compilation when workspace paths contain spaces so PE `VS_VERSION_INFO` (`FileVersion` / `ProductVersion`) and app icons are always embedded.

## [2.1.2] - 2026-12-17

### Added
- **Actionable Empty States**: Added one-click recovery buttons for empty search results (*Clear search*) and empty pinned views (*History*).

### Changed
- **Fluent 2 Overlay Polish & Focus-Visible Search**: Refined title bar and bottom navigation bar (`Favorites` / `History` / `Settings`), added Stage-2 focus-visible border feedback on the search box, and completed `Pressed`/`Disabled` button states while preserving `tiny-skia` zero-shadow safety.
- **Hover-Revealed Row Actions**: Decoupled `hovered_index` from `selected_index` with zero-reflow slot reservation — action buttons (`Pin` + `More`) now appear only on mouse hover while pinned items keep a quiet persistent pin indicator.
- **Dev Launch Script**: Updated `run-klip.ps1` to stop any running `klip.exe` process before overwriting `dist-bin/klip.exe`.

### Fixed
- **Title-Bar Close Button (`X`)**: Unified `CloseTopOverlay` with `EscapeAction` so clicking `X` on the main overlay always hides the window (even when a search query is present), while preserving single-layer modal dismissal for Context Menu, Quick Look, and Settings.
- **Thai-Safe Header Truncation & Shaping**: Replaced character-count slicing in Context Menu and Quick Look headers with grapheme-safe width truncation and ensured `Shaping::Advanced` + `line_height` on all Quick Look action buttons.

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
