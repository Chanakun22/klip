use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::futures::channel::{mpsc as futures_mpsc, oneshot};
use iced::futures::{SinkExt, StreamExt};
use iced::keyboard::{
    self,
    key::{Code as KeyCode, Named, Physical},
    Key, Modifiers,
};
use iced::widget::{
    button, column, container, horizontal_space, image as iced_image, mouse_area, pick_list,
    rich_text, row, scrollable, span, stack, text, text_input, toggler, tooltip, vertical_space,
};
use iced::{
    Alignment, Background, Border, Color, Element, Event, Font, Length, Padding, Subscription, Task,
    Theme,
};
use parking_lot::Mutex;
use raw_window_handle::RawWindowHandle;
use unicode_segmentation::UnicodeSegmentation;
use windows::Win32::Foundation::HWND;

use crate::i18n::{self, Lang};
use crate::model::{
    AppSettings, ClipItem, ClipKind, PerfMetrics, ProcessTreeMemory, SearchQuery,
};
use crate::storage::Storage;
use crate::transforms::apply_transform;
use crate::ui_icons::{self, icon};
use crate::ui_theme::{self, Palette};
use crate::updater::{self, ReleaseInfo};
use crate::win32_overlay::OverlayKey;
use crate::{
    apply_apple_window_effects, position_window_for_settings, win32_clipboard, win32_hotkey,
    win32_overlay, win32_telemetry, MainWinCmd, SharedRuntime, TrayHandles,
};

const MAX_IMAGE_CACHE: usize = 64;
const ROW_HEIGHT: f32 = 52.0;
const ROW_LIST_SPACING: f32 = 2.0;
/// Height of the quiet hairline divider container between pinned and unpinned items.
/// With `ROW_LIST_SPACING` (2px) above and below inside `column(rows)`, the visible gap
/// between the bottom of the last pinned row and top of the first unpinned row is 15px
/// (7px air + 1px hairline + 7px air).
const PINNED_DIVIDER_HEIGHT: f32 = 11.0;
const PINNED_DIVIDER_EXTRA_Y: f32 = PINNED_DIVIDER_HEIGHT + ROW_LIST_SPACING;
const ROW_RIGHT_SLOT_WIDTH: f32 = 56.0;
/// Available horizontal width (px) for the single-line title inside the 384px overlay:
/// 384 - 2 (shell border) - 16 (list L/R pad 8+8) - 20 (card L/R pad 10+10) - 2 (card border)
/// - 34 (left tile) - 10 (badge gap) - 6 (right gap) - 56 (right slot) = 238px (6px scrollbar margin -> 232px).
pub const ROW_TITLE_MAX_PX: f32 = 232.0;
/// Uniform 34px left anchor for both icon tiles and image thumbnails.
pub const ROW_IMAGE_TITLE_MAX_PX: f32 = 232.0;
const UNDO_WINDOW_SECS: u64 = 5;
const TOAST_DURATION_MS: u64 = 2200;
const COMMIT_FLASH_MS: u64 = 650;
const FOOTER_HEIGHT: f32 = 30.0;
const CLEAR_CONFIRM_SECS: u64 = 4;
const HOVER_GUARD_MS: u64 = 240;
const PASTE_SESSION_IDLE_TTL_SECS: u64 = 60;

static EXTERNAL_COPY_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub const UI_FONT_FAMILY: &str = "IBM Plex Sans Thai";
pub const UI_FONT_REGULAR_BYTES: &[u8] = include_bytes!("../fonts/IBMPlexSansThai-Regular.ttf");
pub const UI_FONT_BOLD_BYTES: &[u8] = include_bytes!("../fonts/IBMPlexSansThai-Bold.ttf");

const UI_FONT: Font = Font::with_name(UI_FONT_FAMILY);
const UI_FONT_SEMIBOLD: Font = Font {
    family: iced::font::Family::Name(UI_FONT_FAMILY),
    weight: iced::font::Weight::Bold,
    ..Font::DEFAULT
};
const MONO_FONT: Font = Font::with_name("Cascadia Mono");
const EXCLUDED_TOKEN_MAX_ROW_PX: f32 = 312.0;
const EXCLUDED_INPUT_MAX_CHARS: usize = 36;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontSizeChoice {
    Small,
    Medium,
    Large,
}

impl FontSizeChoice {
    pub const ALL: &'static [Self] = &[Self::Small, Self::Medium, Self::Large];

    pub fn from_str(s: &str) -> Self {
        match s {
            "small" => Self::Small,
            "large" => Self::Large,
            _ => Self::Medium,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }

    pub fn scale(self) -> f32 {
        match self {
            Self::Small => 0.92,
            Self::Medium => 1.0,
            Self::Large => 1.10,
        }
    }

    fn label(self, lang: Lang) -> &'static str {
        let s = lang.strings();
        match self {
            Self::Small => s.font_small,
            Self::Medium => s.font_medium,
            Self::Large => s.font_large,
        }
    }
}

/// Semantic typographic ramp + proportional row geometry coupled to `FontSizeChoice`.
#[derive(Debug, Clone, Copy)]
pub struct TypeScale {
    pub factor: f32,
    pub micro: f32,
    pub caption: f32,
    pub label: f32,
    pub body: f32,
    pub code: f32,
    pub heading: f32,
    pub line_height: f32,
    pub row_height: f32,
}

impl TypeScale {
    pub fn from_choice(choice: FontSizeChoice) -> Self {
        let f = choice.scale();
        Self {
            factor: f,
            micro: ((11.0 * f * 10.0).round() / 10.0).max(11.0),
            caption: (11.8 * f * 10.0).round() / 10.0,
            label: (12.8 * f * 10.0).round() / 10.0,
            body: (13.8 * f * 10.0).round() / 10.0,
            code: (12.8 * f * 10.0).round() / 10.0,
            heading: (15.5 * f * 10.0).round() / 10.0,
            line_height: 1.32,
            row_height: (ROW_HEIGHT * f).round(),
        }
    }

    pub fn for_setting(s: &str) -> Self {
        Self::from_choice(FontSizeChoice::from_str(s))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguageChoice {
    System,
    Thai,
    English,
}

impl LanguageChoice {
    pub const ALL: &'static [Self] = &[Self::System, Self::Thai, Self::English];

    pub fn from_str(s: &str) -> Self {
        match s {
            "th" => Self::Thai,
            "en" => Self::English,
            _ => Self::System,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Thai => "th",
            Self::English => "en",
        }
    }

    fn label(self, lang: Lang) -> &'static str {
        let s = lang.strings();
        match self {
            Self::System => s.lang_system,
            Self::Thai => s.lang_thai,
            Self::English => s.lang_english,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LocalizedOption<T: Copy + PartialEq> {
    value: T,
    label: &'static str,
}

impl<T: Copy + PartialEq> LocalizedOption<T> {
    fn new(value: T, label: &'static str) -> Self {
        Self { value, label }
    }
}

impl<T: Copy + PartialEq> std::fmt::Display for LocalizedOption<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label)
    }
}

/// Smart constructor enforcing `UI_FONT` + `text::Shaping::Advanced` so Thai/complex scripts
/// never regress to `.notdef` (tofu) glyphs when using `Segoe UI` with system font fallback.
#[allow(clippy::disallowed_methods)]
fn ui_text<'a>(content: impl text::IntoFragment<'a>) -> text::Text<'a> {
    iced::widget::text(content)
        .font(UI_FONT)
        .shaping(text::Shaping::Advanced)
}

/// Smart constructor enforcing `UI_FONT` + `text::Shaping::Advanced` on both the closed
/// pick-list button and its dropdown overlay menu.
#[allow(clippy::disallowed_methods)]
fn ui_pick_list<'a, T, L, V, M>(
    options: L,
    selected: Option<V>,
    on_selected: impl Fn(T) -> M + 'a,
) -> pick_list::PickList<'a, T, L, V, M>
where
    T: ToString + PartialEq + Clone + 'a,
    L: std::borrow::Borrow<[T]> + 'a,
    V: std::borrow::Borrow<T> + 'a,
    M: Clone,
{
    iced::widget::pick_list(options, selected, on_selected)
        .font(UI_FONT)
        .text_shaping(text::Shaping::Advanced)
}

#[derive(Debug, Clone)]
pub enum UiEvent {
    Shown,
    Hidden,
    ClipboardUpdated,
    PasteCompleted {
        id: i64,
        pasted: bool,
        uipi_blocked: bool,
        error_message: Option<String>,
    },
    SettingsChanged(AppSettings),
    OpenSettings,
    WheelDelta(f32, f32),
    OverlayKey(OverlayKey),
    UpdateAvailable(ReleaseInfo),
    UpdateCheckDone(Result<Option<ReleaseInfo>, String>),
    UpdateInstallFailed(String),
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum UpdateState {
    Idle,
    Checking,
    Available(ReleaseInfo),
    Installing(ReleaseInfo),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterId {
    All,
    Pinned,
    Kind(ClipKind),
}

#[cfg(test)]
const PRIMARY_FILTERS: &[(FilterId, &str)] = &[
    (FilterId::All, "ทั้งหมด"),
    (FilterId::Pinned, "ปักหมุด"),
    (FilterId::Kind(ClipKind::Text), "ข้อความ"),
    (FilterId::Kind(ClipKind::Image), "รูปภาพ"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindFilterChoice {
    All,
    Text,
    Image,
    Code,
    Link,
    Color,
    File,
}

impl KindFilterChoice {
    const ALL: &'static [Self] = &[
        Self::All,
        Self::Text,
        Self::Image,
        Self::Code,
        Self::Link,
        Self::Color,
        Self::File,
    ];

    fn from_filter(f: FilterId) -> Self {
        match f {
            FilterId::Kind(ClipKind::Text) => Self::Text,
            FilterId::Kind(ClipKind::Image) => Self::Image,
            FilterId::Kind(ClipKind::Code) => Self::Code,
            FilterId::Kind(ClipKind::Link) => Self::Link,
            FilterId::Kind(ClipKind::Color) => Self::Color,
            FilterId::Kind(ClipKind::File) => Self::File,
            FilterId::All | FilterId::Pinned => Self::All,
        }
    }

    fn into_filter(self) -> FilterId {
        match self {
            Self::All => FilterId::All,
            Self::Text => FilterId::Kind(ClipKind::Text),
            Self::Image => FilterId::Kind(ClipKind::Image),
            Self::Code => FilterId::Kind(ClipKind::Code),
            Self::Link => FilterId::Kind(ClipKind::Link),
            Self::Color => FilterId::Kind(ClipKind::Color),
            Self::File => FilterId::Kind(ClipKind::File),
        }
    }

    fn label(self, lang: Lang) -> &'static str {
        let s = lang.strings();
        match self {
            Self::All => s.filter_type_all,
            Self::Text => s.filter_text,
            Self::Image => s.filter_image,
            Self::Code => s.kind_code,
            Self::Link => s.kind_link,
            Self::Color => s.kind_color,
            Self::File => s.kind_file,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Appearance,
    Privacy,
    Data,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecondaryKindChoice {
    Code,
    Link,
    Color,
    File,
}

#[allow(dead_code)]
impl SecondaryKindChoice {
    const ALL: &'static [Self] = &[Self::Code, Self::Link, Self::Color, Self::File];

    fn from_filter(f: FilterId) -> Option<Self> {
        match f {
            FilterId::Kind(ClipKind::Code) => Some(Self::Code),
            FilterId::Kind(ClipKind::Link) => Some(Self::Link),
            FilterId::Kind(ClipKind::Color) => Some(Self::Color),
            FilterId::Kind(ClipKind::File) => Some(Self::File),
            _ => None,
        }
    }

    fn into_filter(self) -> FilterId {
        match self {
            Self::Code => FilterId::Kind(ClipKind::Code),
            Self::Link => FilterId::Kind(ClipKind::Link),
            Self::Color => FilterId::Kind(ClipKind::Color),
            Self::File => FilterId::Kind(ClipKind::File),
        }
    }

    fn label(self, lang: Lang) -> &'static str {
        let s = lang.strings();
        match self {
            Self::Code => s.kind_code,
            Self::Link => s.kind_link,
            Self::Color => s.kind_color,
            Self::File => s.kind_file,
        }
    }
}

impl std::fmt::Display for SecondaryKindChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Code => "โค้ด",
            Self::Link => "ลิงก์",
            Self::Color => "สี",
            Self::File => "ไฟล์",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeChoice {
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    const ALL: &'static [ThemeChoice] = &[
        ThemeChoice::System,
        ThemeChoice::Light,
        ThemeChoice::Dark,
    ];
    fn from_str(s: &str) -> Self {
        match s {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    fn label(self, lang: Lang) -> &'static str {
        let s = lang.strings();
        match self {
            Self::System => s.theme_system,
            Self::Light => s.theme_light,
            Self::Dark => s.theme_dark,
        }
    }
}

impl std::fmt::Display for ThemeChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::System => "ตามระบบ Windows",
            Self::Light => "สว่าง (Daylight)",
            Self::Dark => "มืด (Carbon)",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PosModeChoice {
    Fixed,
    Cursor,
    Free,
}

impl PosModeChoice {
    const ALL: &'static [PosModeChoice] = &[
        PosModeChoice::Fixed,
        PosModeChoice::Cursor,
        PosModeChoice::Free,
    ];
    fn from_str(s: &str) -> Self {
        match s {
            "free" => Self::Free,
            "cursor" => Self::Cursor,
            _ => Self::Fixed,
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Cursor => "cursor",
            Self::Free => "free",
        }
    }

    fn label(self, lang: Lang) -> &'static str {
        let s = lang.strings();
        match self {
            Self::Fixed => s.pos_fixed,
            Self::Cursor => s.pos_cursor,
            Self::Free => s.pos_free,
        }
    }
}

impl std::fmt::Display for PosModeChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Fixed => "ล็อกตำแหน่ง (Fixed)",
            Self::Cursor => "ใกล้เมาส์ (Cursor)",
            Self::Free => "เคลื่อนย้ายอิสระ (Free)",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorChoice {
    BottomRight,
    TopRight,
    BottomLeft,
    TopLeft,
    Center,
}

impl AnchorChoice {
    const ALL: &'static [AnchorChoice] = &[
        Self::BottomRight,
        Self::TopRight,
        Self::BottomLeft,
        Self::TopLeft,
        Self::Center,
    ];
    fn from_str(s: &str) -> Self {
        match s {
            "top_right" => Self::TopRight,
            "bottom_left" => Self::BottomLeft,
            "top_left" => Self::TopLeft,
            "center" => Self::Center,
            _ => Self::BottomRight,
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Self::BottomRight => "bottom_right",
            Self::TopRight => "top_right",
            Self::BottomLeft => "bottom_left",
            Self::TopLeft => "top_left",
            Self::Center => "center",
        }
    }

    fn label(self, lang: Lang) -> &'static str {
        let s = lang.strings();
        match self {
            Self::BottomRight => s.anchor_bottom_right,
            Self::TopRight => s.anchor_top_right,
            Self::BottomLeft => s.anchor_bottom_left,
            Self::TopLeft => s.anchor_top_left,
            Self::Center => s.anchor_center,
        }
    }
}

impl std::fmt::Display for AnchorChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::BottomRight => "มุมขวาล่าง",
            Self::TopRight => "มุมขวาบน",
            Self::BottomLeft => "มุมซ้ายล่าง",
            Self::TopLeft => "มุมซ้ายบน",
            Self::Center => "กลางจอ",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionChoice {
    Hours24,
    Days7,
    Days30,
    Never,
}

impl RetentionChoice {
    const ALL: &'static [RetentionChoice] = &[
        Self::Hours24,
        Self::Days7,
        Self::Days30,
        Self::Never,
    ];
    fn from_hours(h: u32) -> Self {
        match h {
            168 => Self::Days7,
            720 => Self::Days30,
            0 => Self::Never,
            _ => Self::Hours24,
        }
    }
    fn hours(self) -> u32 {
        match self {
            Self::Hours24 => 24,
            Self::Days7 => 168,
            Self::Days30 => 720,
            Self::Never => 0,
        }
    }

    fn label(self, lang: Lang) -> &'static str {
        let s = lang.strings();
        match self {
            Self::Hours24 => s.retention_24h,
            Self::Days7 => s.retention_7d,
            Self::Days30 => s.retention_30d,
            Self::Never => s.retention_never,
        }
    }
}

impl std::fmt::Display for RetentionChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Hours24 => "24 ชั่วโมง",
            Self::Days7 => "7 วัน",
            Self::Days30 => "30 วัน",
            Self::Never => "ไม่หมดอายุ",
        })
    }
}

/// Pure modal escape stack decision (unit-tested independently of Win32 / iced).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeAction {
    CloseContextMenu,
    CloseQuickLook,
    CloseSettings,
    ClearQuery,
    HideOverlay,
}

pub fn resolve_escape_action(
    context_menu_open: bool,
    quicklook_open: bool,
    settings_open: bool,
    has_query: bool,
) -> EscapeAction {
    if context_menu_open {
        EscapeAction::CloseContextMenu
    } else if quicklook_open {
        EscapeAction::CloseQuickLook
    } else if settings_open {
        EscapeAction::CloseSettings
    } else if has_query {
        EscapeAction::ClearQuery
    } else {
        EscapeAction::HideOverlay
    }
}

/// Pure hover-guard predicate: prevents stationary pointer from hijacking selection
/// during keyboard navigation, scrolling, list reordering, or open modals.
pub fn should_accept_hover(
    now: Instant,
    ignore_until: Option<Instant>,
    any_overlay_open: bool,
) -> bool {
    if any_overlay_open {
        return false;
    }
    !ignore_until.is_some_and(|until| now < until)
}

fn resolve_space_quicklook_target(
    hovered_index: Option<usize>,
    item_count: usize,
) -> Option<usize> {
    hovered_index.filter(|&idx| idx < item_count)
}

fn next_hover_on_enter(idx: usize, item_count: usize, overlay_open: bool) -> Option<usize> {
    if overlay_open || idx >= item_count {
        None
    } else {
        Some(idx)
    }
}

fn next_hover_on_exit(current: Option<usize>, idx: usize) -> Option<usize> {
    if current == Some(idx) {
        None
    } else {
        current
    }
}

pub fn should_stay_open_after_paste(keep_open_pinned: bool, keep_open_after_paste: bool) -> bool {
    keep_open_pinned || keep_open_after_paste
}

pub fn should_demote_after_paste(stay_open: bool, was_active: bool) -> bool {
    stay_open && was_active
}

/// Returns `true` when the user may drag Klip by the header surface.
/// Enabled only in `"cursor"` (Near Mouse) and `"free"` (Free Move) modes;
/// `"fixed"` (and unknown values) keep the window locked to its anchor.
pub fn is_header_draggable(window_position_mode: &str) -> bool {
    matches!(window_position_mode, "cursor" | "free")
}

/// Returns `true` when a completed window drag should persist `saved_window_pos`.
/// Only `"free"` mode persists dragged coordinates; `"cursor"` dragging is ephemeral
/// for the current open session, and `"fixed"` never persists dragged positions.
pub fn should_persist_drag_pos(window_position_mode: &str) -> bool {
    window_position_mode == "free"
}

/// Pure policy deciding when ephemeral `session_pasted` badges should clear:
/// - immediately on a genuine external clipboard copy (`external_copy_occurred`)
/// - or after `PASTE_SESSION_IDLE_TTL_SECS` of inactivity while the overlay is hidden.
pub fn should_reset_paste_session(
    has_session: bool,
    external_copy_occurred: bool,
    hidden_at: Option<Instant>,
    now: Instant,
) -> bool {
    if !has_session {
        return false;
    }
    if external_copy_occurred {
        return true;
    }
    hidden_at.is_some_and(|t| {
        now.saturating_duration_since(t) >= Duration::from_secs(PASTE_SESSION_IDLE_TTL_SECS)
    })
}

struct PasteJob {
    id: i64,
    use_plain: bool,
    transform: Option<&'static str>,
    target_hwnd: isize,
    was_active: bool,
}

fn spawn_paste_worker(
    storage: Arc<Storage>,
    ui_tx: futures_mpsc::UnboundedSender<UiEvent>,
) -> std::sync::mpsc::Sender<PasteJob> {
    let (tx, rx) = std::sync::mpsc::channel::<PasteJob>();
    let _ = std::thread::Builder::new()
        .name("klip-paste-worker".into())
        .spawn(move || {
            while let Ok(job) = rx.recv() {
                let ev = execute_paste_job(&storage, &job);
                let _ = ui_tx.unbounded_send(ev);
            }
        });
    tx
}

fn execute_paste_job(storage: &Storage, job: &PasteJob) -> UiEvent {
    let item = match storage.get_by_id(job.id) {
        Ok(Some(item)) => item,
        Ok(None) => {
            return UiEvent::PasteCompleted {
                id: job.id,
                pasted: false,
                uipi_blocked: false,
                error_message: Some("Item not found".to_string()),
            };
        }
        Err(e) => {
            return UiEvent::PasteCompleted {
                id: job.id,
                pasted: false,
                uipi_blocked: false,
                error_message: Some(e),
            };
        }
    };

    let write_res = if let Some(transform) = job.transform {
        let Some(text) = item.text_content.as_deref() else {
            return UiEvent::PasteCompleted {
                id: job.id,
                pasted: false,
                uipi_blocked: false,
                error_message: Some("No text content to transform".to_string()),
            };
        };
        match apply_transform(text, transform) {
            Ok(transformed) => {
                win32_clipboard::write_clip_to_clipboard(&item, true, Some(&transformed))
            }
            Err(e) => {
                return UiEvent::PasteCompleted {
                    id: job.id,
                    pasted: false,
                    uipi_blocked: false,
                    error_message: Some(e),
                };
            }
        }
    } else {
        win32_clipboard::write_clip_to_clipboard(&item, job.use_plain, None)
    };

    if let Err(e) = write_res {
        return UiEvent::PasteCompleted {
            id: job.id,
            pasted: false,
            uipi_blocked: false,
            error_message: Some(e),
        };
    }

    let res = win32_clipboard::focus_and_send_paste(job.target_hwnd, job.was_active);
    if res.pasted && !res.uipi_blocked {
        let _ = storage.mark_pasted(job.id);
    }
    UiEvent::PasteCompleted {
        id: job.id,
        pasted: res.pasted,
        uipi_blocked: res.uipi_blocked,
        error_message: res.message,
    }
}

/// Prevents `Space` Quick Look invocation in Stage-2 from injecting a leading space into search.
pub fn should_ignore_query_space(
    prev_query: &str,
    next_query: &str,
    quicklook_open: bool,
) -> bool {
    quicklook_open || (prev_query.is_empty() && next_query == " ")
}

/// Parses comma/semicolon/newline-separated app names and merges them into `existing`,
/// preserving order and deduplicating case-insensitively.
pub fn parse_and_merge_excluded_apps(existing: &[String], raw: &str) -> Vec<String> {
    let mut out = existing.to_vec();
    for part in raw.split([',', ';', '\n', '\r']) {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !out.iter().any(|e| e.eq_ignore_ascii_case(trimmed)) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn truncate_token_label(label: &str, max_chars: usize) -> String {
    let count = label.chars().count();
    if count <= max_chars {
        label.to_string()
    } else {
        let mut s: String = label.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

/// Packs excluded-app tokens into rows that never exceed `max_row_px` inside the Settings card,
/// avoiding horizontal overflow in `iced_tiny_skia`.
pub fn pack_tokens_into_rows(tokens: &[String], max_row_px: f32) -> Vec<Vec<(usize, String)>> {
    const PILL_CHROME_PX: f32 = 34.0;
    const CHAR_WIDTH_PX: f32 = 7.2;
    const GAP_PX: f32 = 6.0;
    const MAX_LABEL_CHARS: usize = 22;

    let mut rows: Vec<Vec<(usize, String)>> = Vec::new();
    let mut cur_row: Vec<(usize, String)> = Vec::new();
    let mut cur_width: f32 = 0.0;

    for (idx, token) in tokens.iter().enumerate() {
        let label = truncate_token_label(token, MAX_LABEL_CHARS);
        let pill_w = (label.chars().count() as f32 * CHAR_WIDTH_PX + PILL_CHROME_PX).min(max_row_px);
        let needed = if cur_row.is_empty() {
            pill_w
        } else {
            GAP_PX + pill_w
        };
        if !cur_row.is_empty() && cur_width + needed > max_row_px {
            rows.push(cur_row);
            cur_row = Vec::new();
            cur_width = 0.0;
        }
        cur_width += if cur_row.is_empty() {
            pill_w
        } else {
            GAP_PX + pill_w
        };
        cur_row.push((idx, label));
    }
    if !cur_row.is_empty() {
        rows.push(cur_row);
    }
    rows
}

/// Pure footer slot arbitration (Zero-Layout-Shift unified status & quasimode bar).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FooterSlot {
    Undo,
    Toast,
    PasteSession,
    ShiftPlain,
    CtrlQuick,
    Paused,
    Default,
}

pub fn resolve_footer_slot(
    has_undo: bool,
    has_toast: bool,
    has_paste_session: bool,
    paused: bool,
    shift_held: bool,
    ctrl_held: bool,
) -> FooterSlot {
    if has_undo {
        FooterSlot::Undo
    } else if has_toast {
        FooterSlot::Toast
    } else if has_paste_session {
        FooterSlot::PasteSession
    } else if shift_held {
        FooterSlot::ShiftPlain
    } else if ctrl_held {
        FooterSlot::CtrlQuick
    } else if paused {
        FooterSlot::Paused
    } else {
        FooterSlot::Default
    }
}

/// Pure 1Hz discrete countdown step for `PendingUndo` (returns `None` when expired).
pub fn tick_undo_remaining(remaining_secs: u8) -> Option<u8> {
    remaining_secs.checked_sub(1).filter(|&r| r > 0)
}

/// Pure sequence guard preventing stale commit-flash timers from clearing newer flashes.
pub fn should_clear_commit_flash(current: Option<(u64, i64)>, seq: u64) -> bool {
    current.is_some_and(|(cur_seq, _)| cur_seq == seq)
}

#[derive(Debug, Clone)]
struct PendingUndo {
    seq: u64,
    remaining_secs: u8,
    item: ClipItem,
}

#[derive(Debug, Clone)]
pub enum Message {
    WindowReady(iced::window::Id, isize),
    BackendEvent(UiEvent),
    IcedEvent(Event),
    QueryChanged(String),
    ClearQuery,
    ActivateSearch,
    SelectFilter(FilterId),
    SelectKindFilter(KindFilterChoice),
    SelectSecondaryKind(SecondaryKindChoice),
    ToggleOverflowMenu,
    CloseOverflowMenu,
    SelectSettingsTab(SettingsTab),
    HoverRow(usize),
    HoverExit(usize),
    PasteClip(i64, bool),
    TransformPaste(i64, &'static str),
    CopyOnly(i64, bool),
    TogglePin(i64),
    DeleteClip(i64),
    UndoDelete,
    TickUndo(u64),
    ExpireUndo(u64),
    ClearCommitFlash(u64),
    OpenContextMenu(i64),
    CloseContextMenu,
    MenuHintEnter(&'static str),
    MenuHintExit(&'static str),
    OpenQuickLook(i64),
    ToggleQuickLookSelected,
    CloseTopOverlay,
    OpenSettings,
    TogglePause,
    ToggleKeepOpen,
    ClearPasteSession,
    UnmarkPasted(i64),
    StartDrag,
    // Settings draft mutations
    SetPausedDraft(bool),
    SetLaunchAtStartup(bool),
    SetInterceptWinV(bool),
    SetPastePlainDefault(bool),
    SetKeepOpenAfterPaste(bool),
    SetShowInTaskbar(bool),
    SetTheme(ThemeChoice),
    SetLanguage(LanguageChoice),
    SetFontSize(FontSizeChoice),
    SetPosMode(PosModeChoice),
    SetAnchor(AnchorChoice),
    SetRetention(RetentionChoice),
    SetMaxHistory(String),
    ExcludedInputChanged(String),
    AddExcludedApp,
    RemoveExcludedApp(usize),
    ResetWindowPos,
    ClickClearUnpinned,
    ResetClearConfirm(u64),
    RefreshMemory,
    SaveSettings,
    CheckForUpdates,
    InstallUpdate,
    ImageDecoded(u64, String, Option<iced_image::Handle>),
    ClearToast(u64),
    Noop,
}

pub struct BootContext {
    pub rt: Arc<SharedRuntime>,
    pub ui_tx: futures_mpsc::UnboundedSender<UiEvent>,
    pub ui_rx: Arc<Mutex<Option<futures_mpsc::UnboundedReceiver<UiEvent>>>>,
    pub is_autostart: bool,
}

pub struct KlipIced {
    rt: Arc<SharedRuntime>,
    ui_tx: futures_mpsc::UnboundedSender<UiEvent>,
    ui_rx: Arc<Mutex<Option<futures_mpsc::UnboundedReceiver<UiEvent>>>>,
    is_autostart: bool,
    window_id: Option<iced::window::Id>,
    hwnd: isize,
    tray: Option<TrayHandles>,

    // Search & list
    query: String,
    active_filter: FilterId,
    items: Vec<ClipItem>,
    total_count: usize,
    search_ms: f64,
    selected_index: usize,
    hovered_index: Option<usize>,
    ignore_hover_until: Option<Instant>,
    modifiers: Modifiers,
    search_input_id: text_input::Id,
    list_scroll_id: scrollable::Id,
    quicklook_scroll_id: scrollable::Id,
    settings_scroll_id: scrollable::Id,
    error: Option<String>,

    // Settings, overlays & undo
    settings: AppSettings,
    settings_open: bool,
    settings_tab: SettingsTab,
    settings_draft: AppSettings,
    overflow_menu_open: bool,
    max_history_text: String,
    excluded_input: String,
    confirm_clear_until: Option<Instant>,
    confirm_clear_seq: u64,
    metrics: Option<PerfMetrics>,
    proc_mem: Option<ProcessTreeMemory>,
    quicklook_item: Option<ClipItem>,
    context_menu_item: Option<ClipItem>,
    hovered_menu_hint: Option<&'static str>,
    pending_undo: Option<PendingUndo>,
    undo_seq: u64,
    session_pasted: HashSet<i64>,
    last_pasted_id: Option<i64>,
    session_copy_gen: u64,
    session_hidden_at: Option<Instant>,
    keep_open: bool,
    paste_tx: std::sync::mpsc::Sender<PasteJob>,

    // Theme, typography, language, toast & image cache
    palette: Palette,
    lang: Lang,
    type_scale: TypeScale,
    toast: Option<(u64, String)>,
    toast_seq: u64,
    committed_row: Option<(u64, i64)>,
    commit_flash_seq: u64,
    image_cache: HashMap<String, iced_image::Handle>,
    image_lru: VecDeque<String>,
    image_pending: HashSet<String>,
    image_failed: HashSet<String>,
    image_cache_gen: u64,
    update_state: UpdateState,
}

/// Non-blocking one-shot delay task (never blocks the iced async executor thread).
fn sleep_task<M: Send + 'static>(dur: Duration, msg: M) -> Task<M> {
    Task::perform(
        async move {
            let (tx, rx) = oneshot::channel::<()>();
            std::thread::spawn(move || {
                std::thread::sleep(dur);
                let _ = tx.send(());
            });
            let _ = rx.await;
            msg
        },
        std::convert::identity,
    )
}

impl KlipIced {
    pub fn boot(boot: BootContext) -> (Self, Task<Message>) {
        let settings = boot.rt.settings.read().clone();
        let palette = Palette::for_theme(&settings.theme);
        let lang = i18n::resolve_lang(&settings.language);
        let type_scale = TypeScale::for_setting(&settings.font_size);
        let max_history_text = settings.max_history_items.to_string();
        let paste_tx = spawn_paste_worker(boot.rt.storage.clone(), boot.ui_tx.clone());

        let mut app = Self {
            rt: boot.rt,
            ui_tx: boot.ui_tx,
            ui_rx: boot.ui_rx,
            is_autostart: boot.is_autostart,
            window_id: None,
            hwnd: 0,
            tray: None,
            query: String::new(),
            active_filter: FilterId::All,
            items: Vec::new(),
            total_count: 0,
            search_ms: 0.0,
            selected_index: 0,
            hovered_index: None,
            ignore_hover_until: None,
            modifiers: Modifiers::empty(),
            search_input_id: text_input::Id::new("klip-search-input"),
            list_scroll_id: scrollable::Id::new("klip-list-scroll"),
            quicklook_scroll_id: scrollable::Id::new("klip-quicklook-scroll"),
            settings_scroll_id: scrollable::Id::new("klip-settings-scroll"),
            error: None,
            settings_draft: settings.clone(),
            settings,
            settings_open: false,
            settings_tab: SettingsTab::General,
            overflow_menu_open: false,
            max_history_text,
            excluded_input: String::new(),
            confirm_clear_until: None,
            confirm_clear_seq: 0,
            metrics: None,
            proc_mem: None,
            quicklook_item: None,
            context_menu_item: None,
            hovered_menu_hint: None,
            pending_undo: None,
            undo_seq: 0,
            session_pasted: HashSet::new(),
            last_pasted_id: None,
            session_copy_gen: EXTERNAL_COPY_GEN.load(std::sync::atomic::Ordering::Relaxed),
            session_hidden_at: None,
            keep_open: false,
            paste_tx,
            palette,
            lang,
            type_scale,
            toast: None,
            toast_seq: 0,
            committed_row: None,
            commit_flash_seq: 0,
            image_cache: HashMap::new(),
            image_lru: VecDeque::new(),
            image_pending: HashSet::new(),
            image_failed: HashSet::new(),
            image_cache_gen: 0,
            update_state: UpdateState::Idle,
        };

        let img_task = app.refresh_list(None);
        app.refresh_metrics();

        let init_win_task = iced::window::get_latest().and_then(|id| {
            iced::window::run_with_handle(id, move |handle| {
                let raw_hwnd = match handle.as_raw() {
                    RawWindowHandle::Win32(h) => h.hwnd.get(),
                    _ => 0,
                };
                Message::WindowReady(id, raw_hwnd)
            })
        });

        (app, Task::batch([init_win_task, img_task]))
    }

    pub fn title(&self) -> String {
        String::new()
    }

    pub fn theme(&self) -> Theme {
        if self.palette.dark {
            Theme::Dark
        } else {
            Theme::Light
        }
    }

    pub fn style(&self, _theme: &Theme) -> iced::daemon::Appearance {
        iced::daemon::Appearance {
            background_color: Color::TRANSPARENT,
            text_color: self.palette.text_primary,
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let rx_arc = self.ui_rx.clone();
        let backend_sub = Subscription::run_with_id(
            "klip-backend-events",
            iced::stream::channel(64, move |mut output| async move {
                let rx_opt = rx_arc.lock().take();
                if let Some(mut rx) = rx_opt {
                    while let Some(ev) = rx.next().await {
                        if output.send(Message::BackendEvent(ev)).await.is_err() {
                            break;
                        }
                    }
                }
                std::future::pending::<()>().await;
            }),
        );

        Subscription::batch([iced::event::listen().map(Message::IcedEvent), backend_sub])
    }

    fn arm_hover_guard(&mut self, ms: u64) {
        self.hovered_index = None;
        self.ignore_hover_until = Some(Instant::now() + Duration::from_millis(ms));
    }

    fn any_overlay_open(&self) -> bool {
        self.overflow_menu_open
            || self.context_menu_item.is_some()
            || self.quicklook_item.is_some()
            || self.settings_open
    }

    fn clear_paste_session_state(&mut self) {
        self.session_pasted.clear();
        self.last_pasted_id = None;
        self.session_hidden_at = None;
        self.session_copy_gen = EXTERNAL_COPY_GEN.load(std::sync::atomic::Ordering::Relaxed);
    }

    fn sync_space_quicklook_armed(&self) {
        let armed = self.hovered_index.is_some()
            || self.quicklook_item.is_some()
            || self.context_menu_item.is_some();
        win32_overlay::set_space_quicklook_armed(armed);
    }

    fn finalize_pending_undo(&mut self) {
        if let Some(prev) = self.pending_undo.take() {
            self.rt.storage.finalize_deleted_blobs(
                prev.item.blob_path.as_deref(),
                prev.item.thumb_path.as_deref(),
            );
        }
    }

    fn set_toast(&mut self, msg: impl Into<String>) -> Task<Message> {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.toast = Some((seq, msg.into()));
        sleep_task(Duration::from_millis(TOAST_DURATION_MS), Message::ClearToast(seq))
    }

    /// Brief 0-FPS one-shot inline confirmation flash on the exact row acted upon (Locus of Attention).
    fn trigger_commit_flash(&mut self, id: i64) -> Task<Message> {
        self.commit_flash_seq = self.commit_flash_seq.wrapping_add(1);
        let seq = self.commit_flash_seq;
        self.committed_row = Some((seq, id));
        sleep_task(
            Duration::from_millis(COMMIT_FLASH_MS),
            Message::ClearCommitFlash(seq),
        )
    }

    fn request_image(&mut self, path: &str, max_dim: u32) -> Task<Message> {
        let key = format!("{max_dim}:{path}");
        if self.image_cache.contains_key(&key)
            || self.image_pending.contains(&key)
            || self.image_failed.contains(&key)
        {
            return Task::none();
        }
        self.image_pending.insert(key.clone());
        let gen = self.image_cache_gen;
        let p = path.to_string();
        Task::perform(
            async move {
                let handle = decode_image_handle(&p, max_dim);
                (key, handle)
            },
            move |(k, h)| Message::ImageDecoded(gen, k, h),
        )
    }

    fn clear_image_cache(&mut self) {
        self.image_cache_gen = self.image_cache_gen.wrapping_add(1);
        self.image_cache.clear();
        self.image_lru.clear();
        self.image_pending.clear();
        self.image_failed.clear();
    }

    fn scroll_selected_into_view(&self) -> Task<Message> {
        let y = compute_scroll_offset(&self.items, self.selected_index, self.type_scale);
        scrollable::scroll_to(
            self.list_scroll_id.clone(),
            scrollable::AbsoluteOffset { x: 0.0, y },
        )
    }

    fn refresh_list(&mut self, anchor_clip_id: Option<i64>) -> Task<Message> {
        let q = SearchQuery {
            query: self.query.clone(),
            kind: match self.active_filter {
                FilterId::Kind(k) => Some(k),
                _ => None,
            },
            pinned_only: self.active_filter == FilterId::Pinned,
            collection: None,
            limit: 160,
        };
        match self.rt.storage.search(&q) {
            Ok(resp) => {
                self.error = None;
                self.search_ms = resp.search_ms;
                *self.rt.last_search_ms.lock() = resp.search_ms;
                self.total_count = resp.total_count;
                self.items = resp.items;
                if self.items.is_empty() {
                    self.selected_index = 0;
                    self.hovered_index = None;
                } else if let Some(aid) = anchor_clip_id {
                    if let Some(pos) = self.items.iter().position(|c| c.id == aid) {
                        self.selected_index = pos;
                    } else {
                        self.selected_index = self.selected_index.min(self.items.len() - 1);
                    }
                } else {
                    self.selected_index = self.selected_index.min(self.items.len() - 1);
                }
                if self.hovered_index.is_some_and(|i| i >= self.items.len()) {
                    self.hovered_index = None;
                }

                // Queue thumbnail decodes for up to 48 image/file clips across the list
                // (filter BEFORE take so text clips at the top never starve image thumbnails below).
                let thumb_paths: Vec<String> = self
                    .items
                    .iter()
                    .filter_map(|item| {
                        if item.kind == ClipKind::Image {
                            item.thumb_path.as_deref().or(item.blob_path.as_deref())
                        } else if item.kind == ClipKind::File {
                            item.thumb_path.as_deref()
                        } else {
                            None
                        }
                        .map(str::to_string)
                    })
                    .take(48)
                    .collect();
                let mut tasks = Vec::with_capacity(thumb_paths.len());
                for path in thumb_paths {
                    tasks.push(self.request_image(&path, 96));
                }
                Task::batch(tasks)
            }
            Err(e) => {
                self.error = Some(e);
                Task::none()
            }
        }
    }

    fn refresh_metrics(&mut self) {
        if let Ok((total_items, pinned_items, blob_bytes)) = self.rt.storage.counts_and_blob_bytes()
        {
            let (win_v_hook_active, fallback_hotkey_active) = win32_hotkey::status();
            self.metrics = Some(PerfMetrics {
                last_hotkey_to_visible_ms: *self.rt.last_hotkey_ms.lock(),
                last_search_ms: *self.rt.last_search_ms.lock(),
                total_items,
                pinned_items,
                blob_bytes,
                win_v_hook_active,
                fallback_hotkey_active,
                capture_paused: self.settings.paused,
            });
        }
    }

    fn refresh_proc_mem(&mut self) {
        let mem = win32_telemetry::collect_process_tree_memory();
        let tip = win32_telemetry::format_tray_tooltip(&mem);
        if let Some(ref tray) = self.tray {
            tray.set_tooltip(tip);
        }
        self.proc_mem = Some(mem);
    }

    fn enqueue_paste(&mut self, id: i64, use_plain: bool, transform: Option<&'static str>) {
        let stay_open =
            should_stay_open_after_paste(self.keep_open, self.settings.keep_open_after_paste);
        let target_hwnd = if stay_open {
            let resolved =
                win32_overlay::resolve_paste_target_hwnd(win32_clipboard::get_foreground_hwnd());
            if resolved != 0 {
                resolved
            } else {
                *self.rt.last_foreground_hwnd.lock()
            }
        } else {
            *self.rt.last_foreground_hwnd.lock()
        };
        let was_active = win32_overlay::is_active_mode();

        self.context_menu_item = None;
        self.quicklook_item = None;
        if transform.is_none() {
            self.settings_open = false;
        }
        if stay_open {
            if target_hwnd != 0 {
                win32_overlay::set_last_target_hwnd(target_hwnd);
            }
            if should_demote_after_paste(stay_open, was_active) && self.hwnd != 0 {
                win32_overlay::demote_to_noactivate(HWND(self.hwnd as *mut _));
            }
        } else {
            if self.hwnd != 0 {
                win32_overlay::hide_overlay(HWND(self.hwnd as *mut _));
            }
            self.clear_image_cache();
        }

        let _ = self.paste_tx.send(PasteJob {
            id,
            use_plain,
            transform,
            target_hwnd,
            was_active,
        });
    }

    fn paste_clip(&mut self, id: i64, plain_only: bool) {
        let use_plain = plain_only || self.settings.paste_as_plain_default;
        self.enqueue_paste(id, use_plain, None);
    }

    fn transform_and_paste(&mut self, id: i64, transform: &'static str) {
        self.enqueue_paste(id, true, Some(transform));
    }

    fn prune_session_pasted_from_storage(&mut self) {
        let storage = self.rt.storage.clone();
        self.session_pasted.retain(|id| match storage.get_by_id(*id) {
            Ok(Some(c)) => c.updated_at <= c.last_pasted_at.unwrap_or(0),
            Ok(None) => false,
            Err(_) => true,
        });
        if self
            .last_pasted_id
            .is_some_and(|lid| !self.session_pasted.contains(&lid))
        {
            self.last_pasted_id = None;
        }
    }

    fn apply_and_save_settings(&mut self, next: AppSettings) {
        win32_hotkey::set_intercept_win_v(next.intercept_win_v);
        win32_telemetry::set_taskbar_anchor_visible(next.show_in_taskbar);
        if let Err(e) = win32_telemetry::set_autostart_enabled(next.launch_at_startup) {
            if let Some(data_dir) = self.rt.settings_path.parent() {
                crate::append_startup_log(data_dir, &format!("set_autostart_enabled failed: {e}"));
            }
        }
        self.rt.storage.set_retention_hours(next.retention_hours);

        if let Ok(raw) = serde_json::to_string_pretty(&next) {
            let _ = fs::write(&self.rt.settings_path, raw);
        }
        *self.rt.settings.write() = next.clone();
        self.lang = i18n::resolve_lang(&next.language);
        self.type_scale = TypeScale::for_setting(&next.font_size);
        if let Some(ref tray) = self.tray {
            tray.sync_labels(self.lang, next.paused);
        }

        if self.hwnd != 0 {
            let hwnd = HWND(self.hwnd as *mut _);
            apply_apple_window_effects(hwnd, &next.theme);
            if win32_overlay::is_visible() {
                position_window_for_settings(hwnd, &next);
            }
        }
        self.palette = Palette::for_theme(&next.theme);
        self.settings = next;
        self.refresh_metrics();
    }

    /// Unified keyboard command reducer shared by Stage-1 non-activating hook and Stage-2 iced events.
    fn apply_escape_action(&mut self, action: EscapeAction) -> Task<Message> {
        match action {
            EscapeAction::CloseContextMenu => {
                self.context_menu_item = None;
            }
            EscapeAction::CloseQuickLook => {
                self.quicklook_item = None;
            }
            EscapeAction::CloseSettings => {
                self.settings_open = false;
                self.confirm_clear_until = None;
                self.palette = Palette::for_theme(&self.settings.theme);
                self.lang = i18n::resolve_lang(&self.settings.language);
                self.type_scale = TypeScale::for_setting(&self.settings.font_size);
                if self.hwnd != 0 && self.query.is_empty() {
                    win32_overlay::demote_to_noactivate(HWND(self.hwnd as *mut _));
                }
                return self.refresh_list(None);
            }
            EscapeAction::ClearQuery => {
                self.query.clear();
                self.selected_index = 0;
                self.arm_hover_guard(160);
                return self.refresh_list(None);
            }
            EscapeAction::HideOverlay => {
                self.hovered_index = None;
                if self.hwnd != 0 {
                    win32_overlay::hide_overlay(HWND(self.hwnd as *mut _));
                    self.clear_image_cache();
                }
            }
        }
        Task::none()
    }

    fn handle_overlay_key(&mut self, key: OverlayKey) -> Task<Message> {
        if key == OverlayKey::Escape {
            if self.overflow_menu_open {
                self.overflow_menu_open = false;
                return Task::none();
            }
            let action = resolve_escape_action(
                self.context_menu_item.is_some(),
                self.quicklook_item.is_some(),
                self.settings_open,
                !self.query.is_empty(),
            );
            return self.apply_escape_action(action);
        }

        if self.settings_open {
            return Task::none();
        }

        // If the Context Action Menu is open, route action keys to that target item.
        if let Some(menu_item) = self.context_menu_item.clone() {
            match key {
                OverlayKey::Space => {
                    self.context_menu_item = None;
                    return self.update(Message::OpenQuickLook(menu_item.id));
                }
                OverlayKey::Enter { shift } => {
                    self.paste_clip(menu_item.id, shift);
                    return Task::none();
                }
                OverlayKey::Delete { .. } => {
                    self.context_menu_item = None;
                    return self.update(Message::DeleteClip(menu_item.id));
                }
                OverlayKey::CtrlP => {
                    self.context_menu_item = None;
                    return self.update(Message::TogglePin(menu_item.id));
                }
                OverlayKey::CtrlZ => {
                    self.context_menu_item = None;
                    return self.update(Message::UndoDelete);
                }
                _ => {
                    self.context_menu_item = None;
                }
            }
        }

        match key {
            OverlayKey::ArrowDown => {
                if !self.items.is_empty() {
                    self.arm_hover_guard(HOVER_GUARD_MS);
                    self.selected_index = (self.selected_index + 1).min(self.items.len() - 1);
                    let scroll = self.scroll_selected_into_view();
                    if self.quicklook_item.is_some() {
                        if let Some(item) = self.items.get(self.selected_index) {
                            let id = item.id;
                            let ql = self.update(Message::OpenQuickLook(id));
                            return Task::batch([scroll, ql]);
                        }
                    }
                    return scroll;
                }
            }
            OverlayKey::ArrowUp => {
                if !self.items.is_empty() {
                    self.arm_hover_guard(HOVER_GUARD_MS);
                    self.selected_index = self.selected_index.saturating_sub(1);
                    let scroll = self.scroll_selected_into_view();
                    if self.quicklook_item.is_some() {
                        if let Some(item) = self.items.get(self.selected_index) {
                            let id = item.id;
                            let ql = self.update(Message::OpenQuickLook(id));
                            return Task::batch([scroll, ql]);
                        }
                    }
                    return scroll;
                }
            }
            OverlayKey::Home => {
                if !self.items.is_empty() {
                    self.arm_hover_guard(HOVER_GUARD_MS);
                    self.selected_index = 0;
                    let scroll = self.scroll_selected_into_view();
                    if self.quicklook_item.is_some() {
                        let id = self.items[0].id;
                        let ql = self.update(Message::OpenQuickLook(id));
                        return Task::batch([scroll, ql]);
                    }
                    return scroll;
                }
            }
            OverlayKey::End => {
                if !self.items.is_empty() {
                    self.arm_hover_guard(HOVER_GUARD_MS);
                    self.selected_index = self.items.len() - 1;
                    let scroll = self.scroll_selected_into_view();
                    if self.quicklook_item.is_some() {
                        let id = self.items[self.selected_index].id;
                        let ql = self.update(Message::OpenQuickLook(id));
                        return Task::batch([scroll, ql]);
                    }
                    return scroll;
                }
            }
            OverlayKey::Space => {
                return self.update(Message::ToggleQuickLookSelected);
            }
            OverlayKey::Enter { shift } => {
                let target_id = self
                    .quicklook_item
                    .as_ref()
                    .map(|c| c.id)
                    .or_else(|| self.items.get(self.selected_index).map(|c| c.id));
                if let Some(id) = target_id {
                    self.paste_clip(id, shift);
                }
            }
            OverlayKey::Delete { .. } => {
                let target_id = self
                    .quicklook_item
                    .as_ref()
                    .map(|c| c.id)
                    .or_else(|| self.items.get(self.selected_index).map(|c| c.id));
                if let Some(id) = target_id {
                    return self.update(Message::DeleteClip(id));
                }
            }
            OverlayKey::CtrlF => {
                self.context_menu_item = None;
                self.quicklook_item = None;
                return self.update(Message::ActivateSearch);
            }
            OverlayKey::CtrlP => {
                let target_id = self
                    .quicklook_item
                    .as_ref()
                    .map(|c| c.id)
                    .or_else(|| self.items.get(self.selected_index).map(|c| c.id));
                if let Some(id) = target_id {
                    return self.update(Message::TogglePin(id));
                }
            }
            OverlayKey::CtrlZ => {
                return self.update(Message::UndoDelete);
            }
            OverlayKey::CtrlComma => {
                return self.update(Message::OpenSettings);
            }
            OverlayKey::CtrlDigit { digit, shift } => {
                if let Some(item) = self.items.get((digit.saturating_sub(1)) as usize) {
                    let id = item.id;
                    self.paste_clip(id, shift);
                }
            }
            OverlayKey::Escape => {}
        }
        Task::none()
    }

    fn wire_native_win32(&mut self, hwnd_isize: isize) {
        let hwnd = HWND(hwnd_isize as *mut _);
        win32_overlay::init_overlay(hwnd);
        apply_apple_window_effects(hwnd, &self.settings.theme);
        position_window_for_settings(hwnd, &self.settings);
        win32_overlay::hide_overlay(hwnd);

        let cmd_queue: Arc<Mutex<VecDeque<MainWinCmd>>> = Arc::new(Mutex::new(VecDeque::new()));
        let enqueue_cmd: Arc<dyn Fn(MainWinCmd) + Send + Sync> = {
            let q = cmd_queue.clone();
            Arc::new(move |cmd| {
                q.lock().push_back(cmd);
                win32_overlay::post_ui_wake();
            })
        };

        // Main-thread Win32 command processor (runs inside WndProc even while SW_HIDE)
        {
            let q = cmd_queue.clone();
            let rt_wake = self.rt.clone();
            let tx_wake = self.ui_tx.clone();
            win32_overlay::set_ui_wake_callback(Arc::new(move || {
                let h = HWND(hwnd_isize as *mut _);
                loop {
                    let Some(cmd) = q.lock().pop_front() else {
                        break;
                    };
                    match cmd {
                        MainWinCmd::Toggle(triggered_at) => {
                            if win32_overlay::is_visible() {
                                win32_overlay::hide_overlay(h);
                                let _ = tx_wake.unbounded_send(UiEvent::Hidden);
                            } else {
                                let fg = win32_overlay::resolve_paste_target_hwnd(
                                    win32_clipboard::get_foreground_hwnd(),
                                );
                                *rt_wake.last_foreground_hwnd.lock() = fg;
                                win32_overlay::set_last_target_hwnd(fg);
                                let cur_settings = rt_wake.settings.read().clone();
                                position_window_for_settings(h, &cur_settings);
                                win32_overlay::show_noactivate(h);
                                *rt_wake.last_hotkey_ms.lock() =
                                    triggered_at.elapsed().as_secs_f64() * 1000.0;
                                let _ = tx_wake.unbounded_send(UiEvent::Shown);
                            }
                        }
                        MainWinCmd::Hide(_reason) => {
                            if win32_overlay::is_visible() {
                                win32_overlay::hide_overlay(h);
                                let _ = tx_wake.unbounded_send(UiEvent::Hidden);
                            }
                        }
                        MainWinCmd::OpenSettings => {
                            if !win32_overlay::is_visible() {
                                let fg = win32_overlay::resolve_paste_target_hwnd(
                                    win32_clipboard::get_foreground_hwnd(),
                                );
                                *rt_wake.last_foreground_hwnd.lock() = fg;
                                win32_overlay::set_last_target_hwnd(fg);
                                let cur_settings = rt_wake.settings.read().clone();
                                position_window_for_settings(h, &cur_settings);
                                win32_overlay::show_noactivate(h);
                            }
                            win32_overlay::promote_to_active(h);
                            let _ = tx_wake.unbounded_send(UiEvent::OpenSettings);
                        }
                        MainWinCmd::TogglePause => {
                            let snapshot = {
                                let mut s = rt_wake.settings.write();
                                s.paused = !s.paused;
                                s.clone()
                            };
                            if let Ok(raw) = serde_json::to_string_pretty(&snapshot) {
                                let _ = fs::write(&rt_wake.settings_path, raw);
                            }
                            let _ = tx_wake.unbounded_send(UiEvent::SettingsChanged(snapshot));
                        }
                        MainWinCmd::Quit => {
                            let _ = tx_wake.unbounded_send(UiEvent::Quit);
                        }
                    }
                }
            }));
        }

        // Persist free-mode window drag position
        {
            let rt_move = self.rt.clone();
            let tx_move = self.ui_tx.clone();
            win32_overlay::set_window_moved_callback(Arc::new(move |x, y| {
                let snapshot = {
                    let mut s = rt_move.settings.write();
                    if !should_persist_drag_pos(&s.window_position_mode) {
                        return;
                    }
                    s.saved_window_pos = Some((x, y));
                    s.clone()
                };
                if let Ok(raw) = serde_json::to_string_pretty(&snapshot) {
                    let _ = fs::write(&rt_move.settings_path, raw);
                }
                let _ = tx_move.unbounded_send(UiEvent::SettingsChanged(snapshot));
            }));
        }

        // System Tray (owned on main UI thread)
        if let Some(tray) = crate::build_tray(self.settings.paused, self.lang, enqueue_cmd.clone())
        {
            self.tray = Some(tray);
        }

        // Taskbar / Task Manager Apps anchor
        {
            let enq_act = enqueue_cmd.clone();
            let enq_close = enqueue_cmd.clone();
            win32_telemetry::init_taskbar_anchor(
                self.settings.show_in_taskbar,
                Arc::new(move || enq_act(MainWinCmd::Toggle(Instant::now()))),
                Arc::new(move || enq_close(MainWinCmd::Quit)),
            );
        }

        // Hover-to-scroll in Stage-1 WS_EX_NOACTIVATE
        {
            let tx_wheel = self.ui_tx.clone();
            win32_overlay::set_wheel_callback(Arc::new(move |dx, dy| {
                let _ = tx_wheel.unbounded_send(UiEvent::WheelDelta(dx as f32, dy as f32));
            }));
        }

        // Stage-1 non-activating keyboard routing (Space Quick Look, Arrows, Enter, Esc, Ctrl+Z, etc.)
        {
            let tx_key = self.ui_tx.clone();
            win32_overlay::set_key_callback(Arc::new(move |key| {
                let _ = tx_key.unbounded_send(UiEvent::OverlayKey(key));
            }));
        }

        // Out-of-focus dismiss watcher
        {
            let enq_dismiss = enqueue_cmd.clone();
            win32_overlay::start_dismiss_watcher(Arc::new(move |reason| {
                enq_dismiss(MainWinCmd::Hide(reason));
            }));
        }

        // Clipboard listener
        {
            let tx_clip = self.ui_tx.clone();
            let clip_ctx = Arc::new(crate::win32_clipboard::ClipboardContext {
                storage: self.rt.storage.clone(),
                settings: self.rt.settings.clone(),
                on_new_clip: Arc::new(move |_clip| {
                    EXTERNAL_COPY_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if win32_overlay::is_visible() {
                        let _ = tx_clip.unbounded_send(UiEvent::ClipboardUpdated);
                    }
                }),
            });
            win32_clipboard::start_clipboard_listener(clip_ctx);
        }

        // Hotkey listener (Win+V + Alt+V)
        {
            let enq_hk = enqueue_cmd.clone();
            let tx_esc = self.ui_tx.clone();
            win32_hotkey::start_hotkey_listener(
                self.settings.intercept_win_v,
                Arc::new(move |t| enq_hk(MainWinCmd::Toggle(t))),
                Arc::new(move || {
                    let _ = tx_esc.unbounded_send(UiEvent::OverlayKey(OverlayKey::Escape));
                }),
            );
        }

        // Show overlay once on manual launch (not `--autostart`)
        if !self.is_autostart {
            let enq_init = enqueue_cmd.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(160));
                if !win32_overlay::is_visible() {
                    enq_init(MainWinCmd::Toggle(Instant::now()));
                }
            });
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.update_inner(message);
        self.sync_space_quicklook_armed();
        task
    }

    fn update_inner(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::WindowReady(id, raw_hwnd) => {
                self.window_id = Some(id);
                if raw_hwnd != 0 && self.hwnd == 0 {
                    self.hwnd = raw_hwnd;
                    self.wire_native_win32(raw_hwnd);
                }
                Task::none()
            }
            Message::BackendEvent(ev) => match ev {
                UiEvent::Shown => {
                    let cur_gen = EXTERNAL_COPY_GEN.load(std::sync::atomic::Ordering::Relaxed);
                    if should_reset_paste_session(
                        !self.session_pasted.is_empty(),
                        cur_gen != self.session_copy_gen,
                        self.session_hidden_at,
                        Instant::now(),
                    ) {
                        self.clear_paste_session_state();
                    } else {
                        self.session_hidden_at = None;
                    }
                    self.query.clear();
                    self.active_filter = FilterId::All;
                    self.selected_index = 0;
                    self.context_menu_item = None;
                    self.quicklook_item = None;
                    self.settings_open = false;
                    self.confirm_clear_until = None;
                    self.committed_row = None;
                    self.arm_hover_guard(140);
                    self.settings = self.rt.settings.read().clone();
                    self.palette = Palette::for_theme(&self.settings.theme);
                    self.lang = i18n::resolve_lang(&self.settings.language);
                    self.type_scale = TypeScale::for_setting(&self.settings.font_size);
                    let list_task = self.refresh_list(None);
                    self.refresh_metrics();
                    let scroll_task = if !self.session_pasted.is_empty() {
                        if let Some(pasted_idx) = self
                            .last_pasted_id
                            .and_then(|last_id| self.items.iter().position(|c| c.id == last_id))
                        {
                            self.selected_index = compute_next_unpasted_index(
                                &self.items,
                                pasted_idx,
                                &self.session_pasted,
                            );
                            self.scroll_selected_into_view()
                        } else {
                            scrollable::scroll_to(
                                self.list_scroll_id.clone(),
                                scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                            )
                        }
                    } else {
                        scrollable::scroll_to(
                            self.list_scroll_id.clone(),
                            scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                        )
                    };
                    Task::batch([list_task, scroll_task])
                }
                UiEvent::Hidden => {
                    if !self.session_pasted.is_empty() {
                        self.session_hidden_at = Some(Instant::now());
                    }
                    self.keep_open = false;
                    win32_overlay::set_keep_open(false);
                    self.hovered_index = None;
                    self.context_menu_item = None;
                    self.quicklook_item = None;
                    self.settings_open = false;
                    self.confirm_clear_until = None;
                    self.committed_row = None;
                    self.palette = Palette::for_theme(&self.settings.theme);
                    self.lang = i18n::resolve_lang(&self.settings.language);
                    self.type_scale = TypeScale::for_setting(&self.settings.font_size);
                    self.clear_image_cache();
                    Task::none()
                }
                UiEvent::ClipboardUpdated => {
                    let cur_gen = EXTERNAL_COPY_GEN.load(std::sync::atomic::Ordering::Relaxed);
                    if should_reset_paste_session(
                        !self.session_pasted.is_empty(),
                        cur_gen != self.session_copy_gen,
                        None,
                        Instant::now(),
                    ) {
                        self.clear_paste_session_state();
                        self.selected_index = 0;
                    }
                    let t = self.refresh_list(None);
                    self.prune_session_pasted_from_storage();
                    self.refresh_metrics();
                    t
                }
                UiEvent::PasteCompleted {
                    id,
                    pasted,
                    uipi_blocked,
                    error_message,
                } => {
                    if pasted && !uipi_blocked {
                        let was_empty = self.session_pasted.is_empty();
                        self.session_pasted.insert(id);
                        if was_empty {
                            self.session_copy_gen =
                                EXTERNAL_COPY_GEN.load(std::sync::atomic::Ordering::Relaxed);
                        }
                        self.session_hidden_at = None;
                        self.last_pasted_id = Some(id);
                        let list_task = self.refresh_list(None);
                        if let Some(pasted_idx) = self.items.iter().position(|c| c.id == id) {
                            self.selected_index = compute_next_unpasted_index(
                                &self.items,
                                pasted_idx,
                                &self.session_pasted,
                            );
                        }
                        let flash_task = if win32_overlay::is_visible() {
                            self.trigger_commit_flash(id)
                        } else {
                            Task::none()
                        };
                        Task::batch([list_task, self.scroll_selected_into_view(), flash_task])
                    } else if uipi_blocked {
                        self.set_toast(self.lang.strings().toast_uipi_blocked)
                    } else {
                        let msg = error_message
                            .unwrap_or_else(|| self.lang.strings().toast_paste_failed.to_string());
                        self.set_toast(msg)
                    }
                }
                UiEvent::SettingsChanged(s) => {
                    self.settings = s.clone();
                    self.settings_draft.paused = s.paused;
                    self.settings_draft.saved_window_pos = s.saved_window_pos;
                    self.lang = i18n::resolve_lang(&s.language);
                    self.type_scale = TypeScale::for_setting(&s.font_size);
                    if let Some(ref tray) = self.tray {
                        tray.sync_labels(self.lang, s.paused);
                    }
                    self.palette = Palette::for_theme(&s.theme);
                    self.refresh_metrics();
                    Task::none()
                }
                UiEvent::OpenSettings => self.update(Message::OpenSettings),
                UiEvent::WheelDelta(dx, dy) => {
                    if self.context_menu_item.is_some() {
                        Task::none()
                    } else if self.settings_open {
                        scrollable::scroll_by(
                            self.settings_scroll_id.clone(),
                            scrollable::AbsoluteOffset { x: dx, y: dy },
                        )
                    } else if self.quicklook_item.is_some() {
                        scrollable::scroll_by(
                            self.quicklook_scroll_id.clone(),
                            scrollable::AbsoluteOffset { x: dx, y: dy },
                        )
                    } else {
                        self.arm_hover_guard(80);
                        scrollable::scroll_by(
                            self.list_scroll_id.clone(),
                            scrollable::AbsoluteOffset { x: dx, y: dy },
                        )
                    }
                }
                UiEvent::OverlayKey(key) => {
                    if !win32_overlay::is_visible() {
                        return Task::none();
                    }
                    self.handle_overlay_key(key)
                }
                UiEvent::UpdateAvailable(release) => {
                    if !matches!(self.update_state, UpdateState::Installing(_)) {
                        self.update_state = UpdateState::Available(release);
                    }
                    Task::none()
                }
                UiEvent::UpdateCheckDone(res) => match res {
                    Ok(Some(release)) => {
                        self.update_state = UpdateState::Available(release);
                        Task::none()
                    }
                    Ok(None) => {
                        self.update_state = UpdateState::Idle;
                        self.set_toast(self.lang.strings().update_up_to_date)
                    }
                    Err(err) => {
                        self.update_state = UpdateState::Idle;
                        self.set_toast(format!(
                            "{}: {err}",
                            self.lang.strings().update_failed_prefix
                        ))
                    }
                },
                UiEvent::UpdateInstallFailed(err) => {
                    if let UpdateState::Installing(rel) = self.update_state.clone() {
                        self.update_state = UpdateState::Available(rel);
                    } else {
                        self.update_state = UpdateState::Idle;
                    }
                    self.set_toast(format!(
                        "{}: {err}",
                        self.lang.strings().update_failed_prefix
                    ))
                }
                UiEvent::Quit => {
                    self.finalize_pending_undo();
                    iced::exit()
                }
            },
            Message::IcedEvent(Event::Mouse(iced::mouse::Event::CursorLeft)) => {
                self.hovered_index = None;
                Task::none()
            }
            Message::IcedEvent(Event::Keyboard(keyboard::Event::ModifiersChanged(m))) => {
                self.modifiers = m;
                Task::none()
            }
            Message::IcedEvent(Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                physical_key,
                modifiers,
                ..
            })) => {
                self.modifiers = modifiers;
                if !win32_overlay::is_visible() {
                    return Task::none();
                }

                let ctrl = modifiers.control() || modifiers.command();
                let shift = modifiers.shift();

                if self.settings_open {
                    if key == Key::Named(Named::Escape) {
                        return self.handle_overlay_key(OverlayKey::Escape);
                    }
                    return Task::none();
                }

                let mapped = match key {
                    Key::Named(Named::ArrowDown) => Some(OverlayKey::ArrowDown),
                    Key::Named(Named::ArrowUp) => Some(OverlayKey::ArrowUp),
                    Key::Named(Named::Home) if self.query.is_empty() => Some(OverlayKey::Home),
                    Key::Named(Named::End) if self.query.is_empty() => Some(OverlayKey::End),
                    Key::Named(Named::Enter) => Some(OverlayKey::Enter { shift }),
                    Key::Named(Named::Space)
                        if self.quicklook_item.is_some()
                            || self.context_menu_item.is_some()
                            || (self.hovered_index.is_some() && (ctrl || self.query.is_empty())) =>
                    {
                        Some(OverlayKey::Space)
                    }
                    Key::Named(Named::Escape) => Some(OverlayKey::Escape),
                    Key::Named(Named::Delete)
                        if shift
                            || self.query.is_empty()
                            || self.quicklook_item.is_some()
                            || self.context_menu_item.is_some() =>
                    {
                        Some(OverlayKey::Delete { shift })
                    }
                    _ if ctrl => match physical_key {
                        Physical::Code(KeyCode::KeyF) => Some(OverlayKey::CtrlF),
                        Physical::Code(KeyCode::KeyP) => Some(OverlayKey::CtrlP),
                        Physical::Code(KeyCode::KeyZ)
                            if self.pending_undo.is_some() && self.query.is_empty() =>
                        {
                            Some(OverlayKey::CtrlZ)
                        }
                        Physical::Code(KeyCode::Comma) => Some(OverlayKey::CtrlComma),
                        Physical::Code(KeyCode::Digit1) => {
                            Some(OverlayKey::CtrlDigit { digit: 1, shift })
                        }
                        Physical::Code(KeyCode::Digit2) => {
                            Some(OverlayKey::CtrlDigit { digit: 2, shift })
                        }
                        Physical::Code(KeyCode::Digit3) => {
                            Some(OverlayKey::CtrlDigit { digit: 3, shift })
                        }
                        Physical::Code(KeyCode::Digit4) => {
                            Some(OverlayKey::CtrlDigit { digit: 4, shift })
                        }
                        Physical::Code(KeyCode::Digit5) => {
                            Some(OverlayKey::CtrlDigit { digit: 5, shift })
                        }
                        Physical::Code(KeyCode::Digit6) => {
                            Some(OverlayKey::CtrlDigit { digit: 6, shift })
                        }
                        Physical::Code(KeyCode::Digit7) => {
                            Some(OverlayKey::CtrlDigit { digit: 7, shift })
                        }
                        Physical::Code(KeyCode::Digit8) => {
                            Some(OverlayKey::CtrlDigit { digit: 8, shift })
                        }
                        Physical::Code(KeyCode::Digit9) => {
                            Some(OverlayKey::CtrlDigit { digit: 9, shift })
                        }
                        _ => None,
                    },
                    _ => None,
                };

                if let Some(ov_key) = mapped {
                    return self.handle_overlay_key(ov_key);
                }
                Task::none()
            }
            Message::IcedEvent(_) => Task::none(),
            Message::QueryChanged(q) => {
                if should_ignore_query_space(&self.query, &q, self.quicklook_item.is_some()) {
                    return Task::none();
                }
                self.query = q;
                self.selected_index = 0;
                self.arm_hover_guard(160);
                self.refresh_list(None)
            }
            Message::ClearQuery => {
                self.query.clear();
                self.selected_index = 0;
                self.arm_hover_guard(160);
                self.refresh_list(None)
            }
            Message::ActivateSearch => {
                self.context_menu_item = None;
                self.quicklook_item = None;
                if self.hwnd != 0 {
                    win32_overlay::promote_to_active(HWND(self.hwnd as *mut _));
                }
                text_input::focus(self.search_input_id.clone())
            }
            Message::SelectFilter(f) => {
                self.active_filter = f;
                self.selected_index = 0;
                self.context_menu_item = None;
                self.overflow_menu_open = false;
                self.arm_hover_guard(180);
                let list_task = self.refresh_list(None);
                let scroll_top = scrollable::scroll_to(
                    self.list_scroll_id.clone(),
                    scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                );
                Task::batch([list_task, scroll_top])
            }
            Message::SelectKindFilter(choice) => {
                self.update(Message::SelectFilter(choice.into_filter()))
            }
            Message::SelectSecondaryKind(choice) => {
                self.update(Message::SelectFilter(choice.into_filter()))
            }
            Message::ToggleOverflowMenu => {
                self.overflow_menu_open = !self.overflow_menu_open;
                Task::none()
            }
            Message::CloseOverflowMenu => {
                self.overflow_menu_open = false;
                Task::none()
            }
            Message::SelectSettingsTab(tab) => {
                self.settings_tab = tab;
                scrollable::scroll_to(
                    self.settings_scroll_id.clone(),
                    scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                )
            }
            Message::HoverRow(idx) => {
                if should_accept_hover(
                    Instant::now(),
                    self.ignore_hover_until,
                    self.any_overlay_open(),
                ) {
                    if let Some(valid) =
                        next_hover_on_enter(idx, self.items.len(), self.any_overlay_open())
                    {
                        self.hovered_index = Some(valid);
                        self.selected_index = valid;
                    }
                }
                Task::none()
            }
            Message::HoverExit(idx) => {
                self.hovered_index = next_hover_on_exit(self.hovered_index, idx);
                Task::none()
            }
            Message::PasteClip(id, explicit_plain) => {
                let plain = explicit_plain || self.modifiers.shift();
                self.paste_clip(id, plain);
                Task::none()
            }
            Message::TransformPaste(id, tf) => {
                self.transform_and_paste(id, tf);
                Task::none()
            }
            Message::CopyOnly(id, plain) => {
                self.context_menu_item = None;
                match self.rt.storage.get_by_id(id) {
                    Ok(Some(item)) => {
                        match win32_clipboard::write_clip_to_clipboard(&item, plain, None) {
                            Ok(()) => {
                                let _ = self.rt.storage.touch_used(id);
                                let flash_task = self.trigger_commit_flash(id);
                                let toast_task = self.set_toast(self.lang.strings().toast_copied);
                                Task::batch([flash_task, toast_task])
                            }
                            Err(e) => self.set_toast(format!(
                                "{}: {e}",
                                self.lang.strings().toast_copy_failed
                            )),
                        }
                    }
                    _ => self.set_toast(self.lang.strings().toast_item_not_found),
                }
            }
            Message::TogglePin(id) => {
                self.context_menu_item = None;
                self.arm_hover_guard(HOVER_GUARD_MS);
                match self.rt.storage.toggle_pin(id) {
                    Ok(updated) => {
                        let is_unpin_in_pinned =
                            self.active_filter == FilterId::Pinned && !updated.pinned;
                        if let Some(ref mut ql) = self.quicklook_item {
                            if ql.id == id {
                                ql.pinned = updated.pinned;
                            }
                        }
                        let list_task =
                            self.refresh_list(if is_unpin_in_pinned { None } else { Some(id) });
                        self.refresh_metrics();
                        let s = self.lang.strings();
                        let toast_task = self.set_toast(if updated.pinned {
                            s.toast_pinned
                        } else {
                            s.toast_unpinned
                        });
                        let flash_task = if is_unpin_in_pinned {
                            Task::none()
                        } else {
                            self.trigger_commit_flash(id)
                        };
                        Task::batch([list_task, toast_task, flash_task])
                    }
                    Err(e) => self.set_toast(format!(
                        "{}: {e}",
                        self.lang.strings().toast_pin_failed
                    )),
                }
            }
            Message::DeleteClip(id) => {
                self.context_menu_item = None;
                self.arm_hover_guard(HOVER_GUARD_MS);
                self.finalize_pending_undo();
                match self.rt.storage.soft_remove_clip(id) {
                    Ok(Some(removed)) => {
                        self.session_pasted.remove(&id);
                        if self.last_pasted_id == Some(id) {
                            self.last_pasted_id = None;
                        }
                        if self.quicklook_item.as_ref().is_some_and(|c| c.id == id) {
                            self.quicklook_item = None;
                        }
                        self.undo_seq = self.undo_seq.wrapping_add(1);
                        let seq = self.undo_seq;
                        self.pending_undo = Some(PendingUndo {
                            seq,
                            remaining_secs: UNDO_WINDOW_SECS as u8,
                            item: removed,
                        });
                        self.toast = None;
                        let list_task = self.refresh_list(None);
                        self.refresh_metrics();
                        let tick_task = sleep_task(
                            Duration::from_secs(1),
                            Message::TickUndo(seq),
                        );
                        Task::batch([list_task, tick_task])
                    }
                    Ok(None) => Task::none(),
                    Err(e) => self.set_toast(format!(
                        "{}: {e}",
                        self.lang.strings().toast_delete_failed
                    )),
                }
            }
            Message::UndoDelete => {
                let Some(pending) = self.pending_undo.take() else {
                    return Task::none();
                };
                self.arm_hover_guard(HOVER_GUARD_MS);
                match self.rt.storage.restore_clip(&pending.item) {
                    Ok(restored) => {
                        let list_task = self.refresh_list(Some(restored.id));
                        self.refresh_metrics();
                        let toast_task = self.set_toast(self.lang.strings().toast_restored);
                        Task::batch([list_task, toast_task])
                    }
                    Err(e) => self.set_toast(format!(
                        "{}: {e}",
                        self.lang.strings().toast_restore_failed
                    )),
                }
            }
            Message::TickUndo(seq) => {
                if let Some(ref mut pending) = self.pending_undo {
                    if pending.seq == seq {
                        if let Some(next_secs) = tick_undo_remaining(pending.remaining_secs) {
                            pending.remaining_secs = next_secs;
                            return sleep_task(Duration::from_secs(1), Message::TickUndo(seq));
                        }
                        self.finalize_pending_undo();
                    }
                }
                Task::none()
            }
            Message::ExpireUndo(seq) => {
                if self.pending_undo.as_ref().is_some_and(|u| u.seq == seq) {
                    self.finalize_pending_undo();
                }
                Task::none()
            }
            Message::ClearCommitFlash(seq) => {
                if should_clear_commit_flash(self.committed_row, seq) {
                    self.committed_row = None;
                }
                Task::none()
            }
            Message::OpenContextMenu(id) => {
                self.overflow_menu_open = false;
                if let Some(pos) = self.items.iter().position(|c| c.id == id) {
                    self.selected_index = pos;
                }
                let full = self
                    .rt
                    .storage
                    .get_by_id(id)
                    .ok()
                    .flatten()
                    .or_else(|| self.items.iter().find(|c| c.id == id).cloned());
                self.context_menu_item = full;
                self.hovered_menu_hint = None;
                Task::none()
            }
            Message::CloseContextMenu => {
                self.context_menu_item = None;
                self.hovered_menu_hint = None;
                Task::none()
            }
            Message::MenuHintEnter(hint) => {
                self.hovered_menu_hint = Some(hint);
                Task::none()
            }
            Message::MenuHintExit(hint) => {
                if self.hovered_menu_hint == Some(hint) {
                    self.hovered_menu_hint = None;
                }
                Task::none()
            }
            Message::OpenQuickLook(id) => {
                self.overflow_menu_open = false;
                self.context_menu_item = None;
                let full = self
                    .rt
                    .storage
                    .get_by_id(id)
                    .ok()
                    .flatten()
                    .or_else(|| self.items.iter().find(|c| c.id == id).cloned());
                if let Some(item) = full {
                    let img_src = preview_image_path(&item).map(str::to_string);
                    self.quicklook_item = Some(item);
                    let scroll_top = scrollable::scroll_to(
                        self.quicklook_scroll_id.clone(),
                        scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                    );
                    if let Some(path) = img_src {
                        let img_task = self.request_image(&path, 720);
                        return Task::batch([scroll_top, img_task]);
                    }
                    return scroll_top;
                }
                Task::none()
            }
            Message::ToggleQuickLookSelected => {
                self.context_menu_item = None;
                if self.quicklook_item.is_some() {
                    self.quicklook_item = None;
                    Task::none()
                } else if let Some(idx) =
                    resolve_space_quicklook_target(self.hovered_index, self.items.len())
                {
                    let id = self.items[idx].id;
                    self.update_inner(Message::OpenQuickLook(id))
                } else {
                    Task::none()
                }
            }
            Message::CloseTopOverlay => {
                if self.overflow_menu_open {
                    self.overflow_menu_open = false;
                    return Task::none();
                }
                // Close button dismisses the topmost modal layer, or hides the overlay directly
                // (bypassing ClearQuery so clicking the title-bar X always closes the window).
                let action = resolve_escape_action(
                    self.context_menu_item.is_some(),
                    self.quicklook_item.is_some(),
                    self.settings_open,
                    false,
                );
                self.apply_escape_action(action)
            }
            Message::OpenSettings => {
                self.overflow_menu_open = false;
                self.context_menu_item = None;
                self.quicklook_item = None;
                self.settings_tab = SettingsTab::General;
                self.settings_draft = self.settings.clone();
                self.max_history_text = self.settings.max_history_items.to_string();
                self.excluded_input.clear();
                self.confirm_clear_until = None;
                self.settings_open = true;
                self.refresh_metrics();
                self.refresh_proc_mem();
                if self.hwnd != 0 {
                    win32_overlay::promote_to_active(HWND(self.hwnd as *mut _));
                }
                scrollable::scroll_to(
                    self.settings_scroll_id.clone(),
                    scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                )
            }
            Message::TogglePause => {
                self.overflow_menu_open = false;
                let mut next = self.settings.clone();
                next.paused = !next.paused;
                self.settings_draft.paused = next.paused;
                let s = self.lang.strings();
                let msg = if next.paused {
                    s.toast_paused
                } else {
                    s.toast_resumed
                };
                self.apply_and_save_settings(next);
                self.set_toast(msg)
            }
            Message::StartDrag => {
                if !is_header_draggable(&self.settings.window_position_mode) {
                    return Task::none();
                }
                if let Some(id) = self.window_id {
                    if self.hwnd != 0 {
                        win32_overlay::promote_to_active(HWND(self.hwnd as *mut _));
                    }
                    iced::window::drag(id)
                } else {
                    Task::none()
                }
            }
            Message::SetPausedDraft(v) => {
                self.settings_draft.paused = v;
                Task::none()
            }
            Message::SetLaunchAtStartup(v) => {
                self.settings_draft.launch_at_startup = v;
                Task::none()
            }
            Message::SetInterceptWinV(v) => {
                self.settings_draft.intercept_win_v = v;
                Task::none()
            }
            Message::SetPastePlainDefault(v) => {
                self.settings_draft.paste_as_plain_default = v;
                Task::none()
            }
            Message::SetKeepOpenAfterPaste(v) => {
                self.settings_draft.keep_open_after_paste = v;
                Task::none()
            }
            Message::SetShowInTaskbar(v) => {
                self.settings_draft.show_in_taskbar = v;
                Task::none()
            }
            Message::SetTheme(t) => {
                self.settings_draft.theme = t.as_str().to_string();
                self.palette = Palette::for_theme(&self.settings_draft.theme);
                Task::none()
            }
            Message::SetLanguage(l) => {
                self.settings_draft.language = l.as_str().to_string();
                self.lang = i18n::resolve_lang(&self.settings_draft.language);
                Task::none()
            }
            Message::SetFontSize(f) => {
                self.settings_draft.font_size = f.as_str().to_string();
                self.type_scale = TypeScale::for_setting(&self.settings_draft.font_size);
                Task::none()
            }
            Message::SetPosMode(m) => {
                self.settings_draft.window_position_mode = m.as_str().to_string();
                Task::none()
            }
            Message::SetAnchor(a) => {
                self.settings_draft.fixed_anchor = a.as_str().to_string();
                Task::none()
            }
            Message::SetRetention(r) => {
                self.settings_draft.retention_hours = r.hours();
                Task::none()
            }
            Message::SetMaxHistory(s) => {
                self.max_history_text = s.chars().filter(|c| c.is_ascii_digit()).take(5).collect();
                Task::none()
            }
            Message::ExcludedInputChanged(s) => {
                if s.contains([',', ';', '\n', '\r']) {
                    let parts: Vec<&str> = s.split([',', ';', '\n', '\r']).collect();
                    let trailing = parts.last().copied().unwrap_or("");
                    let head_len = s.len().saturating_sub(trailing.len());
                    let completed = &s[..head_len];
                    self.settings_draft.excluded_apps = parse_and_merge_excluded_apps(
                        &self.settings_draft.excluded_apps,
                        completed,
                    );
                    self.excluded_input = trailing
                        .trim_start()
                        .chars()
                        .take(EXCLUDED_INPUT_MAX_CHARS)
                        .collect();
                } else {
                    self.excluded_input = s.chars().take(EXCLUDED_INPUT_MAX_CHARS).collect();
                }
                Task::none()
            }
            Message::AddExcludedApp => {
                if !self.excluded_input.trim().is_empty() {
                    self.settings_draft.excluded_apps = parse_and_merge_excluded_apps(
                        &self.settings_draft.excluded_apps,
                        &self.excluded_input,
                    );
                    self.excluded_input.clear();
                }
                Task::none()
            }
            Message::RemoveExcludedApp(idx) => {
                if idx < self.settings_draft.excluded_apps.len() {
                    self.settings_draft.excluded_apps.remove(idx);
                }
                Task::none()
            }
            Message::ResetWindowPos => {
                self.settings_draft.saved_window_pos = None;
                let mut next = self.settings.clone();
                next.saved_window_pos = None;
                if let Ok(raw) = serde_json::to_string_pretty(&next) {
                    let _ = fs::write(&self.rt.settings_path, raw);
                }
                *self.rt.settings.write() = next.clone();
                self.settings = next;
                if self.hwnd != 0 && win32_overlay::is_visible() {
                    position_window_for_settings(HWND(self.hwnd as *mut _), &self.settings_draft);
                }
                self.set_toast(self.lang.strings().toast_reset_pos)
            }
            Message::ClickClearUnpinned => {
                let confirming = self
                    .confirm_clear_until
                    .is_some_and(|t| Instant::now() < t);
                if !confirming {
                    self.confirm_clear_seq = self.confirm_clear_seq.wrapping_add(1);
                    let seq = self.confirm_clear_seq;
                    self.confirm_clear_until =
                        Some(Instant::now() + Duration::from_secs(CLEAR_CONFIRM_SECS));
                    return sleep_task(
                        Duration::from_secs(CLEAR_CONFIRM_SECS),
                        Message::ResetClearConfirm(seq),
                    );
                }
                self.confirm_clear_until = None;
                self.finalize_pending_undo();
                match self.rt.storage.clear_unpinned() {
                    Ok(n) => {
                        self.prune_session_pasted_from_storage();
                        let list_task = self.refresh_list(None);
                        self.refresh_metrics();
                        let toast_task = self.set_toast(i18n::format_cleared_toast(self.lang, n));
                        Task::batch([list_task, toast_task])
                    }
                    Err(e) => self.set_toast(format!(
                        "{}: {e}",
                        self.lang.strings().toast_clear_failed
                    )),
                }
            }
            Message::ResetClearConfirm(seq) => {
                if self.confirm_clear_seq == seq {
                    self.confirm_clear_until = None;
                }
                Task::none()
            }
            Message::RefreshMemory => {
                self.refresh_proc_mem();
                Task::none()
            }
            Message::SaveSettings => {
                let mut next = self.settings_draft.clone();
                next.max_history_items = self
                    .max_history_text
                    .trim()
                    .parse::<usize>()
                    .unwrap_or(5000)
                    .clamp(100, 50_000);
                if !self.excluded_input.trim().is_empty() {
                    next.excluded_apps =
                        parse_and_merge_excluded_apps(&next.excluded_apps, &self.excluded_input);
                }
                self.excluded_input.clear();
                self.apply_and_save_settings(next);
                self.settings_open = false;
                self.confirm_clear_until = None;
                if self.hwnd != 0 && self.query.is_empty() {
                    win32_overlay::demote_to_noactivate(HWND(self.hwnd as *mut _));
                }
                let list_task = self.refresh_list(None);
                let toast_task = self.set_toast(self.lang.strings().toast_settings_saved);
                Task::batch([list_task, toast_task])
            }
            Message::CheckForUpdates => {
                self.overflow_menu_open = false;
                if matches!(
                    self.update_state,
                    UpdateState::Checking | UpdateState::Installing(_)
                ) {
                    return Task::none();
                }
                self.update_state = UpdateState::Checking;
                self.error = None;
                let tx = self.ui_tx.clone();
                let _ = std::thread::Builder::new()
                    .name("klip-update-manual-check".into())
                    .spawn(move || {
                        let res = updater::check_for_update();
                        let _ = tx.unbounded_send(UiEvent::UpdateCheckDone(res));
                    });
                Task::none()
            }
            Message::InstallUpdate => {
                self.overflow_menu_open = false;
                let release = match &self.update_state {
                    UpdateState::Available(rel) => rel.clone(),
                    _ => return Task::none(),
                };
                self.update_state = UpdateState::Installing(release.clone());
                self.error = None;
                let rt = self.rt.clone();
                let tx = self.ui_tx.clone();
                let _ = std::thread::Builder::new()
                    .name("klip-update-installer".into())
                    .spawn(move || match updater::download_verify_and_stage_replace(&release) {
                        Ok(exe_path) => {
                            // Release single-instance mutex BEFORE launching updated child so it owns the mutex cleanly.
                            rt.release_single_instance_mutex();
                            if let Err(e) = std::process::Command::new(&exe_path).spawn() {
                                let _ = tx.unbounded_send(UiEvent::UpdateInstallFailed(format!(
                                    "Failed to relaunch updated Klip: {e}"
                                )));
                                return;
                            }
                            let _ = tx.unbounded_send(UiEvent::Quit);
                        }
                        Err(e) => {
                            let _ = tx.unbounded_send(UiEvent::UpdateInstallFailed(e));
                        }
                    });
                Task::none()
            }
            Message::ImageDecoded(gen, key, handle) => {
                if gen != self.image_cache_gen {
                    return Task::none();
                }
                self.image_pending.remove(&key);
                match handle {
                    Some(h) => {
                        let inserted_new = self.image_cache.insert(key.clone(), h).is_none();
                        if inserted_new {
                            self.image_lru.push_back(key);
                        }
                        while self.image_cache.len() > MAX_IMAGE_CACHE {
                            if let Some(old) = self.image_lru.pop_front() {
                                self.image_cache.remove(&old);
                            } else {
                                break;
                            }
                        }
                    }
                    None => {
                        self.image_failed.insert(key);
                    }
                }
                Task::none()
            }
            Message::ClearToast(seq) => {
                if self.toast.as_ref().is_some_and(|(s, _)| *s == seq) {
                    self.toast = None;
                }
                Task::none()
            }
            Message::ToggleKeepOpen => {
                self.overflow_menu_open = false;
                self.keep_open = !self.keep_open;
                win32_overlay::set_keep_open(self.keep_open);
                Task::none()
            }
            Message::ClearPasteSession => {
                self.clear_paste_session_state();
                self.selected_index = 0;
                scrollable::scroll_to(
                    self.list_scroll_id.clone(),
                    scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                )
            }
            Message::UnmarkPasted(id) => {
                self.session_pasted.remove(&id);
                if self.last_pasted_id == Some(id) {
                    self.last_pasted_id = None;
                }
                self.context_menu_item = None;
                Task::none()
            }
            Message::Noop => Task::none(),
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let p = self.palette;

        // Render Settings as a dedicated full-window screen (no stacked double-scrollbars,
        // full 384px width for clean Thai labels & controls, zero wasted background layout).
        if self.settings_open {
            return self.view_settings_modal();
        }

        // Zero-layout-shift shell: status/toast/undo share the fixed-height footer slot,
        // keeping `view_clip_list` geometry 100% stable across all transient actions.
        let shell_col = column![
            self.view_header(),
            self.view_filter_strip(),
            hairline(p),
            self.view_clip_list(),
            hairline(p),
            self.view_footer(),
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        let main_shell = container(shell_col)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(ui_theme::shell_style(p));

        let mut layers: Vec<Element<'_, Message>> = vec![main_shell.into()];

        if self.overflow_menu_open {
            layers.push(self.view_overflow_menu());
        }

        if let Some(ref item) = self.quicklook_item {
            layers.push(self.view_quicklook_modal(item));
        }

        if let Some(ref item) = self.context_menu_item {
            layers.push(self.view_context_menu(item));
        }

        stack(layers).width(Length::Fill).height(Length::Fill).into()
    }

    /// Search-first merged top bar (Option A: Quiet Utility).
    /// High-frequency search + single overflow menu `⋯` + close `×`.
    fn view_header(&self) -> Element<'_, Message> {
        let p = self.palette;
        let ts = self.type_scale;
        let s = self.lang.strings();
        let draggable = is_header_draggable(&self.settings.window_position_mode);

        let search_input = text_input(s.search_placeholder, &self.query)
            .id(self.search_input_id.clone())
            .on_input(Message::QueryChanged)
            .font(UI_FONT)
            .size(ts.body)
            .padding([4, 2])
            .width(Length::Fill)
            .style(ui_theme::search_input_style(p));

        let mut search_row = row![
            icon(ui_icons::SEARCH, 14.5, p.text_muted),
            container(mouse_area(search_input).on_press(Message::ActivateSearch))
                .width(Length::Fill)
                .clip(true),
        ]
        .spacing(7)
        .align_y(Alignment::Center);

        if !self.query.is_empty() {
            search_row = search_row.push(
                button(icon(ui_icons::CLOSE, 12.0, p.text_secondary))
                    .padding(4)
                    .style(ui_theme::icon_btn_style(p, false, false))
                    .on_press(Message::ClearQuery),
            );
        }

        let search_focused = win32_overlay::is_active_mode() && !self.any_overlay_open();
        let search_box = container(search_row)
            .padding([5, 10])
            .width(Length::Fill)
            .style(ui_theme::search_box_style(p, search_focused));

        let overflow_btn = with_tooltip(
            button(icon(
                ui_icons::MORE,
                15.0,
                if self.overflow_menu_open {
                    p.accent_text
                } else {
                    p.text_secondary
                },
            ))
            .padding(6)
            .style(ui_theme::icon_btn_style(p, self.overflow_menu_open, false))
            .on_press(Message::ToggleOverflowMenu),
            s.tip_more_actions,
            tooltip::Position::Bottom,
            p,
            ts,
        );

        let close_btn = with_tooltip(
            button(icon(ui_icons::CLOSE, 14.5, p.text_secondary))
                .padding(6)
                .style(ui_theme::icon_btn_style(p, false, false))
                .on_press(Message::CloseTopOverlay),
            s.tip_close,
            tooltip::Position::Bottom,
            p,
            ts,
        );

        let header = container(
            row![search_box, overflow_btn, close_btn]
                .spacing(4)
                .align_y(Alignment::Center),
        )
        .padding(Padding {
            top: 10.0,
            right: 10.0,
            bottom: 6.0,
            left: 10.0,
        })
        .width(Length::Fill);

        if draggable {
            mouse_area(header)
                .on_press(Message::StartDrag)
                .interaction(iced::mouse::Interaction::Grab)
                .into()
        } else {
            header.into()
        }
    }

    /// Compact filter strip: History | Pinned segmented tabs, type filter picker,
    /// and conditional active status chips (shown only when Keep Open or Paused is ON).
    fn view_filter_strip(&self) -> Element<'_, Message> {
        let p = self.palette;
        let ts = self.type_scale;
        let lang = self.lang;
        let s = lang.strings();
        let is_pinned = self.active_filter == FilterId::Pinned;
        let is_history = !is_pinned;

        let history_btn = button(
            row![
                icon(
                    ui_icons::CLOCK,
                    12.5,
                    if is_history {
                        p.accent_text
                    } else {
                        p.text_secondary
                    },
                ),
                ui_text(s.filter_all)
                    .font(if is_history { UI_FONT_SEMIBOLD } else { UI_FONT })
                    .size(ts.caption)
                    .line_height(ts.line_height)
                    .color(if is_history {
                        p.accent_text
                    } else {
                        p.text_secondary
                    })
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([4, 9])
        .style(ui_theme::nav_tab_btn_style(p, is_history))
        .on_press(Message::SelectFilter(FilterId::All));

        let fav_btn = button(
            row![
                icon(
                    if is_pinned {
                        ui_icons::STAR_FILLED
                    } else {
                        ui_icons::STAR
                    },
                    12.5,
                    if is_pinned {
                        p.accent_text
                    } else {
                        p.text_secondary
                    },
                ),
                ui_text(s.filter_pinned)
                    .font(if is_pinned { UI_FONT_SEMIBOLD } else { UI_FONT })
                    .size(ts.caption)
                    .line_height(ts.line_height)
                    .color(if is_pinned {
                        p.accent_text
                    } else {
                        p.text_secondary
                    })
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([4, 9])
        .style(ui_theme::nav_tab_btn_style(p, is_pinned))
        .on_press(Message::SelectFilter(FilterId::Pinned));

        let tab_track = container(row![history_btn, fav_btn].spacing(2).align_y(Alignment::Center))
            .padding(2)
            .style(ui_theme::segmented_track_style(p));

        let kind_opts: Vec<LocalizedOption<KindFilterChoice>> = KindFilterChoice::ALL
            .iter()
            .map(|&k| LocalizedOption::new(k, k.label(lang)))
            .collect();
        let kind_cur = KindFilterChoice::from_filter(self.active_filter);
        let kind_active = matches!(self.active_filter, FilterId::Kind(_));
        let kind_pick = ui_pick_list(
            kind_opts,
            Some(LocalizedOption::new(kind_cur, kind_cur.label(lang))),
            |opt| Message::SelectKindFilter(opt.value),
        )
        .font(UI_FONT)
        .text_size(ts.caption)
        .text_shaping(text::Shaping::Advanced)
        .padding([4, 8])
        .style(ui_theme::secondary_filter_pick_style(p, kind_active))
        .menu_style(ui_theme::pick_menu_style(p));

        let mut strip = row![tab_track, kind_pick, horizontal_space()]
            .spacing(6)
            .align_y(Alignment::Center);

        if self.keep_open {
            let chip = button(
                row![
                    icon(ui_icons::LAYERS, 10.5, p.accent_text),
                    ui_text(s.chip_keep_open)
                        .font(UI_FONT_SEMIBOLD)
                        .size(ts.micro)
                        .line_height(ts.line_height)
                        .color(p.accent_text)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(3)
                .align_y(Alignment::Center),
            )
            .padding([3, 7])
            .style(ui_theme::icon_btn_style(p, true, false))
            .on_press(Message::ToggleKeepOpen);
            strip = strip.push(chip);
        }

        if self.settings.paused {
            let chip = button(
                row![
                    icon(ui_icons::PAUSE, 10.5, p.amber),
                    ui_text(s.chip_paused)
                        .font(UI_FONT_SEMIBOLD)
                        .size(ts.micro)
                        .line_height(ts.line_height)
                        .color(p.amber)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(3)
                .align_y(Alignment::Center),
            )
            .padding([3, 7])
            .style(ui_theme::pause_pill_btn_style(p, true))
            .on_press(Message::TogglePause);
            strip = strip.push(chip);
        }

        let filter_strip = container(strip)
            .padding(Padding {
                top: 0.0,
                right: 10.0,
                bottom: 6.0,
                left: 10.0,
            })
            .width(Length::Fill);

        if is_header_draggable(&self.settings.window_position_mode) {
            mouse_area(filter_strip)
                .on_press(Message::StartDrag)
                .interaction(iced::mouse::Interaction::Grab)
                .into()
        } else {
            filter_strip.into()
        }
    }

    /// Top-right overflow menu grouping low-frequency window controls (Keep Open, Pause, Settings, Updates).
    fn view_overflow_menu(&self) -> Element<'_, Message> {
        let p = self.palette;
        let ts = self.type_scale;
        let s = self.lang.strings();
        let paused = self.settings.paused;

        let keep_open_row = button(
            row![
                icon(
                    ui_icons::LAYERS,
                    13.5,
                    if self.keep_open {
                        p.accent_text
                    } else {
                        p.text_secondary
                    },
                ),
                ui_text(if self.keep_open {
                    s.tip_unpin_window
                } else {
                    s.tip_keep_open
                })
                .font(UI_FONT)
                .size(ts.label)
                .line_height(ts.line_height)
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
                horizontal_space(),
                if self.keep_open {
                    Element::from(icon(ui_icons::CHECK, 12.5, p.accent_text))
                } else {
                    Element::from(horizontal_space().width(0))
                },
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([7, 9])
        .width(Length::Fill)
        .style(ui_theme::menu_item_style(p, false))
        .on_press(Message::ToggleKeepOpen);

        let pause_row = button(
            row![
                icon(
                    if paused { ui_icons::PLAY } else { ui_icons::PAUSE },
                    13.5,
                    if paused { p.amber } else { p.text_secondary },
                ),
                ui_text(if paused { s.tip_resume } else { s.tip_pause })
                    .font(UI_FONT)
                    .size(ts.label)
                    .line_height(ts.line_height)
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
                horizontal_space(),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([7, 9])
        .width(Length::Fill)
        .style(ui_theme::menu_item_style(p, false))
        .on_press(Message::TogglePause);

        let settings_row = button(
            row![
                icon(ui_icons::SETTINGS, 13.5, p.text_secondary),
                ui_text(s.menu_settings)
                    .font(UI_FONT)
                    .size(ts.label)
                    .line_height(ts.line_height)
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
                horizontal_space(),
                ui_text("Ctrl+,")
                    .font(MONO_FONT)
                    .size(ts.micro)
                    .line_height(ts.line_height)
                    .color(p.text_muted),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([7, 9])
        .width(Length::Fill)
        .style(ui_theme::menu_item_style(p, false))
        .on_press(Message::OpenSettings);

        let update_row: Element<'_, Message> = match &self.update_state {
            UpdateState::Available(rel) => button(
                row![
                    icon(ui_icons::ARROW_UP, 13.5, p.accent_text),
                    ui_text(format!("v{}", rel.version))
                        .font(UI_FONT_SEMIBOLD)
                        .size(ts.label)
                        .line_height(ts.line_height)
                        .color(p.accent_text)
                        .shaping(text::Shaping::Advanced),
                    horizontal_space(),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([7, 9])
            .width(Length::Fill)
            .style(ui_theme::menu_item_style(p, false))
            .on_press(Message::InstallUpdate)
            .into(),
            UpdateState::Installing(_) | UpdateState::Checking => container(
                row![
                    icon(ui_icons::REFRESH, 13.5, p.text_muted),
                    ui_text(if matches!(self.update_state, UpdateState::Installing(_)) {
                        s.update_downloading
                    } else {
                        s.update_checking
                    })
                    .font(UI_FONT)
                    .size(ts.label)
                    .line_height(ts.line_height)
                    .color(p.text_muted)
                    .shaping(text::Shaping::Advanced),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([7, 9])
            .width(Length::Fill)
            .into(),
            UpdateState::Idle => button(
                row![
                    icon(ui_icons::REFRESH, 13.5, p.text_secondary),
                    ui_text(s.update_check_btn)
                        .font(UI_FONT)
                        .size(ts.label)
                        .line_height(ts.line_height)
                        .color(p.text_primary)
                        .shaping(text::Shaping::Advanced),
                    horizontal_space(),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([7, 9])
            .width(Length::Fill)
            .style(ui_theme::menu_item_style(p, false))
            .on_press(Message::CheckForUpdates)
            .into(),
        };

        let menu_card = mouse_area(
            container(
                column![
                    keep_open_row,
                    pause_row,
                    hairline(p),
                    settings_row,
                    update_row,
                ]
                .spacing(2)
                .width(Length::Fill),
            )
            .padding(6)
            .width(Length::Fixed(214.0))
            .style(ui_theme::sheet_style(p)),
        )
        .on_press(Message::Noop);

        mouse_area(
            container(menu_card)
                .padding(Padding {
                    top: 48.0,
                    right: 10.0,
                    bottom: 0.0,
                    left: 0.0,
                })
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(iced::alignment::Horizontal::Right)
                .align_y(iced::alignment::Vertical::Top)
                .style(move |_| container::Style {
                    background: Some(Background::Color(p.scrim)),
                    ..Default::default()
                }),
        )
        .on_press(Message::CloseOverflowMenu)
        .into()
    }

    /// Inline non-occluding status / Undo bar docked cleanly above footer (never blocks clicks).
    fn view_status_banner(&self) -> Option<Element<'_, Message>> {
        let p = self.palette;
        let ts = self.type_scale;
        let s = self.lang.strings();

        if self.pending_undo.is_some() {
            let bar = container(
                row![
                    ui_text(s.undo_deleted)
                        .font(UI_FONT)
                        .size(ts.caption)
                        .line_height(ts.line_height)
                        .color(p.text_primary)
                        .shaping(text::Shaping::Advanced),
                    horizontal_space(),
                    button(
                        row![
                            icon(ui_icons::UNDO, 12.0, Color::WHITE),
                            ui_text(s.undo_btn)
                                .font(UI_FONT)
                                .size(ts.caption)
                                .line_height(ts.line_height)
                                .color(Color::WHITE)
                                .shaping(text::Shaping::Advanced),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    )
                    .padding([4, 10])
                    .style(ui_theme::action_btn_style(p, true, false))
                    .on_press(Message::UndoDelete),
                ]
                .align_y(Alignment::Center),
            )
            .padding([6, 10])
            .width(Length::Fill)
            .style(ui_theme::status_bar_style(p, true));

            return Some(
                container(bar)
                    .padding(Padding {
                        top: 4.0,
                        right: 8.0,
                        bottom: 4.0,
                        left: 8.0,
                    })
                    .width(Length::Fill)
                    .into(),
            );
        }

        if let Some((_, ref msg)) = self.toast {
            let bar = container(
                ui_text(msg)
                    .font(UI_FONT)
                    .size(ts.caption)
                    .line_height(ts.line_height)
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([5, 10])
            .width(Length::Fill)
            .center_x(Length::Fill)
            .style(ui_theme::status_bar_style(p, false));

            return Some(
                container(bar)
                    .padding(Padding {
                        top: 3.0,
                        right: 8.0,
                        bottom: 3.0,
                        left: 8.0,
                    })
                    .width(Length::Fill)
                    .into(),
            );
        }

        if !self.session_pasted.is_empty() {
            let label = i18n::format_pasted_session(self.lang, self.session_pasted.len());
            let bar = container(
                row![
                    icon(ui_icons::CHECK, 12.5, p.success),
                    ui_text(label)
                        .font(UI_FONT)
                        .size(ts.caption)
                        .line_height(ts.line_height)
                        .color(p.text_primary)
                        .shaping(text::Shaping::Advanced),
                    horizontal_space(),
                    button(
                        ui_text(s.session_reset_btn)
                            .font(UI_FONT)
                            .size(ts.micro)
                            .line_height(ts.line_height)
                            .color(p.text_secondary)
                            .shaping(text::Shaping::Advanced),
                    )
                    .padding([3, 9])
                    .style(ui_theme::action_btn_style(p, false, false))
                    .on_press(Message::ClearPasteSession),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([5, 10])
            .width(Length::Fill)
            .style(ui_theme::status_bar_style(p, false));

            return Some(
                container(bar)
                    .padding(Padding {
                        top: 3.0,
                        right: 8.0,
                        bottom: 3.0,
                        left: 8.0,
                    })
                    .width(Length::Fill)
                    .into(),
            );
        }

        None
    }

    fn view_clip_list(&self) -> Element<'_, Message> {
        let p = self.palette;
        let ts = self.type_scale;
        let s = self.lang.strings();

        if let Some(ref err) = self.error {
            return container(
                column![
                    kind_badge_box(icon(ui_icons::ALERT_CIRCLE, 18.0, p.danger), p),
                    ui_text(s.load_error_title)
                        .font(UI_FONT_SEMIBOLD)
                        .size(ts.body)
                        .line_height(ts.line_height)
                        .color(p.danger)
                        .shaping(text::Shaping::Advanced),
                    ui_text(err)
                        .font(UI_FONT)
                        .size(ts.caption)
                        .line_height(ts.line_height)
                        .color(p.text_muted)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(7)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into();
        }

        if self.items.is_empty() {
            let (empty_icon, icon_col, title, desc) =
                if self.active_filter == FilterId::Pinned && self.query.is_empty() {
                    (ui_icons::PIN, p.amber, s.empty_pinned_title, s.empty_pinned_desc)
                } else if !self.query.is_empty() {
                    (
                        ui_icons::SEARCH,
                        p.accent_text,
                        s.empty_search_title,
                        s.empty_search_desc,
                    )
                } else {
                    (
                        ui_icons::CLIPBOARD,
                        p.text_secondary,
                        s.empty_history_title,
                        s.empty_history_desc,
                    )
                };
            let mut empty_col = column![
                kind_badge_box(icon(empty_icon, 18.0, icon_col), p),
                ui_text(title)
                    .font(UI_FONT_SEMIBOLD)
                    .size(ts.body)
                    .line_height(ts.line_height)
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
                ui_text(desc)
                    .font(UI_FONT)
                    .size(ts.caption)
                    .line_height(ts.line_height)
                    .color(p.text_muted)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_x(Alignment::Center);

            if !self.query.is_empty() {
                empty_col = empty_col.push(
                    container(
                        button(
                            ui_text(s.empty_clear_search_btn)
                                .font(UI_FONT)
                                .size(ts.caption)
                                .line_height(ts.line_height)
                                .shaping(text::Shaping::Advanced),
                        )
                        .padding([5, 12])
                        .style(ui_theme::action_btn_style(p, false, false))
                        .on_press(Message::ClearQuery),
                    )
                    .padding(Padding {
                        top: 6.0,
                        right: 0.0,
                        bottom: 0.0,
                        left: 0.0,
                    }),
                );
            } else if self.active_filter == FilterId::Pinned {
                empty_col = empty_col.push(
                    container(
                        button(
                            ui_text(s.filter_all)
                                .font(UI_FONT)
                                .size(ts.caption)
                                .line_height(ts.line_height)
                                .shaping(text::Shaping::Advanced),
                        )
                        .padding([5, 12])
                        .style(ui_theme::action_btn_style(p, false, false))
                        .on_press(Message::SelectFilter(FilterId::All)),
                    )
                    .padding(Padding {
                        top: 6.0,
                        right: 0.0,
                        bottom: 0.0,
                        left: 0.0,
                    }),
                );
            }

            return container(empty_col)
                .padding(20)
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into();
        }

        let split = (self.active_filter != FilterId::Pinned)
            .then(|| pinned_split_index(&self.items))
            .flatten();
        let mut rows: Vec<Element<'_, Message>> =
            Vec::with_capacity(self.items.len() + usize::from(split.is_some()));
        for (idx, item) in self.items.iter().enumerate() {
            if split == Some(idx) {
                rows.push(view_pinned_divider(self.palette));
            }
            rows.push(self.view_clip_row(idx, item));
        }

        scrollable(
            column(rows)
                .spacing(ROW_LIST_SPACING)
                .padding(Padding {
                    top: 4.0,
                    right: 8.0,
                    bottom: 6.0,
                    left: 8.0,
                })
                .width(Length::Fill),
        )
        .id(self.list_scroll_id.clone())
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(4)
                .margin(2)
                .scroller_width(4),
        ))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(ui_theme::thin_scrollbar_style(p))
        .into()
    }

    fn view_clip_row<'a>(&'a self, idx: usize, item: &'a ClipItem) -> Element<'a, Message> {
        let p = self.palette;
        let is_selected = idx == self.selected_index;
        let is_committed = self.committed_row.is_some_and(|(_, cid)| cid == item.id);
        let is_pasted = self.session_pasted.contains(&item.id);
        let is_next = !self.session_pasted.is_empty() && is_selected && !is_pasted;
        let s = self.lang.strings();

        // Left thumbnail / color swatch / kind icon badge.
        // IMPORTANT: Thumbnails are pre-cropped & rounded in RGBA during decode (`max_dim == 96`)
        // and drawn with `ContentFit::Contain` WITHOUT `.clip(true)`. In iced 0.13's `tiny-skia`
        // backend, nested `.clip(true)` or `ContentFit::Cover` inside a `scrollable` breaks clip
        // intersection and causes raster images to bleed over the footer.
        let mut has_thumb = false;
        let left_badge: Element<'a, Message> = {
            let thumb_path = if item.kind == ClipKind::Image {
                item.thumb_path.as_deref().or(item.blob_path.as_deref())
            } else if item.kind == ClipKind::File {
                item.thumb_path.as_deref()
            } else {
                None
            };
            if let Some(path) = thumb_path {
                let key = format!("96:{path}");
                if let Some(handle) = self.image_cache.get(&key) {
                    has_thumb = true;
                    container(
                        iced_image(handle.clone())
                            .width(Length::Fixed(34.0))
                            .height(Length::Fixed(34.0))
                            .content_fit(iced::ContentFit::Contain),
                    )
                    .width(Length::Fixed(34.0))
                    .height(Length::Fixed(34.0))
                    .into()
                } else {
                    kind_badge_box(icon(ui_icons::IMAGE, 16.0, p.text_muted), p)
                }
            } else if item.kind == ClipKind::Color {
                let swatch = parse_css_color(item.text_content.as_deref().unwrap_or(""))
                    .unwrap_or(p.accent);
                let dot = container(vertical_space().height(0))
                    .width(Length::Fixed(20.0))
                    .height(Length::Fixed(20.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(swatch)),
                        border: Border {
                            color: p.border_outer,
                            width: 1.0,
                            radius: 5.0.into(),
                        },
                        ..Default::default()
                    });
                container(dot)
                    .width(Length::Fixed(34.0))
                    .height(Length::Fixed(34.0))
                    .center_x(Length::Fixed(34.0))
                    .center_y(Length::Fixed(34.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(p.pill_bg)),
                        border: Border {
                            radius: 8.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    })
                    .into()
            } else {
                let bytes = match item.kind {
                    ClipKind::Code => ui_icons::CODE,
                    ClipKind::Link => ui_icons::LINK,
                    ClipKind::File => ui_icons::FOLDER,
                    ClipKind::Image => ui_icons::IMAGE,
                    _ => ui_icons::FILE_TEXT,
                };
                let (tile_bg, tile_fg) = ui_theme::kind_tile_colors(p, item.kind);
                container(icon(bytes, 16.5, tile_fg))
                    .width(Length::Fixed(34.0))
                    .height(Length::Fixed(34.0))
                    .center_x(Length::Fixed(34.0))
                    .center_y(Length::Fixed(34.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(tile_bg)),
                        border: Border {
                            radius: 8.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    })
                    .into()
            }
        };

        // Single-line title with width-aware, Thai-grapheme-safe truncation and match highlighting
        let ts = self.type_scale;
        let display_title = format_clip_title(item, self.lang);
        let max_title_px = if has_thumb {
            ROW_IMAGE_TITLE_MAX_PX
        } else {
            ROW_TITLE_MAX_PX
        };
        let title_indices: &[u32] = if display_title == item.preview_text {
            &item.match_indices
        } else {
            &[]
        };
        let title_widget: Element<'a, Message> = build_highlighted_text(
            &display_title,
            title_indices,
            matches!(item.kind, ClipKind::Code | ClipKind::Color),
            max_title_px,
            p,
            ts,
            is_pasted && !is_selected,
        );

        // Restrained metadata line: relative time + optional session status indicator
        let rel_time = i18n::format_relative_time(self.lang, item.updated_at);
        let meta_time = ui_text(rel_time)
            .font(UI_FONT)
            .size(ts.caption)
            .line_height(ts.line_height)
            .color(p.text_muted)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced);
        let meta_widget: Element<'a, Message> = if is_pasted {
            row![
                meta_time,
                ui_text("·")
                    .font(UI_FONT)
                    .size(ts.caption)
                    .line_height(ts.line_height)
                    .color(p.text_muted),
                icon(ui_icons::CHECK, 11.0, p.success),
                ui_text(s.badge_pasted)
                    .font(UI_FONT)
                    .size(ts.micro)
                    .line_height(ts.line_height)
                    .color(p.success)
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .into()
        } else if is_next {
            row![
                meta_time,
                ui_text("·")
                    .font(UI_FONT)
                    .size(ts.caption)
                    .line_height(ts.line_height)
                    .color(p.text_muted),
                container(
                    ui_text(s.badge_next)
                        .font(UI_FONT_SEMIBOLD)
                        .size(ts.micro)
                        .line_height(ts.line_height)
                        .color(p.accent_text)
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced),
                )
                .padding([1, 6])
                .style(move |_| container::Style {
                    background: Some(Background::Color(p.accent_soft)),
                    border: Border {
                        radius: 4.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            ]
            .spacing(5)
            .align_y(Alignment::Center)
            .into()
        } else {
            meta_time.into()
        };

        // Left-click pastes; Right-click opens Context Action Menu.
        let body_clickable = mouse_area(
            row![
                left_badge,
                column![title_widget, meta_widget]
                    .spacing(2)
                    .width(Length::Fill),
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        )
        .on_press(Message::PasteClip(item.id, false))
        .on_right_press(Message::OpenContextMenu(item.id));

        // Hover-revealed right slot with fixed width (zero horizontal reflow on hover):
        // - Hovered row: [Pin] + [More] action buttons
        // - Unhovered pinned row: quiet filled pin indicator (persistent state)
        // - Unhovered normal row: clean empty reserved slot
        let is_hovered = self.hovered_index == Some(idx);
        let right_content: Element<'a, Message> = if is_hovered {
            let pin_svg = if item.pinned {
                ui_icons::PIN_FILLED
            } else {
                ui_icons::PIN
            };
            let pin_color = if item.pinned {
                p.accent
            } else {
                p.text_secondary
            };
            let pin_btn = with_tooltip(
                button(icon(pin_svg, 14.5, pin_color))
                    .padding(6)
                    .style(ui_theme::icon_btn_style(p, false, false))
                    .on_press(Message::TogglePin(item.id)),
                if item.pinned {
                    s.tip_unpin_item
                } else {
                    s.tip_pin_item
                },
                tooltip::Position::Left,
                p,
                ts,
            );
            let more_btn = with_tooltip(
                button(icon(ui_icons::MORE, 14.5, p.text_secondary))
                    .padding(6)
                    .style(ui_theme::icon_btn_style(p, false, false))
                    .on_press(Message::OpenContextMenu(item.id)),
                s.tip_more_actions,
                tooltip::Position::Left,
                p,
                ts,
            );
            row![pin_btn, more_btn]
                .spacing(2)
                .align_y(Alignment::Center)
                .into()
        } else if idx < 9 {
            let ctrl_held = self.modifiers.control();
            let badge_fg = if ctrl_held {
                p.accent_text
            } else {
                p.text_muted
            };
            let badge_bg = if ctrl_held { p.accent_soft } else { p.pill_bg };
            let accel_badge = container(
                ui_text(format!("{}", idx + 1))
                    .font(MONO_FONT)
                    .size(ts.micro)
                    .line_height(ts.line_height)
                    .color(badge_fg),
            )
            .padding([2, 6])
            .style(move |_| container::Style {
                background: Some(Background::Color(badge_bg)),
                border: Border {
                    radius: 5.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            });
            if item.pinned {
                row![icon(ui_icons::PIN_FILLED, 13.0, p.accent), accel_badge]
                    .spacing(5)
                    .align_y(Alignment::Center)
                    .into()
            } else {
                accel_badge.into()
            }
        } else if item.pinned {
            container(icon(ui_icons::PIN_FILLED, 14.0, p.accent))
                .padding(6)
                .into()
        } else {
            vertical_space().height(0).into()
        };

        let right_slot = container(right_content)
            .width(Length::Fixed(ROW_RIGHT_SLOT_WIDTH))
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Center);

        mouse_area(
            container(
                row![body_clickable, right_slot]
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
            )
            .padding([7, 10])
            .width(Length::Fill)
            .style(ui_theme::clip_card_style(p, is_selected, is_committed)),
        )
        .on_enter(Message::HoverRow(idx))
        .on_move(move |_| Message::HoverRow(idx))
        .on_exit(Message::HoverExit(idx))
        .into()
    }

    /// Fixed-height unified footer slot (0px vertical layout shift):
    /// Arbitrates Undo (with 1Hz decay) > Toast > Paste Session > Live Quasimode (`Shift`/`Ctrl`) > Paused > Default.
    fn view_footer(&self) -> Element<'_, Message> {
        let p = self.palette;
        let ts = self.type_scale;
        let s = self.lang.strings();

        let slot = resolve_footer_slot(
            self.pending_undo.is_some(),
            self.toast.is_some(),
            !self.session_pasted.is_empty(),
            self.settings.paused,
            self.modifiers.shift(),
            self.modifiers.control() || self.modifiers.command(),
        );

        let content: Element<'_, Message> = match slot {
            FooterSlot::Undo => {
                let secs = self
                    .pending_undo
                    .as_ref()
                    .map(|u| u.remaining_secs)
                    .unwrap_or(0);
                let undo_label = format!("{} ({secs}s)", s.undo_btn);
                row![
                    ui_text(s.undo_deleted)
                        .font(UI_FONT)
                        .size(ts.micro)
                        .line_height(ts.line_height)
                        .color(p.text_primary)
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced),
                    horizontal_space(),
                    button(
                        row![
                            icon(ui_icons::UNDO, 11.0, Color::WHITE),
                            ui_text(undo_label)
                                .font(UI_FONT_SEMIBOLD)
                                .size(ts.micro)
                                .line_height(ts.line_height)
                                .color(Color::WHITE)
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    )
                    .padding([2, 8])
                    .style(ui_theme::action_btn_style(p, true, false))
                    .on_press(Message::UndoDelete),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .into()
            }
            FooterSlot::Toast => {
                let msg = self
                    .toast
                    .as_ref()
                    .map(|(_, m)| m.as_str())
                    .unwrap_or("");
                row![
                    icon(ui_icons::CHECK, 11.5, p.success),
                    ui_text(msg)
                        .font(UI_FONT_SEMIBOLD)
                        .size(ts.micro)
                        .line_height(ts.line_height)
                        .color(p.text_primary)
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced),
                    horizontal_space(),
                ]
                .spacing(5)
                .align_y(Alignment::Center)
                .into()
            }
            FooterSlot::PasteSession => {
                let label = i18n::format_pasted_session(self.lang, self.session_pasted.len());
                row![
                    icon(ui_icons::CHECK, 11.5, p.success),
                    ui_text(label)
                        .font(UI_FONT)
                        .size(ts.micro)
                        .line_height(ts.line_height)
                        .color(p.text_primary)
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced),
                    horizontal_space(),
                    button(
                        ui_text(s.session_reset_btn)
                            .font(UI_FONT)
                            .size(ts.micro)
                            .line_height(ts.line_height)
                            .color(p.text_secondary)
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced),
                    )
                    .padding([2, 8])
                    .style(ui_theme::action_btn_style(p, false, false))
                    .on_press(Message::ClearPasteSession),
                ]
                .spacing(5)
                .align_y(Alignment::Center)
                .into()
            }
            FooterSlot::ShiftPlain
            | FooterSlot::CtrlQuick
            | FooterSlot::Paused
            | FooterSlot::Default => {
                let (hint_text, hint_color, hint_font) = match slot {
                    FooterSlot::ShiftPlain => (s.footer_shift_plain, p.accent_text, UI_FONT_SEMIBOLD),
                    FooterSlot::CtrlQuick => (s.footer_ctrl_quick, p.accent_text, UI_FONT_SEMIBOLD),
                    FooterSlot::Paused => (s.footer_paused, p.amber, UI_FONT),
                    _ => (s.footer_shortcuts, p.text_muted, UI_FONT),
                };

                let mut footer_row = row![
                    ui_text(hint_text)
                        .font(hint_font)
                        .size(ts.micro)
                        .line_height(ts.line_height)
                        .color(hint_color)
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced),
                    horizontal_space(),
                ]
                .spacing(6)
                .align_y(Alignment::Center);

                match &self.update_state {
                    UpdateState::Available(rel) => {
                        let update_btn = button(
                            row![
                                icon(ui_icons::ARROW_UP, 11.5, Color::WHITE),
                                ui_text(format!("v{}", rel.version))
                                    .font(UI_FONT_SEMIBOLD)
                                    .size(ts.micro)
                                    .line_height(ts.line_height)
                                    .color(Color::WHITE)
                                    .shaping(text::Shaping::Advanced),
                            ]
                            .spacing(4)
                            .align_y(Alignment::Center),
                        )
                        .padding([2, 8])
                        .style(ui_theme::action_btn_style(p, true, false))
                        .on_press(Message::InstallUpdate);
                        footer_row = footer_row.push(update_btn);
                    }
                    UpdateState::Installing(_) => {
                        let busy_btn = button(
                            ui_text(s.update_downloading)
                                .font(UI_FONT_SEMIBOLD)
                                .size(ts.micro)
                                .line_height(ts.line_height)
                                .color(p.accent_text)
                                .shaping(text::Shaping::Advanced),
                        )
                        .padding([2, 8])
                        .style(ui_theme::action_btn_style(p, false, false));
                        footer_row = footer_row.push(busy_btn);
                    }
                    UpdateState::Idle | UpdateState::Checking => {}
                }

                footer_row.into()
            }
        };

        container(content)
            .padding([0, 12])
            .width(Length::Fill)
            .height(Length::Fixed(FOOTER_HEIGHT))
            .center_y(Length::Fixed(FOOTER_HEIGHT))
            .into()
    }

    /// Apple HIG Context Action Menu: progressive disclosure for secondary + destructive actions.
    fn view_context_menu<'a>(&'a self, item: &'a ClipItem) -> Element<'a, Message> {
        let p = self.palette;
        let ts = self.type_scale;
        let lang = self.lang;
        let s = lang.strings();
        let preview_title =
            truncate_single_line(&format_clip_title(item, lang), 248.0, ts.label, false);

        let header = row![
            column![
                ui_text(preview_title)
                    .font(UI_FONT)
                    .size(ts.label)
                    .line_height(ts.line_height)
                    .color(p.text_primary)
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced),
                ui_text(build_clip_meta_parts(item, lang).join(" · "))
                    .font(UI_FONT)
                    .size(ts.micro)
                    .line_height(ts.line_height)
                    .color(p.text_muted)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(1)
            .width(Length::Fill),
            button(icon(ui_icons::CLOSE, 12.5, p.text_secondary))
                .padding(6)
                .style(ui_theme::icon_btn_style(p, false, false))
                .on_press(Message::CloseContextMenu),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        let paste_hint =
            i18n::context_menu_paste_hint(lang, item.kind, self.settings.paste_as_plain_default);
        let mut menu_rows: Vec<Element<'a, Message>> = vec![
            header.into(),
            hairline(p),
            menu_action_row(
                ui_icons::EYE,
                s.menu_quicklook,
                "Space",
                s.menu_hint_quicklook,
                false,
                Message::OpenQuickLook(item.id),
                p,
                ts,
            ),
            menu_action_row(
                ui_icons::RETURN_LEFT,
                s.menu_paste_now,
                "Enter",
                paste_hint,
                false,
                Message::PasteClip(item.id, false),
                p,
                ts,
            ),
        ];

        if item.kind != ClipKind::Image {
            menu_rows.push(menu_action_row(
                ui_icons::TYPE_TEXT,
                s.menu_paste_plain,
                "⇧Enter",
                s.menu_hint_paste_plain,
                false,
                Message::PasteClip(item.id, true),
                p,
                ts,
            ));
        }

        menu_rows.push(menu_action_row(
            ui_icons::COPY,
            s.menu_copy_only,
            "",
            s.menu_hint_copy_only,
            false,
            Message::CopyOnly(item.id, false),
            p,
            ts,
        ));

        let is_json = looks_like_json(item.text_content.as_deref());
        let is_link = item.kind == ClipKind::Link;
        if is_json || is_link {
            menu_rows.push(hairline(p));
            if is_json {
                menu_rows.push(menu_action_row(
                    ui_icons::BRACES,
                    s.menu_format_json,
                    "",
                    s.menu_hint_format_json,
                    false,
                    Message::TransformPaste(item.id, "format_json"),
                    p,
                    ts,
                ));
            }
            if is_link {
                menu_rows.push(menu_action_row(
                    ui_icons::LINK,
                    s.menu_strip_utm,
                    "",
                    s.menu_hint_strip_utm,
                    false,
                    Message::TransformPaste(item.id, "strip_tracking_url"),
                    p,
                    ts,
                ));
            }
        }

        menu_rows.push(hairline(p));
        menu_rows.push(menu_action_row(
            if item.pinned {
                ui_icons::PIN_OFF
            } else {
                ui_icons::PIN
            },
            if item.pinned { s.menu_unpin } else { s.menu_pin },
            "Ctrl+P",
            if item.pinned {
                s.menu_hint_unpin
            } else {
                s.menu_hint_pin
            },
            false,
            Message::TogglePin(item.id),
            p,
            ts,
        ));

        if self.session_pasted.contains(&item.id) {
            menu_rows.push(menu_action_row(
                ui_icons::UNDO,
                s.menu_unmark_pasted,
                "",
                s.menu_hint_unmark_pasted,
                false,
                Message::UnmarkPasted(item.id),
                p,
                ts,
            ));
        }

        // Destructive action clearly separated by hairline + Apple red styling (Undoable via Ctrl+Z)
        menu_rows.push(hairline(p));
        menu_rows.push(menu_action_row(
            ui_icons::TRASH,
            s.menu_delete,
            "Del",
            s.menu_hint_delete,
            true,
            Message::DeleteClip(item.id),
            p,
            ts,
        ));

        // Contextual footer hint slot (fixed height => zero layout shift, zero occlusion, zero shadow)
        let active_hint = self.hovered_menu_hint.unwrap_or(s.menu_hint_default);
        menu_rows.push(hairline(p));
        menu_rows.push(
            container(
                ui_text(active_hint)
                    .size(ts.micro)
                    .line_height(ts.line_height)
                    .color(if self.hovered_menu_hint.is_some() {
                        p.text_secondary
                    } else {
                        p.text_muted
                    }),
            )
            .padding([3, 6])
            .width(Length::Fill)
            .height(Length::Fixed((32.0 * ts.factor).round()))
            .align_y(Alignment::Center)
            .into(),
        );

        let card = mouse_area(
            container(column(menu_rows).spacing(4).width(Length::Fill))
                .padding(10)
                .width(Length::Fixed(274.0))
                .style(ui_theme::sheet_style(p)),
        )
        .on_press(Message::Noop);

        mouse_area(
            container(card)
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(p.scrim)),
                    border: Border {
                        radius: 8.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
        )
        .on_press(Message::CloseContextMenu)
        .into()
    }

    fn view_quicklook_modal<'a>(&'a self, item: &'a ClipItem) -> Element<'a, Message> {
        let p = self.palette;
        let ts = self.type_scale;
        let lang = self.lang;
        let s = lang.strings();
        let mut meta_parts = Vec::with_capacity(4);
        if let Some(app) = clean_app_name(item.source_app.as_deref()) {
            meta_parts.push(app);
        }
        meta_parts.push(i18n::format_relative_time(lang, item.updated_at));
        if item.byte_size > 0 {
            meta_parts.push(format_bytes(item.byte_size as u64));
        }
        if let (Some(w), Some(h)) = (item.image_width, item.image_height) {
            meta_parts.push(format!("{w}×{h}"));
        }
        let meta = truncate_single_line(&meta_parts.join(" · "), 248.0, ts.caption, false);

        // Header: Metadata + Pin + Close (Delete is spatially isolated in the footer bar!)
        let header = row![
            ui_text(meta)
                .font(UI_FONT)
                .size(ts.caption)
                .line_height(ts.line_height)
                .color(p.text_secondary)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
            horizontal_space(),
            button(icon(
                if item.pinned {
                    ui_icons::PIN_FILLED
                } else {
                    ui_icons::PIN
                },
                13.0,
                if item.pinned { p.amber } else { p.text_secondary }
            ))
            .padding(5)
            .style(ui_theme::icon_btn_style(p, item.pinned, false))
            .on_press(Message::TogglePin(item.id)),
            button(icon(ui_icons::CLOSE, 13.0, p.text_secondary))
                .padding(5)
                .style(ui_theme::icon_btn_style(p, false, false))
                .on_press(Message::CloseTopOverlay),
        ]
        .spacing(4)
        .align_y(Alignment::Center);

        let body_content: Element<'a, Message> = if item.kind == ClipKind::Color {
            let val = item.text_content.as_deref().unwrap_or("").trim();
            let swatch = parse_css_color(val).unwrap_or(p.accent);
            container(
                column![
                    container(vertical_space().height(0))
                        .width(Length::Fixed(148.0))
                        .height(Length::Fixed(94.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(swatch)),
                            border: Border {
                                color: p.border_outer,
                                width: 1.0,
                                radius: 10.0.into(),
                            },
                            ..Default::default()
                        }),
                    ui_text(val)
                        .font(MONO_FONT)
                        .size(ts.heading)
                        .color(p.text_primary),
                ]
                .spacing(10)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .center_x(Length::Fill)
            .padding(20)
            .into()
        } else if let Some(path) = preview_image_path(item) {
            let key = format!("720:{path}");
            let thumb_fallback = if self.image_failed.contains(&key) {
                item.thumb_path
                    .as_deref()
                    .and_then(|tp| self.image_cache.get(&format!("96:{tp}")))
            } else {
                None
            };
            if let Some(handle) = self.image_cache.get(&key).or(thumb_fallback) {
                container(
                    iced_image(handle.clone())
                        .width(Length::Fill)
                        .content_fit(iced::ContentFit::Contain),
                )
                .width(Length::Fill)
                .center_x(Length::Fill)
                .into()
            } else if self.image_failed.contains(&key) {
                let fallback_text = item.text_content.as_deref().unwrap_or(&item.preview_text);
                container(
                    ui_text(fallback_text)
                        .font(UI_FONT)
                        .size(ts.label)
                        .line_height(ts.line_height)
                        .color(p.text_muted)
                        .shaping(text::Shaping::Advanced),
                )
                .padding(14)
                .width(Length::Fill)
                .into()
            } else {
                container(
                    ui_text(s.quicklook_loading_image)
                        .font(UI_FONT)
                        .size(ts.label)
                        .line_height(ts.line_height)
                        .color(p.text_muted)
                        .shaping(text::Shaping::Advanced),
                )
                .padding(20)
                .center_x(Length::Fill)
                .into()
            }
        } else {
            let content = item.text_content.as_deref().unwrap_or(&item.preview_text);
            let font = if item.kind == ClipKind::Code {
                MONO_FONT
            } else {
                UI_FONT
            };
            container(
                ui_text(content)
                    .font(font)
                    .size(if item.kind == ClipKind::Code {
                        ts.code
                    } else {
                        ts.body
                    })
                    .line_height(ts.line_height)
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding(10)
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(p.code_bg)),
                border: Border {
                    radius: 8.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
        };

        let mut actions = row![
            button(
                row![
                    icon(ui_icons::RETURN_LEFT, 12.0, Color::WHITE),
                    ui_text(s.quicklook_paste_now)
                        .font(UI_FONT_SEMIBOLD)
                        .size(ts.caption)
                        .line_height(ts.line_height)
                        .color(Color::WHITE)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([6, 10])
            .style(ui_theme::action_btn_style(p, true, false))
            .on_press(Message::PasteClip(item.id, false)),
        ]
        .spacing(5)
        .align_y(Alignment::Center);

        if item.kind != ClipKind::Image {
            actions = actions.push(
                button(
                    ui_text(s.quicklook_plain)
                        .font(UI_FONT)
                        .size(ts.caption)
                        .line_height(ts.line_height)
                        .shaping(text::Shaping::Advanced),
                )
                .padding([6, 8])
                .style(ui_theme::action_btn_style(p, false, false))
                .on_press(Message::PasteClip(item.id, true)),
            );
        }

        actions = actions.push(
            button(
                row![
                    icon(ui_icons::COPY, 12.0, p.text_primary),
                    ui_text(s.quicklook_copy)
                        .font(UI_FONT)
                        .size(ts.caption)
                        .line_height(ts.line_height)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([6, 8])
            .style(ui_theme::action_btn_style(p, false, false))
            .on_press(Message::CopyOnly(item.id, false)),
        );

        if looks_like_json(item.text_content.as_deref()) {
            actions = actions.push(
                button(
                    ui_text(s.quicklook_json)
                        .font(UI_FONT)
                        .size(ts.caption)
                        .line_height(ts.line_height)
                        .shaping(text::Shaping::Advanced),
                )
                .padding([6, 8])
                .style(ui_theme::action_btn_style(p, false, false))
                .on_press(Message::TransformPaste(item.id, "format_json")),
            );
        }

        if item.kind == ClipKind::Link {
            actions = actions.push(
                button(
                    ui_text(s.quicklook_strip_utm)
                        .font(UI_FONT)
                        .size(ts.caption)
                        .line_height(ts.line_height)
                        .shaping(text::Shaping::Advanced),
                )
                .padding([6, 8])
                .style(ui_theme::action_btn_style(p, false, false))
                .on_press(Message::TransformPaste(item.id, "strip_tracking_url")),
            );
        }

        // Push destructive Delete to the far right, isolated from Paste & Close
        actions = actions.push(horizontal_space()).push(
            button(icon(ui_icons::TRASH, 13.0, p.danger))
                .padding(6)
                .style(ui_theme::icon_btn_style(p, false, true))
                .on_press(Message::DeleteClip(item.id)),
        );

        let nav_hint = ui_text(s.quicklook_nav_hint)
            .font(UI_FONT)
            .size(ts.micro)
            .line_height(ts.line_height)
            .color(p.text_muted)
            .shaping(text::Shaping::Advanced);

        let sheet = mouse_area(
            container(
                column![
                    header,
                    hairline(p),
                    scrollable(
                        container(body_content)
                            .padding(Padding {
                                top: 0.0,
                                right: 10.0,
                                bottom: 0.0,
                                left: 0.0,
                            })
                            .width(Length::Fill),
                    )
                    .id(self.quicklook_scroll_id.clone())
                    .direction(scrollable::Direction::Vertical(
                        scrollable::Scrollbar::new()
                            .width(4)
                            .margin(2)
                            .scroller_width(4),
                    ))
                    .height(Length::Fill)
                    .width(Length::Fill)
                    .style(ui_theme::thin_scrollbar_style(p)),
                    hairline(p),
                    actions,
                    container(nav_hint)
                        .width(Length::Fill)
                        .center_x(Length::Fill),
                ]
                .spacing(7)
                .width(Length::Fill)
                .height(Length::Fill),
            )
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(ui_theme::sheet_style(p)),
        )
        .on_press(Message::Noop);

        mouse_area(
            container(sheet)
                .padding([16, 10])
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(p.scrim)),
                    border: Border {
                        radius: 8.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
        )
        .on_press(Message::CloseTopOverlay)
        .into()
    }

    fn view_settings_modal(&self) -> Element<'_, Message> {
        let p = self.palette;
        let ts = self.type_scale;
        let lang = self.lang;
        let s = lang.strings();

        let header = row![
            ui_text(s.settings_title)
                .font(UI_FONT_SEMIBOLD)
                .size(ts.heading)
                .line_height(ts.line_height)
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            horizontal_space(),
            button(icon(ui_icons::CLOSE, 14.0, p.text_secondary))
                .padding(6)
                .style(ui_theme::icon_btn_style(p, false, false))
                .on_press(Message::CloseTopOverlay),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        let pos_mode = PosModeChoice::from_str(&self.settings_draft.window_position_mode);
        let pos_extra: Element<'_, Message> = match pos_mode {
            PosModeChoice::Fixed => {
                let anchor_opts: Vec<LocalizedOption<AnchorChoice>> = AnchorChoice::ALL
                    .iter()
                    .map(|&a| LocalizedOption::new(a, a.label(lang)))
                    .collect();
                let anchor_cur = AnchorChoice::from_str(&self.settings_draft.fixed_anchor);
                setting_row_widget(
                    s.setting_anchor_title,
                    s.setting_anchor_hint,
                    ui_pick_list(
                        anchor_opts,
                        Some(LocalizedOption::new(anchor_cur, anchor_cur.label(lang))),
                        |opt| Message::SetAnchor(opt.value),
                    )
                    .font(UI_FONT)
                    .text_size(ts.label)
                    .text_shaping(text::Shaping::Advanced)
                    .style(ui_theme::pick_list_style(p))
                    .menu_style(ui_theme::pick_menu_style(p)),
                    p,
                    ts,
                )
            }
            PosModeChoice::Free => setting_row_widget(
                s.setting_reset_pos_title,
                s.setting_reset_pos_hint,
                button(
                    ui_text(s.setting_reset_pos_btn)
                        .font(UI_FONT)
                        .size(ts.caption)
                        .line_height(ts.line_height)
                        .shaping(text::Shaping::Advanced),
                )
                .padding([5, 10])
                .style(ui_theme::action_btn_style(p, false, false))
                .on_press(Message::ResetWindowPos),
                p,
                ts,
            ),
            PosModeChoice::Cursor => vertical_space().height(0).into(),
        };

        let confirming = self
            .confirm_clear_until
            .is_some_and(|t| Instant::now() < t);

        let stats_summary = match (&self.metrics, &self.proc_mem) {
            (Some(m), Some(mem)) => i18n::format_stats_summary(
                lang,
                m.total_items,
                m.pinned_items,
                &format_bytes(m.blob_bytes),
                Some(mem.total_private_ws_bytes as f64 / 1_048_576.0),
            ),
            (Some(m), None) => i18n::format_stats_summary(
                lang,
                m.total_items,
                m.pinned_items,
                &format_bytes(m.blob_bytes),
                None,
            ),
            _ => s.stats_loading.to_string(),
        };

        // Apple System Settings style inset grouped sections
        let general_section = settings_group(
            s.settings_group_general,
            column![
                setting_toggle_row(
                    s.setting_pause_title,
                    s.setting_pause_hint,
                    self.settings_draft.paused,
                    Message::SetPausedDraft,
                    p,
                    ts,
                ),
                setting_toggle_row(
                    s.setting_autostart_title,
                    s.setting_autostart_hint,
                    self.settings_draft.launch_at_startup,
                    Message::SetLaunchAtStartup,
                    p,
                    ts,
                ),
                setting_toggle_row(
                    s.setting_win_v_title,
                    s.setting_win_v_hint,
                    self.settings_draft.intercept_win_v,
                    Message::SetInterceptWinV,
                    p,
                    ts,
                ),
                setting_toggle_row(
                    s.setting_plain_default_title,
                    s.setting_plain_default_hint,
                    self.settings_draft.paste_as_plain_default,
                    Message::SetPastePlainDefault,
                    p,
                    ts,
                ),
                setting_toggle_row(
                    s.setting_keep_open_after_paste_title,
                    s.setting_keep_open_after_paste_hint,
                    self.settings_draft.keep_open_after_paste,
                    Message::SetKeepOpenAfterPaste,
                    p,
                    ts,
                ),
            ]
            .spacing(10),
            p,
            ts,
        );

        let lang_opts: Vec<LocalizedOption<LanguageChoice>> = LanguageChoice::ALL
            .iter()
            .map(|&l| LocalizedOption::new(l, l.label(lang)))
            .collect();
        let lang_cur = LanguageChoice::from_str(&self.settings_draft.language);

        let font_opts: Vec<LocalizedOption<FontSizeChoice>> = FontSizeChoice::ALL
            .iter()
            .map(|&f| LocalizedOption::new(f, f.label(lang)))
            .collect();
        let font_cur = FontSizeChoice::from_str(&self.settings_draft.font_size);

        let theme_opts: Vec<LocalizedOption<ThemeChoice>> = ThemeChoice::ALL
            .iter()
            .map(|&t| LocalizedOption::new(t, t.label(lang)))
            .collect();
        let theme_cur = ThemeChoice::from_str(&self.settings_draft.theme);

        let pos_opts: Vec<LocalizedOption<PosModeChoice>> = PosModeChoice::ALL
            .iter()
            .map(|&m| LocalizedOption::new(m, m.label(lang)))
            .collect();

        let appearance_section = settings_group(
            s.settings_group_appearance,
            column![
                setting_row_widget(
                    s.setting_language_title,
                    s.setting_language_hint,
                    ui_pick_list(
                        lang_opts,
                        Some(LocalizedOption::new(lang_cur, lang_cur.label(lang))),
                        |opt| Message::SetLanguage(opt.value),
                    )
                    .font(UI_FONT)
                    .text_size(ts.label)
                    .text_shaping(text::Shaping::Advanced)
                    .style(ui_theme::pick_list_style(p))
                    .menu_style(ui_theme::pick_menu_style(p)),
                    p,
                    ts,
                ),
                setting_row_widget(
                    s.setting_font_size_title,
                    s.setting_font_size_hint,
                    ui_pick_list(
                        font_opts,
                        Some(LocalizedOption::new(font_cur, font_cur.label(lang))),
                        |opt| Message::SetFontSize(opt.value),
                    )
                    .font(UI_FONT)
                    .text_size(ts.label)
                    .text_shaping(text::Shaping::Advanced)
                    .style(ui_theme::pick_list_style(p))
                    .menu_style(ui_theme::pick_menu_style(p)),
                    p,
                    ts,
                ),
                setting_row_widget(
                    s.setting_theme_title,
                    s.setting_theme_hint,
                    ui_pick_list(
                        theme_opts,
                        Some(LocalizedOption::new(theme_cur, theme_cur.label(lang))),
                        |opt| Message::SetTheme(opt.value),
                    )
                    .font(UI_FONT)
                    .text_size(ts.label)
                    .text_shaping(text::Shaping::Advanced)
                    .style(ui_theme::pick_list_style(p))
                    .menu_style(ui_theme::pick_menu_style(p)),
                    p,
                    ts,
                ),
                setting_row_widget(
                    s.setting_pos_mode_title,
                    s.setting_pos_mode_hint,
                    ui_pick_list(
                        pos_opts,
                        Some(LocalizedOption::new(pos_mode, pos_mode.label(lang))),
                        |opt| Message::SetPosMode(opt.value),
                    )
                    .font(UI_FONT)
                    .text_size(ts.label)
                    .text_shaping(text::Shaping::Advanced)
                    .style(ui_theme::pick_list_style(p))
                    .menu_style(ui_theme::pick_menu_style(p)),
                    p,
                    ts,
                ),
                pos_extra,
                setting_toggle_row(
                    s.setting_taskbar_title,
                    s.setting_taskbar_hint,
                    self.settings_draft.show_in_taskbar,
                    Message::SetShowInTaskbar,
                    p,
                    ts,
                ),
            ]
            .spacing(10),
            p,
            ts,
        );

        let retention_opts: Vec<LocalizedOption<RetentionChoice>> = RetentionChoice::ALL
            .iter()
            .map(|&r| LocalizedOption::new(r, r.label(lang)))
            .collect();
        let retention_cur = RetentionChoice::from_hours(self.settings_draft.retention_hours);

        let privacy_section = settings_group(
            s.settings_group_privacy,
            column![
                setting_row_widget(
                    s.setting_retention_title,
                    s.setting_retention_hint,
                    ui_pick_list(
                        retention_opts,
                        Some(LocalizedOption::new(
                            retention_cur,
                            retention_cur.label(lang)
                        )),
                        |opt| Message::SetRetention(opt.value),
                    )
                    .font(UI_FONT)
                    .text_size(ts.label)
                    .text_shaping(text::Shaping::Advanced)
                    .style(ui_theme::pick_list_style(p))
                    .menu_style(ui_theme::pick_menu_style(p)),
                    p,
                    ts,
                ),
                setting_row_widget(
                    s.setting_max_history_title,
                    s.setting_max_history_hint,
                    text_input("5000", &self.max_history_text)
                        .on_input(Message::SetMaxHistory)
                        .font(UI_FONT)
                        .size(ts.label)
                        .width(Length::Fixed(86.0))
                        .padding([5, 8])
                        .style(ui_theme::field_input_style(p)),
                    p,
                    ts,
                ),
                column![
                    ui_text(s.setting_excluded_title)
                        .font(UI_FONT)
                        .size(ts.label)
                        .line_height(ts.line_height)
                        .color(p.text_primary)
                        .shaping(text::Shaping::Advanced),
                    ui_text(s.setting_excluded_hint)
                        .font(UI_FONT)
                        .size(ts.micro)
                        .line_height(ts.line_height)
                        .color(p.text_muted)
                        .shaping(text::Shaping::Advanced),
                    if self.settings_draft.excluded_apps.is_empty() {
                        Element::from(
                            ui_text(s.setting_excluded_empty)
                                .font(UI_FONT)
                                .size(ts.caption)
                                .line_height(ts.line_height)
                                .color(p.text_muted)
                                .shaping(text::Shaping::Advanced),
                        )
                    } else {
                        let token_rows = pack_tokens_into_rows(
                            &self.settings_draft.excluded_apps,
                            EXCLUDED_TOKEN_MAX_ROW_PX,
                        );
                        let row_els: Vec<Element<'_, Message>> = token_rows
                            .into_iter()
                            .map(|items| {
                                let pills: Vec<Element<'_, Message>> = items
                                    .into_iter()
                                    .map(|(idx, label)| {
                                        container(
                                            row![
                                                ui_text(label)
                                                    .font(UI_FONT)
                                                    .size(ts.caption)
                                                    .line_height(ts.line_height)
                                                    .color(p.text_primary)
                                                    .shaping(text::Shaping::Advanced),
                                                button(icon(ui_icons::CLOSE, 9.5, p.text_muted))
                                                    .padding(3)
                                                    .style(ui_theme::token_remove_btn_style(p))
                                                    .on_press(Message::RemoveExcludedApp(idx)),
                                            ]
                                            .spacing(4)
                                            .align_y(Alignment::Center),
                                        )
                                        .padding([3, 7])
                                        .style(ui_theme::token_pill_style(p))
                                        .into()
                                    })
                                    .collect();
                                row(pills).spacing(6).align_y(Alignment::Center).into()
                            })
                            .collect();
                        column(row_els).spacing(6).width(Length::Fill).into()
                    },
                    row![
                        text_input(s.setting_excluded_placeholder, &self.excluded_input)
                            .on_input(Message::ExcludedInputChanged)
                            .on_submit(Message::AddExcludedApp)
                            .font(UI_FONT)
                            .size(ts.label)
                            .padding([6, 8])
                            .width(Length::Fill)
                            .style(ui_theme::field_input_style(p)),
                        button(
                            ui_text(s.setting_excluded_add)
                                .font(UI_FONT_SEMIBOLD)
                                .size(ts.caption)
                                .line_height(ts.line_height)
                                .shaping(text::Shaping::Advanced),
                        )
                        .padding([6, 10])
                        .style(ui_theme::action_btn_style(p, false, false))
                        .on_press(Message::AddExcludedApp),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                ]
                .spacing(6)
                .width(Length::Fill),
            ]
            .spacing(8),
            p,
            ts,
        );

        let danger_section = settings_group(
            s.settings_group_data,
            column![
                setting_row_widget(
                    s.setting_clear_title,
                    s.setting_clear_hint,
                    button(
                        ui_text(if confirming {
                            s.setting_clear_confirm
                        } else {
                            s.setting_clear_btn
                        })
                        .font(UI_FONT)
                        .size(ts.caption)
                        .line_height(ts.line_height)
                        .shaping(text::Shaping::Advanced),
                    )
                    .padding([5, 10])
                    .style(ui_theme::action_btn_style(p, false, confirming))
                    .on_press(Message::ClickClearUnpinned),
                    p,
                    ts,
                ),
                row![
                    ui_text(stats_summary)
                        .font(UI_FONT)
                        .size(ts.micro)
                        .line_height(ts.line_height)
                        .color(p.text_muted)
                        .shaping(text::Shaping::Advanced),
                    horizontal_space(),
                    button(icon(ui_icons::REFRESH, 11.5, p.text_secondary))
                        .padding(4)
                        .style(ui_theme::icon_btn_style(p, false, false))
                        .on_press(Message::RefreshMemory),
                ]
                .align_y(Alignment::Center),
            ]
            .spacing(10),
            p,
            ts,
        );

        let active_section = match self.settings_tab {
            SettingsTab::General => general_section,
            SettingsTab::Appearance => appearance_section,
            SettingsTab::Privacy => privacy_section,
            SettingsTab::Data => danger_section,
        };

        let tabs = [
            (SettingsTab::General, s.settings_tab_general),
            (SettingsTab::Appearance, s.settings_tab_appearance),
            (SettingsTab::Privacy, s.settings_tab_privacy),
            (SettingsTab::Data, s.settings_tab_data),
        ];
        let tab_buttons: Vec<Element<'_, Message>> = tabs
            .into_iter()
            .map(|(tab, label)| {
                let active = self.settings_tab == tab;
                button(
                    container(
                        ui_text(label)
                            .font(if active { UI_FONT_SEMIBOLD } else { UI_FONT })
                            .size(ts.micro)
                            .line_height(ts.line_height)
                            .color(if active {
                                p.accent_text
                            } else {
                                p.text_secondary
                            })
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced),
                    )
                    .width(Length::Fill)
                    .center_x(Length::Fill),
                )
                .width(Length::Fill)
                .padding([5, 4])
                .style(ui_theme::nav_tab_btn_style(p, active))
                .on_press(Message::SelectSettingsTab(tab))
                .into()
            })
            .collect();
        let tab_bar = container(row(tab_buttons).spacing(2).width(Length::Fill))
            .padding(3)
            .width(Length::Fill)
            .style(ui_theme::segmented_track_style(p));

        let body = scrollable(
            column![active_section]
                .spacing(10)
                .padding(Padding {
                    top: 2.0,
                    right: 10.0,
                    bottom: 4.0,
                    left: 2.0,
                })
                .width(Length::Fill),
        )
        .id(self.settings_scroll_id.clone())
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(4)
                .margin(2)
                .scroller_width(4),
        ))
        .height(Length::Fill)
        .width(Length::Fill)
        .style(ui_theme::thin_scrollbar_style(p));

        let version_control: Element<'_, Message> = match &self.update_state {
            UpdateState::Available(rel) => button(
                row![
                    icon(ui_icons::ARROW_UP, 12.0, Color::WHITE),
                    ui_text(format!("v{}", rel.version))
                        .font(UI_FONT_SEMIBOLD)
                        .size(ts.caption)
                        .line_height(ts.line_height)
                        .color(Color::WHITE)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([5, 9])
            .style(ui_theme::action_btn_style(p, true, false))
            .on_press(Message::InstallUpdate)
            .into(),
            UpdateState::Installing(_) => ui_text(s.update_downloading)
                .font(UI_FONT)
                .size(ts.caption)
                .line_height(ts.line_height)
                .color(p.accent_text)
                .shaping(text::Shaping::Advanced)
                .into(),
            UpdateState::Checking => ui_text(format!("v{} · {}", updater::CURRENT_VERSION, s.update_checking))
                .font(UI_FONT)
                .size(ts.caption)
                .line_height(ts.line_height)
                .color(p.text_muted)
                .shaping(text::Shaping::Advanced)
                .into(),
            UpdateState::Idle => button(
                ui_text(format!("v{} · {}", updater::CURRENT_VERSION, s.update_check_btn))
                    .font(UI_FONT)
                    .size(ts.caption)
                    .line_height(ts.line_height)
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([5, 8])
            .style(ui_theme::action_btn_style(p, false, false))
            .on_press(Message::CheckForUpdates)
            .into(),
        };

        let footer = row![
            version_control,
            horizontal_space(),
            button(
                ui_text(s.settings_cancel)
                    .font(UI_FONT)
                    .size(ts.label)
                    .line_height(ts.line_height)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([6, 12])
            .style(ui_theme::action_btn_style(p, false, false))
            .on_press(Message::CloseTopOverlay),
            button(
                ui_text(s.settings_save)
                    .font(UI_FONT_SEMIBOLD)
                    .size(ts.label)
                    .line_height(ts.line_height)
                    .color(Color::WHITE)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([6, 14])
            .style(ui_theme::action_btn_style(p, true, false))
            .on_press(Message::SaveSettings),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mut content_col = column![header, tab_bar, body];
        if let Some(status_bar) = self.view_status_banner() {
            content_col = content_col.push(status_bar);
        }
        content_col = content_col.push(hairline(p)).push(footer);

        container(
            content_col
                .spacing(8)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(ui_theme::shell_style(p))
        .into()
    }
}

fn hairline<'a>(p: Palette) -> Element<'a, Message> {
    container(vertical_space().height(1))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(p.border_hairline)),
            ..Default::default()
        })
        .into()
}

fn settings_group<'a>(
    title: &'a str,
    content: impl Into<Element<'a, Message>>,
    p: Palette,
    ts: TypeScale,
) -> Element<'a, Message> {
    column![
        ui_text(title)
            .font(UI_FONT_SEMIBOLD)
            .size(ts.caption)
            .line_height(ts.line_height)
            .color(p.text_muted)
            .shaping(text::Shaping::Advanced),
        container(content)
            .padding(10)
            .width(Length::Fill)
            .style(ui_theme::grouped_section_style(p)),
    ]
    .spacing(5)
    .width(Length::Fill)
    .into()
}

fn menu_action_row<'a>(
    svg_bytes: &'static [u8],
    label: &'a str,
    shortcut: &'a str,
    hint: &'static str,
    danger: bool,
    on_press: Message,
    p: Palette,
    ts: TypeScale,
) -> Element<'a, Message> {
    let fg = if danger { p.danger } else { p.text_primary };
    let icon_col = if danger { p.danger } else { p.text_secondary };
    let mut r = row![
        icon(svg_bytes, 13.5, icon_col),
        ui_text(label)
            .font(UI_FONT)
            .size(ts.label)
            .line_height(ts.line_height)
            .color(fg)
            .shaping(text::Shaping::Advanced),
        horizontal_space(),
    ]
    .spacing(9)
    .align_y(Alignment::Center);

    if !shortcut.is_empty() {
        r = r.push(
            ui_text(shortcut)
                .font(MONO_FONT)
                .size(ts.micro)
                .color(if danger { p.danger } else { p.text_muted }),
        );
    }

    mouse_area(
        button(r)
            .padding([6, 8])
            .width(Length::Fill)
            .style(ui_theme::menu_item_style(p, danger))
            .on_press(on_press),
    )
    .on_enter(Message::MenuHintEnter(hint))
    .on_exit(Message::MenuHintExit(hint))
    .into()
}

fn kind_badge_box<'a>(
    child: impl Into<Element<'a, Message>>,
    p: Palette,
) -> Element<'a, Message> {
    container(child)
        .width(Length::Fixed(34.0))
        .height(Length::Fixed(34.0))
        .center_x(Length::Fixed(34.0))
        .center_y(Length::Fixed(34.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(p.elevated)),
            border: Border {
                color: p.border_hairline,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn setting_toggle_row<'a>(
    title: &'a str,
    hint: &'a str,
    value: bool,
    on_toggle: fn(bool) -> Message,
    p: Palette,
    ts: TypeScale,
) -> Element<'a, Message> {
    setting_row_widget(
        title,
        hint,
        toggler(value)
            .on_toggle(on_toggle)
            .size(18.0)
            .style(ui_theme::apple_toggler_style(p)),
        p,
        ts,
    )
}

fn setting_row_widget<'a>(
    title: &'a str,
    hint: &str,
    control: impl Into<Element<'a, Message>>,
    p: Palette,
    ts: TypeScale,
) -> Element<'a, Message> {
    row![
        column![
            ui_text(title)
                .font(UI_FONT)
                .size(ts.label)
                .line_height(ts.line_height)
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            ui_text(hint.to_string())
                .font(UI_FONT)
                .size(ts.micro)
                .line_height(ts.line_height)
                .color(p.text_muted)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(2)
        .width(Length::Fill),
        control.into(),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

/// Returns `true` for zero-advance-width combining marks (Thai upper/lower vowels, tone marks,
/// thanthakhat, Latin combining diacritics, ZWJ/ZWNJ, variation selectors) that must stay attached
/// to their preceding base glyph and consume no horizontal advance.
fn is_zero_width_combining(c: char) -> bool {
    matches!(
        c as u32,
        0x0300..=0x036F
            | 0x0E31
            | 0x0E34..=0x0E3A
            | 0x0E47..=0x0E4E
            | 0x200B..=0x200D
            | 0xFE00..=0xFE0F
    )
}

/// Thai leading vowels (`เ`, `แ`, `โ`, `ใ`, `ไ`) precede their consonant in logical order;
/// ending a truncated string with a bare leading vowel looks broken (e.g. `ใ…`).
fn is_thai_leading_vowel(c: char) -> bool {
    matches!(c as u32, 0x0E40..=0x0E44)
}

fn is_wide_glyph(c: char) -> bool {
    let u = c as u32;
    matches!(
        u,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE6F
            | 0xFF01..=0xFF60
            | 0x1F300..=0x1FAFF
    )
}

fn estimate_char_advance_px(c: char, font_size: f32, mono: bool) -> f32 {
    if is_zero_width_combining(c) {
        return 0.0;
    }
    if mono {
        return if is_wide_glyph(c) {
            1.15 * font_size
        } else {
            0.62 * font_size
        };
    }
    if is_wide_glyph(c) {
        return 1.05 * font_size;
    }
    if matches!(c as u32, 0x0E00..=0x0E7F) {
        return 0.62 * font_size;
    }
    match c {
        'i' | 'l' | 'I' | 'j' | 't' | 'f' | 'r' | '1' | '.' | ',' | ':' | ';' | '\'' | '|'
        | '!' | ' ' | '(' | ')' | '[' | ']' | '/' | '-' => 0.34 * font_size,
        'W' | 'M' | '@' => 0.98 * font_size,
        'm' | 'w' | '%' | '#' | '&' => 0.88 * font_size,
        'A'..='Z' => 0.70 * font_size,
        'a'..='z' | '0'..='9' => 0.54 * font_size,
        _ => 0.62 * font_size,
    }
}

/// Truncates `raw` to fit strictly on a single line within `max_px` at `font_size`, preserving
/// grapheme-cluster integrity for Thai combining marks and avoiding orphaned leading vowels.
pub fn truncate_single_line(raw: &str, max_px: f32, font_size: f32, mono: bool) -> String {
    truncate_single_line_with_flag(raw, max_px, font_size, mono).0
}

fn truncate_single_line_with_flag(
    raw: &str,
    max_px: f32,
    font_size: f32,
    mono: bool,
) -> (String, bool) {
    let mut normalized: Vec<char> = Vec::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' && chars.peek() == Some(&'\n') {
            chars.next();
            normalized.push(' ');
        } else if c == '\n' || c == '\r' || c == '\t' {
            normalized.push(' ');
        } else {
            normalized.push(c);
        }
    }

    // Group base characters with trailing zero-width combining marks into atomic clusters.
    let mut clusters: Vec<(usize, usize, f32)> = Vec::with_capacity(normalized.len());
    let mut i = 0;
    while i < normalized.len() {
        let start = i;
        let mut w = estimate_char_advance_px(normalized[i], font_size, mono);
        i += 1;
        while i < normalized.len() && is_zero_width_combining(normalized[i]) {
            i += 1;
        }
        // Guard against leading combining mark with 0 width
        if w < 0.0 {
            w = 0.0;
        }
        clusters.push((start, i, w));
    }

    let total_px: f32 = clusters.iter().map(|(_, _, w)| *w).sum();
    if total_px <= max_px {
        return (normalized.into_iter().collect(), false);
    }

    let ellipsis_px = if mono { 0.62 } else { 0.74 } * font_size;
    let budget = (max_px - ellipsis_px).max(0.0);
    let mut used = 0.0_f32;
    let mut end_idx = 0usize;
    for &(start, end, w) in &clusters {
        if used + w > budget {
            end_idx = start;
            break;
        }
        used += w;
        end_idx = end;
    }

    let mut out: Vec<char> = normalized[..end_idx].to_vec();
    // Trim trailing spaces and dangling Thai leading vowels (เ แ โ ใ ไ) before appending '…'
    while let Some(&last) = out.last() {
        if last.is_whitespace() || is_thai_leading_vowel(last) {
            out.pop();
        } else {
            break;
        }
    }
    let mut s: String = out.into_iter().collect();
    s.push('…');
    (s, true)
}

/// Partitions `text` into contiguous `(slice, is_highlighted)` runs in UAX #29 Extended Grapheme
/// Cluster coordinates (matching `nucleo-matcher`'s `Utf32Str` indexing). Never splits a grapheme
/// cluster across spans and never highlights a synthetic trailing truncation ellipsis.
pub fn partition_highlight_spans<'a>(
    text: &'a str,
    indices: &[u32],
    truncated: bool,
) -> Vec<(&'a str, bool)> {
    if text.is_empty() {
        return Vec::new();
    }
    if indices.is_empty() {
        return vec![(text, false)];
    }

    let mut spans: Vec<(&'a str, bool)> = Vec::new();
    let mut run_start: usize = 0;
    let mut cur_hi: Option<bool> = None;
    let mut graphemes = text.grapheme_indices(true).enumerate().peekable();

    while let Some((gi, (byte_idx, g))) = graphemes.next() {
        let is_synthetic_ellipsis = truncated && graphemes.peek().is_none() && g == "…";
        let is_hi = !is_synthetic_ellipsis && indices.binary_search(&(gi as u32)).is_ok();
        match cur_hi {
            None => {
                run_start = byte_idx;
                cur_hi = Some(is_hi);
            }
            Some(prev_hi) if prev_hi != is_hi => {
                spans.push((&text[run_start..byte_idx], prev_hi));
                run_start = byte_idx;
                cur_hi = Some(is_hi);
            }
            Some(_) => {}
        }
    }

    if let Some(prev_hi) = cur_hi {
        spans.push((&text[run_start..], prev_hi));
    }
    spans
}

fn with_tooltip<'a>(
    content: impl Into<Element<'a, Message>>,
    tip: &'static str,
    pos: tooltip::Position,
    p: Palette,
    ts: TypeScale,
) -> Element<'a, Message> {
    tooltip(
        content,
        container(
            ui_text(tip)
                .font(UI_FONT)
                .size(ts.micro)
                .line_height(ts.line_height)
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(ui_theme::tooltip_style(p)),
        pos,
    )
    .gap(6.0)
    .into()
}

fn build_highlighted_text<'a>(
    raw: &str,
    indices: &[u32],
    mono: bool,
    max_px: f32,
    p: Palette,
    ts: TypeScale,
    dimmed: bool,
) -> Element<'a, Message> {
    let font = if mono { MONO_FONT } else { UI_FONT };
    let size = if mono { ts.code } else { ts.body };
    let base_color = if dimmed { p.text_muted } else { p.text_primary };
    let (single, truncated) = truncate_single_line_with_flag(raw, max_px, size, mono);

    if indices.is_empty() {
        return ui_text(single)
            .font(font)
            .size(size)
            .line_height(ts.line_height)
            .color(base_color)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .into();
    }

    let spans = partition_highlight_spans(&single, indices, truncated)
        .into_iter()
        .map(|(segment, is_hi)| {
            if is_hi {
                span(segment.to_owned())
                    .color(p.accent_text)
                    .background(p.accent_soft)
            } else {
                span(segment.to_owned()).color(base_color)
            }
        })
        .collect::<Vec<_>>();

    rich_text(spans)
        .font(font)
        .size(size)
        .line_height(ts.line_height)
        .wrapping(text::Wrapping::None)
        .into()
}

/// Computes the next unpasted item index after pasting `pasted_idx`.
/// Uses FIFO-first directional advance (upward through `[C, B, A]`), falling back
/// to top-down downward advance, then the first remaining unpasted item, then `0`.
pub fn compute_next_unpasted_index(
    items: &[ClipItem],
    pasted_idx: usize,
    session_pasted: &HashSet<i64>,
) -> usize {
    if items.is_empty() {
        return 0;
    }
    let idx = pasted_idx.min(items.len() - 1);
    let same_section = items[idx].pinned;
    if idx > 0 && items[idx - 1].pinned == same_section && !session_pasted.contains(&items[idx - 1].id) {
        idx - 1
    } else if idx + 1 < items.len()
        && items[idx + 1].pinned == same_section
        && !session_pasted.contains(&items[idx + 1].id)
    {
        idx + 1
    } else {
        items
            .iter()
            .position(|c| c.pinned == same_section && !session_pasted.contains(&c.id))
            .or_else(|| items.iter().position(|c| !session_pasted.contains(&c.id)))
            .unwrap_or(0)
    }
}

/// Returns the index where pinned items end and unpinned items begin, ONLY when
/// both groups are non-empty (so the boundary is never rendered for all-pinned or all-unpinned lists).
fn pinned_split_index(items: &[ClipItem]) -> Option<usize> {
    let split = items.iter().take_while(|c| c.pinned).count();
    if split > 0 && split < items.len() {
        Some(split)
    } else {
        None
    }
}

/// Renders a quiet 1px hairline divider aligned with row content padding.
fn view_pinned_divider<'a>(p: Palette) -> Element<'a, Message> {
    let rule = container(vertical_space().height(0))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(ui_theme::pinned_divider_style(p));
    container(rule)
        .padding(Padding {
            top: 5.0,
            right: 10.0,
            bottom: 5.0,
            left: 10.0,
        })
        .width(Length::Fill)
        .height(Length::Fixed(PINNED_DIVIDER_HEIGHT))
        .into()
}

fn compute_scroll_offset(items: &[ClipItem], selected_index: usize, ts: TypeScale) -> f32 {
    if items.is_empty() || selected_index == 0 {
        return 0.0;
    }
    let idx = selected_index.min(items.len() - 1);
    let pitch = ts.row_height + ROW_LIST_SPACING;
    let divider_extra = match pinned_split_index(items) {
        Some(split) if idx >= split => PINNED_DIVIDER_EXTRA_Y,
        _ => 0.0,
    };
    let acc = 2.0_f32 + (idx as f32) * pitch + divider_extra; // 2px top list padding
    (acc - 160.0).max(0.0)
}

fn format_clip_title(item: &ClipItem, lang: Lang) -> String {
    if item.kind == ClipKind::Image {
        if let (Some(w), Some(h)) = (item.image_width, item.image_height) {
            let trimmed = item.preview_text.trim();
            if trimmed.is_empty() || trimmed.starts_with("Image ") {
                return i18n::format_image_title(lang, w, h);
            }
        }
    }
    item.preview_text.clone()
}

fn build_clip_meta_parts(item: &ClipItem, lang: Lang) -> Vec<String> {
    let mut meta_parts = Vec::with_capacity(3);
    if item.kind == ClipKind::Image {
        if item.byte_size > 0 {
            meta_parts.push(format_bytes(item.byte_size as u64));
        }
    } else if item.kind == ClipKind::File {
        if let (Some(w), Some(h)) = (item.image_width, item.image_height) {
            meta_parts.push(format!("{w}×{h}"));
        }
    }
    if let Some(app) = clean_app_name(item.source_app.as_deref()) {
        meta_parts.push(app);
    }
    meta_parts.push(i18n::format_relative_time(lang, item.updated_at));
    meta_parts
}

fn preview_image_path(item: &ClipItem) -> Option<&str> {
    if item.kind == ClipKind::Image {
        item.blob_path.as_deref().or(item.thumb_path.as_deref())
    } else if item.kind == ClipKind::File && item.thumb_path.is_some() {
        item.text_content
            .as_deref()
            .and_then(|t| t.lines().next())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(item.thumb_path.as_deref())
    } else {
        None
    }
}

fn decode_image_handle(path: &str, max_dim: u32) -> Option<iced_image::Handle> {
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    if max_dim <= 96 {
        // Pre-crop center square (2x retina for 36x36 badge) and apply anti-aliased
        // rounded-corner alpha mask so list rows need ZERO `.clip(true)` inside `scrollable`.
        let rgba = make_rounded_square_thumbnail(&img, 72, 15.0);
        return Some(iced_image::Handle::from_rgba(
            rgba.width(),
            rgba.height(),
            rgba.into_raw(),
        ));
    }
    let resized = if img.width() > max_dim || img.height() > max_dim {
        img.thumbnail(max_dim, max_dim)
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    Some(iced_image::Handle::from_rgba(
        rgba.width(),
        rgba.height(),
        rgba.into_raw(),
    ))
}

fn make_rounded_square_thumbnail(
    img: &image::DynamicImage,
    size: u32,
    radius: f32,
) -> image::RgbaImage {
    let (w, h) = (img.width().max(1), img.height().max(1));
    let side = w.min(h);
    let crop_x = (w - side) / 2;
    let crop_y = (h - side) / 2;
    let cropped = img.crop_imm(crop_x, crop_y, side, side);
    let mut rgba = image::imageops::resize(
        &cropped.to_rgba8(),
        size,
        size,
        image::imageops::FilterType::Triangle,
    );
    apply_rounded_corners_rgba(&mut rgba, radius);
    rgba
}

fn apply_rounded_corners_rgba(rgba: &mut image::RgbaImage, radius: f32) {
    let (w, h) = rgba.dimensions();
    let half_w = w as f32 * 0.5;
    let half_h = h as f32 * 0.5;
    let r = radius.min(half_w).min(half_h);
    let bx = half_w - r;
    let by = half_h - r;

    for y in 0..h {
        let py = (y as f32 + 0.5 - half_h).abs();
        for x in 0..w {
            let px = (x as f32 + 0.5 - half_w).abs();
            let qx = (px - bx).max(0.0);
            let qy = (py - by).max(0.0);
            let dist = (qx * qx + qy * qy).sqrt() - r;
            let pixel = rgba.get_pixel_mut(x, y);
            if dist >= 0.5 {
                pixel[3] = 0;
            } else if dist > -0.5 {
                let coverage = (0.5 - dist).clamp(0.0, 1.0);
                pixel[3] = ((pixel[3] as f32) * coverage).round() as u8;
            } else if dist > -1.75 {
                // Subtle 1px inner specular hairline for crisp Apple-style thumbnail framing
                let mix = 0.14_f32;
                pixel[0] = ((pixel[0] as f32) * (1.0 - mix) + 255.0 * mix).round() as u8;
                pixel[1] = ((pixel[1] as f32) * (1.0 - mix) + 255.0 * mix).round() as u8;
                pixel[2] = ((pixel[2] as f32) * (1.0 - mix) + 255.0 * mix).round() as u8;
            }
        }
    }
}

fn clean_app_name(app: Option<&str>) -> Option<String> {
    let raw = app?.trim();
    if raw.is_empty() {
        return None;
    }
    let stripped = raw
        .strip_suffix(".exe")
        .or_else(|| raw.strip_suffix(".EXE"))
        .unwrap_or(raw);
    let lower = stripped.to_ascii_lowercase();
    if win32_clipboard::is_surrogate_process_name(&lower) || lower == "system" {
        return None;
    }
    let friendly = match lower.as_str() {
        "screenclippinghost" | "snippingtool" => "Snipping Tool",
        "explorer" => "File Explorer",
        "msedge" => "Edge",
        "chrome" => "Chrome",
        "firefox" => "Firefox",
        "code" => "VS Code",
        "windowsterminal" => "Terminal",
        "notepad" => "Notepad",
        "winword" => "Word",
        "excel" => "Excel",
        "powerpnt" => "PowerPoint",
        _ => stripped,
    };
    Some(friendly.to_string())
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn looks_like_json(text: Option<&str>) -> bool {
    let Some(t) = text.map(str::trim) else {
        return false;
    };
    if t.len() > 131_072 {
        return false;
    }
    ((t.starts_with('{') && t.ends_with('}')) || (t.starts_with('[') && t.ends_with(']')))
        && serde_json::from_str::<serde_json::Value>(t).is_ok()
}

fn parse_css_color(raw: &str) -> Option<Color> {
    let trimmed = raw.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        if !hex.is_ascii() {
            return None;
        }
        return match hex.len() {
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some(Color::from_rgb8(r, g, b))
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                Some(Color::from_rgba8(r, g, b, a as f32 / 255.0))
            }
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                Some(Color::from_rgb8(r, g, b))
            }
            4 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                let a = u8::from_str_radix(&hex[3..4], 16).ok()? * 17;
                Some(Color::from_rgba8(r, g, b, a as f32 / 255.0))
            }
            _ => None,
        };
    }

    let lower = trimmed.to_ascii_lowercase();
    let inner = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let parts: Vec<&str> = inner
        .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() < 3 || parts.len() > 4 {
        return None;
    }
    let r = parts[0].parse::<f32>().ok()?.clamp(0.0, 255.0) as u8;
    let g = parts[1].parse::<f32>().ok()?.clamp(0.0, 255.0) as u8;
    let b = parts[2].parse::<f32>().ok()?.clamp(0.0, 255.0) as u8;
    let a = if parts.len() == 4 {
        if let Some(pct) = parts[3].strip_suffix('%') {
            (pct.parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0)
        } else {
            parts[3].parse::<f32>().ok()?.clamp(0.0, 1.0)
        }
    } else {
        1.0
    };
    Some(Color::from_rgba8(r, g, b, a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_stack_pops_exactly_one_layer_at_a_time() {
        // Context menu on top of Quick Look pops context menu first
        assert_eq!(
            resolve_escape_action(true, true, false, true),
            EscapeAction::CloseContextMenu
        );
        // Quick Look pops before clearing search query or hiding window
        assert_eq!(
            resolve_escape_action(false, true, false, true),
            EscapeAction::CloseQuickLook
        );
        // Settings pops before hiding
        assert_eq!(
            resolve_escape_action(false, false, true, false),
            EscapeAction::CloseSettings
        );
        // Search query clears before hiding overlay
        assert_eq!(
            resolve_escape_action(false, false, false, true),
            EscapeAction::ClearQuery
        );
        // Base layer hides overlay
        assert_eq!(
            resolve_escape_action(false, false, false, false),
            EscapeAction::HideOverlay
        );
    }

    #[test]
    fn hover_guard_blocks_pointer_hijack_during_cooldown_and_overlays() {
        let now = Instant::now();
        let future = now + Duration::from_millis(200);
        let past = now - Duration::from_millis(10);

        assert!(!should_accept_hover(now, Some(future), false));
        assert!(should_accept_hover(now, Some(past), false));
        assert!(should_accept_hover(now, None, false));
        assert!(!should_accept_hover(now, None, true));
    }

    #[test]
    fn hover_state_transitions_handle_out_of_order_exit_and_bounds() {
        let mut hovered = next_hover_on_enter(1, 5, false);
        assert_eq!(hovered, Some(1));
        // Out-of-order: enter row 2 before exit row 1 must not wipe row 2
        hovered = next_hover_on_enter(2, 5, false);
        assert_eq!(hovered, Some(2));
        hovered = next_hover_on_exit(hovered, 1);
        assert_eq!(hovered, Some(2));
        // Matching exit clears hover
        hovered = next_hover_on_exit(hovered, 2);
        assert_eq!(hovered, None);
        // Out-of-bounds or overlay-open returns None
        assert_eq!(next_hover_on_enter(5, 5, false), None);
        assert_eq!(next_hover_on_enter(0, 5, true), None);
    }

    #[test]
    fn stage2_spacebar_quicklook_does_not_pollute_empty_search() {
        assert!(should_ignore_query_space("", " ", false));
        assert!(should_ignore_query_space("abc", "abc ", true));
        assert!(!should_ignore_query_space("hello", "hello ", false));
        assert!(!should_ignore_query_space("", "a", false));
    }

    #[test]
    fn space_quicklook_requires_hovered_row() {
        assert_eq!(resolve_space_quicklook_target(None, 5), None);
        assert_eq!(resolve_space_quicklook_target(Some(2), 5), Some(2));
        assert_eq!(resolve_space_quicklook_target(Some(5), 5), None);
    }

    #[test]
    fn paste_session_resets_on_external_copy_or_idle_ttl_only() {
        let now = Instant::now();
        // No session -> never reset
        assert!(!should_reset_paste_session(false, true, None, now));
        // Active session, no external copy, hidden < 60s -> keep
        assert!(!should_reset_paste_session(
            true,
            false,
            Some(now - Duration::from_secs(PASTE_SESSION_IDLE_TTL_SECS - 1)),
            now
        ));
        // Active session, genuine external copy -> reset immediately
        assert!(should_reset_paste_session(true, true, None, now));
        // Active session, hidden >= 60s -> reset
        assert!(should_reset_paste_session(
            true,
            false,
            Some(now - Duration::from_secs(PASTE_SESSION_IDLE_TTL_SECS)),
            now
        ));
    }

    #[test]
    fn secondary_kind_roundtrips_with_filter_id() {
        for choice in SecondaryKindChoice::ALL {
            assert_eq!(
                SecondaryKindChoice::from_filter(choice.into_filter()),
                Some(*choice)
            );
        }
        assert_eq!(SecondaryKindChoice::from_filter(FilterId::All), None);
        assert_eq!(SecondaryKindChoice::from_filter(FilterId::Pinned), None);
        assert_eq!(
            SecondaryKindChoice::from_filter(FilterId::Kind(ClipKind::Text)),
            None
        );
    }

    #[test]
    fn clean_app_name_hides_surrogates_and_maps_known_apps() {
        assert_eq!(clean_app_name(Some("svchost.exe")), None);
        assert_eq!(clean_app_name(Some("ApplicationFrameHost.exe")), None);
        assert_eq!(clean_app_name(Some("RuntimeBroker")), None);
        assert_eq!(clean_app_name(Some("System")), None);
        assert_eq!(clean_app_name(None), None);
        assert_eq!(
            clean_app_name(Some("ScreenClippingHost.exe")),
            Some("Snipping Tool".to_string())
        );
        assert_eq!(
            clean_app_name(Some("Code.exe")),
            Some("VS Code".to_string())
        );
        assert_eq!(
            clean_app_name(Some("Antigravity.exe")),
            Some("Antigravity".to_string())
        );
    }

    #[test]
    fn image_title_and_metadata_do_not_duplicate_dimensions_or_show_svchost() {
        let item = ClipItem {
            id: 1,
            kind: ClipKind::Image,
            content_hash: "h".into(),
            text_content: None,
            html_content: None,
            preview_text: "Image 684×227".into(),
            blob_path: None,
            thumb_path: None,
            source_app: Some("svchost.exe".into()),
            source_title: None,
            pinned: false,
            collection: None,
            byte_size: 2048,
            image_width: Some(684),
            image_height: Some(227),
            created_at: 0,
            updated_at: 0,
            use_count: 1,
            paste_count: 0,
            last_pasted_at: None,
            score: 0,
            match_indices: vec![],
        };
        assert_eq!(format_clip_title(&item, Lang::Th), "รูปภาพ 684 × 227");
        assert_eq!(format_clip_title(&item, Lang::En), "Image 684 × 227");
        let meta = build_clip_meta_parts(&item, Lang::Th);
        assert!(meta.iter().any(|p| p == "2.0 KB"));
        assert!(!meta.iter().any(|p| p.contains("684")));
        assert!(!meta.iter().any(|p| p.to_lowercase().contains("svchost")));
    }

    #[test]
    fn rounded_thumbnail_alpha_masks_corners_and_preserves_center() {
        let mut rgba = image::RgbaImage::from_pixel(72, 72, image::Rgba([40, 120, 220, 255]));
        apply_rounded_corners_rgba(&mut rgba, 15.0);
        // Outer corners must be completely transparent
        assert_eq!(rgba.get_pixel(0, 0)[3], 0);
        assert_eq!(rgba.get_pixel(71, 0)[3], 0);
        assert_eq!(rgba.get_pixel(0, 71)[3], 0);
        assert_eq!(rgba.get_pixel(71, 71)[3], 0);
        // Center pixel stays fully opaque
        assert_eq!(rgba.get_pixel(36, 36)[3], 255);
    }

    #[test]
    fn compute_scroll_offset_uses_uniform_single_line_row_height() {
        let make_item = |id: i64, preview: &str| ClipItem {
            id,
            kind: ClipKind::Text,
            content_hash: format!("h{id}"),
            text_content: Some(preview.into()),
            html_content: None,
            preview_text: preview.into(),
            blob_path: None,
            thumb_path: None,
            source_app: None,
            source_title: None,
            pinned: false,
            collection: None,
            byte_size: preview.len(),
            image_width: None,
            image_height: None,
            created_at: 0,
            updated_at: 0,
            use_count: 1,
            paste_count: 0,
            last_pasted_at: None,
            score: 0,
            match_indices: vec![],
        };
        let long_text = "ข้อความยาวสองบรรทัดเพื่อทดสอบการคำนวณความสูงสะสมของรายการคลิปบอร์ด";
        let items: Vec<ClipItem> = (0..10)
            .map(|i| {
                if i % 2 == 0 {
                    make_item(i, long_text)
                } else {
                    make_item(i, "สั้น")
                }
            })
            .collect();
        let ts = TypeScale::for_setting("medium");
        assert_eq!(ts.row_height, ROW_HEIGHT);
        assert_eq!(compute_scroll_offset(&items, 0, ts), 0.0);
        let y5 = compute_scroll_offset(&items, 5, ts);
        let y8 = compute_scroll_offset(&items, 8, ts);
        assert!(y5 > 0.0);
        assert!((y8 - y5 - 3.0 * (ts.row_height + ROW_LIST_SPACING)).abs() < 1e-3);
        // Large scale must increase accumulated scroll offset proportionally
        let ts_large = TypeScale::for_setting("large");
        assert!(compute_scroll_offset(&items, 8, ts_large) > y8);

        // Mixed pinned + unpinned items: exact divider offset jump at split index
        assert_eq!(pinned_split_index(&items), None);
        let mut all_pinned = items.clone();
        for item in &mut all_pinned {
            item.pinned = true;
        }
        assert_eq!(pinned_split_index(&all_pinned), None);
        assert!(
            (compute_scroll_offset(&all_pinned, 8, ts) - y8).abs() < 1e-3,
            "all-pinned list must not add divider height"
        );

        let mut mixed = items.clone();
        for item in mixed.iter_mut().take(4) {
            item.pinned = true;
        }
        assert_eq!(pinned_split_index(&mixed), Some(4));
        let y3_unpinned = compute_scroll_offset(&items, 3, ts);
        let y3_mixed = compute_scroll_offset(&mixed, 3, ts);
        assert!(
            (y3_mixed - y3_unpinned).abs() < 1e-3,
            "rows before split must not shift"
        );
        let y4_unpinned = compute_scroll_offset(&items, 4, ts);
        let y4_mixed = compute_scroll_offset(&mixed, 4, ts);
        assert!(
            (y4_mixed - y4_unpinned - PINNED_DIVIDER_EXTRA_Y).abs() < 1e-3,
            "first unpinned row must shift by exactly PINNED_DIVIDER_EXTRA_Y"
        );
        let y8_mixed = compute_scroll_offset(&mixed, 8, ts);
        assert!(
            (y8_mixed - y4_mixed - 4.0 * (ts.row_height + ROW_LIST_SPACING)).abs() < 1e-3,
            "rows after split must keep uniform pitch without drift"
        );
    }

    #[test]
    fn truncate_single_line_preserves_thai_graphemes_and_avoids_dangling_leading_vowels() {
        let ts = TypeScale::for_setting("medium");
        // Short string stays untouched
        assert_eq!(
            truncate_single_line("สวัสดี Klip", ROW_TITLE_MAX_PX, ts.body, false),
            "สวัสดี Klip"
        );
        // Long Thai string with combining marks truncates cleanly with ellipsis
        let thai = "| ถ้าได้ promt จาก sharpen แล้วให้ลงมือทำเลย และถ้ามีตัวเลือกให้ทำ ให้เอาตัวเลือกที่แนะนำ";
        let out = truncate_single_line(thai, ROW_TITLE_MAX_PX, ts.body, false);
        assert!(out.ends_with('…'));
        let before_ellipsis = out.trim_end_matches('…').chars().last().unwrap();
        assert!(
            !is_thai_leading_vowel(before_ellipsis),
            "Must not end with dangling Thai leading vowel: {out}"
        );
        // Must not truncate mid-cluster leaving a combining mark orphaned at the start
        assert!(!is_zero_width_combining(out.chars().next().unwrap()));
    }

    #[test]
    fn parse_css_color_supports_hex_alpha_and_rgb_rgba() {
        let c1 = parse_css_color("#0A84FF").unwrap();
        assert!((c1.r - 10.0 / 255.0).abs() < 1e-3);
        let c2 = parse_css_color("#0A84FF80").unwrap();
        assert!((c2.a - 128.0 / 255.0).abs() < 1e-2);
        let c3 = parse_css_color("rgb(255, 128, 0)").unwrap();
        assert!((c3.r - 1.0).abs() < 1e-3 && (c3.g - 128.0 / 255.0).abs() < 1e-2);
        let c4 = parse_css_color("rgba(10, 20, 30, 0.5)").unwrap();
        assert!((c4.a - 0.5).abs() < 1e-3);
        assert!(parse_css_color("not-a-color").is_none());
        // Must not panic on UTF-8 char boundaries when `#` is followed by multi-byte non-ASCII text
        assert!(parse_css_color("#ก").is_none());
        assert!(parse_css_color("#กข").is_none());
    }

    #[test]
    fn looks_like_json_validates_real_json_only() {
        assert!(looks_like_json(Some(r#"{"a": 1, "b": [true, false]}"#)));
        assert!(looks_like_json(Some(r#"[1, 2, 3]"#)));
        assert!(!looks_like_json(Some("{not valid json}")));
        assert!(!looks_like_json(Some("[1, 2, foo]")));
        assert!(!looks_like_json(None));
    }

    #[test]
    fn parse_and_merge_excluded_apps_splits_trims_and_deduplicates_case_insensitively() {
        let base = vec!["1Password.exe".to_string(), "Bitwarden.exe".to_string()];
        let merged = parse_and_merge_excluded_apps(
            &base,
            " 1password.exe , KeePass.exe ; KeePassXC.exe , , Dashlane.exe ",
        );
        assert_eq!(
            merged,
            vec![
                "1Password.exe",
                "Bitwarden.exe",
                "KeePass.exe",
                "KeePassXC.exe",
                "Dashlane.exe",
            ]
        );
    }

    #[test]
    fn pack_tokens_into_rows_wraps_long_password_manager_list_without_overflow() {
        let tokens = vec![
            "1Password.exe".to_string(),
            "Bitwarden.exe".to_string(),
            "KeePass.exe".to_string(),
            "KeePassXC.exe".to_string(),
            "Dashlane.exe".to_string(),
            "VeryLongPasswordManagerExecutableName.exe".to_string(),
        ];
        let rows = pack_tokens_into_rows(&tokens, EXCLUDED_TOKEN_MAX_ROW_PX);
        assert!(rows.len() >= 3, "Expected multi-row wrap for 6 tokens, got {}", rows.len());
        let flattened: Vec<(usize, String)> = rows.into_iter().flatten().collect();
        assert_eq!(flattened.len(), tokens.len());
        assert!(flattened.last().unwrap().1.ends_with('…'));
        assert!(flattened.last().unwrap().1.chars().count() <= 22);
    }

    #[test]
    fn thai_ui_labels_shape_without_notdef_tofu() {
        use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping};

        let mut font_system = FontSystem::new();
        font_system
            .db_mut()
            .load_font_data(UI_FONT_REGULAR_BYTES.to_vec());
        font_system
            .db_mut()
            .load_font_data(UI_FONT_BOLD_BYTES.to_vec());
        let metrics = Metrics::new(12.0, 15.0);
        let attrs = Attrs::new().family(Family::Name(UI_FONT_FAMILY));

        // Collect all Thai UI strings (filters, pick_list options, placeholders, stress cases)
        let mut labels: Vec<String> = PRIMARY_FILTERS.iter().map(|(_, s)| (*s).to_string()).collect();
        labels.extend(SecondaryKindChoice::ALL.iter().map(ToString::to_string));
        labels.extend(ThemeChoice::ALL.iter().map(ToString::to_string));
        labels.extend(PosModeChoice::ALL.iter().map(ToString::to_string));
        labels.extend(AnchorChoice::ALL.iter().map(ToString::to_string));
        labels.extend(RetentionChoice::ALL.iter().map(ToString::to_string));
        labels.extend([
            "อื่นๆ".to_string(),
            "ค้นหาคลิปบอร์ด... (Ctrl+F)".to_string(),
            "ตั้งค่า Klip".to_string(),
            "บันทึกการตั้งค่า".to_string(),
            "ปู่ย่า".to_string(),
            "ฤๅษี".to_string(),
            "น้ำแข็ง".to_string(),
            i18n::TH.empty_clear_search_btn.to_string(),
            i18n::TH.menu_hint_default.to_string(),
            i18n::TH.menu_hint_quicklook.to_string(),
            i18n::TH.menu_hint_paste_rich.to_string(),
            i18n::TH.menu_hint_paste_plain_default.to_string(),
            i18n::TH.menu_hint_paste_image.to_string(),
            i18n::TH.menu_hint_paste_plain.to_string(),
            i18n::TH.menu_hint_copy_only.to_string(),
            i18n::TH.menu_hint_format_json.to_string(),
            i18n::TH.menu_hint_strip_utm.to_string(),
            i18n::TH.menu_hint_pin.to_string(),
            i18n::TH.menu_hint_unpin.to_string(),
            i18n::TH.menu_hint_delete.to_string(),
            i18n::TH.setting_keep_open_after_paste_title.to_string(),
            i18n::TH.setting_keep_open_after_paste_hint.to_string(),
        ]);

        // Verify dynamic paste hint matches paste_as_plain_default and image kind
        assert_eq!(
            i18n::context_menu_paste_hint(Lang::Th, ClipKind::Text, false),
            i18n::TH.menu_hint_paste_rich
        );
        assert_eq!(
            i18n::context_menu_paste_hint(Lang::Th, ClipKind::Text, true),
            i18n::TH.menu_hint_paste_plain_default
        );
        assert_eq!(
            i18n::context_menu_paste_hint(Lang::Th, ClipKind::Image, true),
            i18n::TH.menu_hint_paste_image
        );

        // 1. Regression proof: Shaping::Basic on "อื่นๆ" with Segoe UI produces .notdef (glyph_id == 0)
        {
            let segoe_attrs = Attrs::new().family(Family::Name("Segoe UI"));
            let mut buf = Buffer::new(&mut font_system, metrics);
            buf.set_text(&mut font_system, "อื่นๆ", segoe_attrs, Shaping::Basic);
            buf.shape_until_scroll(&mut font_system, false);
            let tofu_count = buf
                .layout_runs()
                .flat_map(|r| r.glyphs.iter())
                .filter(|g| g.glyph_id == 0)
                .count();
            assert_eq!(
                tofu_count, 5,
                "Expected Shaping::Basic on \"อื่นๆ\" with Segoe UI to emit 5 .notdef tofu glyphs"
            );
        }

        // 2. Advanced shaping: ZERO .notdef glyphs across every Thai UI label
        for label in &labels {
            let mut buf = Buffer::new(&mut font_system, metrics);
            buf.set_text(&mut font_system, label, attrs, Shaping::Advanced);
            buf.shape_until_scroll(&mut font_system, false);
            let glyphs: Vec<_> = buf.layout_runs().flat_map(|r| r.glyphs.iter()).collect();
            assert!(
                !glyphs.is_empty(),
                "Shaped glyph list should not be empty for label: {label}"
            );
            let notdef: Vec<_> = glyphs.iter().filter(|g| g.glyph_id == 0).collect();
            assert!(
                notdef.is_empty(),
                "Found {} .notdef (tofu) glyph(s) when shaping \"{label}\" with Shaping::Advanced",
                notdef.len()
            );
        }
    }

    #[test]
    fn partition_highlight_spans_never_highlights_synthetic_truncation_ellipsis() {
        let raw = "| ถ้าได้ promt จาก sharpen แล้วให้ลงมือทำเลยและข้อความยาวมาก";
        let (single, truncated) = truncate_single_line_with_flag(raw, 110.0, 14.0, false);
        assert!(truncated);
        assert!(single.ends_with('…'));

        // Include every grapheme index through the end of the truncated string
        let g_count = single.graphemes(true).count() as u32;
        let all_indices: Vec<u32> = (0..g_count).collect();
        let spans = partition_highlight_spans(&single, &all_indices, true);
        assert_eq!(spans.last().copied(), Some(("…", false)));
    }

    fn make_stub_clip(id: i64) -> ClipItem {
        ClipItem {
            id,
            kind: ClipKind::Text,
            content_hash: format!("h{id}"),
            text_content: None,
            html_content: None,
            preview_text: format!("item {id}"),
            blob_path: None,
            thumb_path: None,
            source_app: None,
            source_title: None,
            pinned: false,
            collection: None,
            byte_size: 6,
            image_width: None,
            image_height: None,
            created_at: 0,
            updated_at: 0,
            use_count: 1,
            paste_count: 0,
            last_pasted_at: None,
            score: 0,
            match_indices: vec![],
        }
    }

    #[test]
    fn next_unpasted_fifo_moves_upward() {
        // Items ordered newest-first: [C(3), B(2), A(1)]
        let items = vec![make_stub_clip(3), make_stub_clip(2), make_stub_clip(1)];
        let mut pasted = HashSet::new();

        pasted.insert(1);
        assert_eq!(compute_next_unpasted_index(&items, 2, &pasted), 1);

        pasted.insert(2);
        assert_eq!(compute_next_unpasted_index(&items, 1, &pasted), 0);
    }

    #[test]
    fn next_unpasted_top_down_moves_downward() {
        let items = vec![make_stub_clip(3), make_stub_clip(2), make_stub_clip(1)];
        let mut pasted = HashSet::new();

        pasted.insert(3);
        assert_eq!(compute_next_unpasted_index(&items, 0, &pasted), 1);
    }

    #[test]
    fn next_unpasted_skips_already_pasted_and_wraps() {
        // Items: [D(4), C(3), B(2), A(1)]
        let items = vec![
            make_stub_clip(4),
            make_stub_clip(3),
            make_stub_clip(2),
            make_stub_clip(1),
        ];
        let mut pasted = HashSet::new();
        pasted.insert(3); // idx 1 already pasted
        pasted.insert(1); // idx 3 already pasted
        pasted.insert(2); // idx 2 just pasted

        // Both neighbors (idx 1=3, idx 3=1) are pasted -> wraps to first unpasted (idx 0=4)
        assert_eq!(compute_next_unpasted_index(&items, 2, &pasted), 0);

        // When all pasted -> falls back to 0
        pasted.insert(4);
        assert_eq!(compute_next_unpasted_index(&items, 0, &pasted), 0);
    }

    #[test]
    fn stay_open_and_demote_after_paste_matrix() {
        assert!(!should_stay_open_after_paste(false, false));
        assert!(should_stay_open_after_paste(false, true));
        assert!(should_stay_open_after_paste(true, false));
        assert!(should_stay_open_after_paste(true, true));

        assert!(!should_demote_after_paste(false, false));
        assert!(!should_demote_after_paste(false, true));
        assert!(!should_demote_after_paste(true, false));
        assert!(should_demote_after_paste(true, true));
    }

    #[test]
    fn next_unpasted_respects_pinned_section_boundary() {
        let mut pinned = make_stub_clip(10);
        pinned.pinned = true;
        let items = vec![pinned, make_stub_clip(2), make_stub_clip(1)];
        let mut pasted = HashSet::new();

        // Pasting topmost unpinned item (idx 1, id=2) must advance to unpinned id=1 (idx 2), NOT pinned id=10 (idx 0)
        pasted.insert(2);
        assert_eq!(compute_next_unpasted_index(&items, 1, &pasted), 2);

        // When all unpinned items are pasted, fallback may move to remaining unpasted pinned item
        pasted.insert(1);
        assert_eq!(compute_next_unpasted_index(&items, 2, &pasted), 0);
    }

    #[test]
    fn paste_worker_channel_serializes_fifo_order() {
        let (tx, rx) = std::sync::mpsc::channel::<i64>();
        let order = Arc::new(Mutex::new(Vec::<i64>::new()));
        let order_w = order.clone();
        let handle = std::thread::spawn(move || {
            while let Ok(id) = rx.recv() {
                if id == 1 {
                    std::thread::sleep(Duration::from_millis(20));
                }
                order_w.lock().push(id);
            }
        });
        tx.send(1).unwrap();
        tx.send(2).unwrap();
        tx.send(3).unwrap();
        drop(tx);
        handle.join().unwrap();
        assert_eq!(*order.lock(), vec![1, 2, 3]);
    }

    #[test]
    fn footer_slot_priority_and_quasimode_transitions() {
        // Undo always wins over Toast, PasteSession, modifiers, and Paused
        assert_eq!(
            resolve_footer_slot(true, true, true, true, true, true),
            FooterSlot::Undo
        );
        // Toast wins over PasteSession and modifiers
        assert_eq!(
            resolve_footer_slot(false, true, true, true, true, true),
            FooterSlot::Toast
        );
        // PasteSession wins over modifiers and Paused
        assert_eq!(
            resolve_footer_slot(false, false, true, true, true, true),
            FooterSlot::PasteSession
        );
        // Live quasimodes: Shift wins over Ctrl, both surface even when Paused
        assert_eq!(
            resolve_footer_slot(false, false, false, true, true, true),
            FooterSlot::ShiftPlain
        );
        assert_eq!(
            resolve_footer_slot(false, false, false, true, false, true),
            FooterSlot::CtrlQuick
        );
        // Releasing modifiers returns to Paused or Default cleanly
        assert_eq!(
            resolve_footer_slot(false, false, false, true, false, false),
            FooterSlot::Paused
        );
        assert_eq!(
            resolve_footer_slot(false, false, false, false, false, false),
            FooterSlot::Default
        );
    }

    #[test]
    fn undo_decay_ticks_down_to_zero_and_stops() {
        assert_eq!(tick_undo_remaining(5), Some(4));
        assert_eq!(tick_undo_remaining(2), Some(1));
        assert_eq!(tick_undo_remaining(1), None);
        assert_eq!(tick_undo_remaining(0), None);
    }

    #[test]
    fn commit_flash_seq_guard_ignores_stale_clears() {
        assert!(!should_clear_commit_flash(None, 1));
        assert!(!should_clear_commit_flash(Some((2, 42)), 1));
        assert!(should_clear_commit_flash(Some((2, 42)), 2));
    }
}
