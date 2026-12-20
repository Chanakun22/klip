use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use windows::core::w;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::PtInRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT,
    VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CallNextHookEx, DispatchMessageW, EnumChildWindows, GetAncestor,
    GetClassNameW, GetClientRect, GetForegroundWindow, GetGUIThreadInfo, GetMessageW,
    GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsWindow, PeekMessageW, PostMessageW,
    PostThreadMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, SetWindowTextW,
    SetWindowsHookExW, ShowWindow, SystemParametersInfoW, TranslateMessage, UnhookWindowsHookEx,
    WindowFromPoint, EVENT_SYSTEM_FOREGROUND, GA_ROOT, GUITHREADINFO, GWL_EXSTYLE, GWL_STYLE,
    HHOOK, HWND_TOPMOST, KBDLLHOOKSTRUCT, MA_NOACTIVATE, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE,
    SPI_GETWHEELSCROLLLINES, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WH_KEYBOARD_LL, WH_MOUSE_LL, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_ACTIVATE, WM_APP, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_HOTKEY,
    WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEHWHEEL,
    WM_MOUSEWHEEL, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCPAINT, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WM_USER, WS_BORDER, WS_CAPTION, WS_DLGFRAME, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};

use crate::win32_hotkey;

const SUBCLASS_ID: usize = 0x4B4C_0001;
const WM_DISMISS_OVERLAY: u32 = WM_USER + 202;
const WM_SET_ESC_HOTKEY: u32 = WM_USER + 203;
const WM_FORWARD_WHEEL: u32 = WM_USER + 204;
const WM_SET_MOUSE_HOOK: u32 = WM_USER + 205;
const WM_SET_STAGE1_KB_HOOK: u32 = WM_USER + 206;
const WM_FORWARD_STAGE1_KEY: u32 = WM_USER + 207;
const ESCAPE_HOTKEY_ID: i32 = 0x4B4E;
const WM_KLIP_UI_WAKE: u32 = WM_APP + 10;

/// Logical key commands intercepted while the overlay is open in Stage-1 (`WS_EX_NOACTIVATE`).
/// Routed directly into the UI state machine without stealing foreground focus or caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayKey {
    Space,
    ArrowUp,
    ArrowDown,
    Home,
    End,
    Enter { shift: bool },
    Escape,
    Delete { shift: bool },
    CtrlF,
    CtrlP,
    CtrlZ,
    CtrlComma,
    CtrlDigit { digit: u8, shift: bool },
}

impl OverlayKey {
    pub fn encode(self) -> (usize, isize) {
        match self {
            Self::Space => (1, 0),
            Self::ArrowUp => (2, 0),
            Self::ArrowDown => (3, 0),
            Self::Home => (4, 0),
            Self::End => (5, 0),
            Self::Enter { shift } => (6, isize::from(shift)),
            Self::Escape => (7, 0),
            Self::Delete { shift } => (8, isize::from(shift)),
            Self::CtrlF => (9, 0),
            Self::CtrlP => (10, 0),
            Self::CtrlZ => (11, 0),
            Self::CtrlComma => (12, 0),
            Self::CtrlDigit { digit, shift } => {
                (13, ((digit as isize) << 1) | isize::from(shift))
            }
        }
    }

    pub fn decode(tag: usize, data: isize) -> Option<Self> {
        match tag {
            1 => Some(Self::Space),
            2 => Some(Self::ArrowUp),
            3 => Some(Self::ArrowDown),
            4 => Some(Self::Home),
            5 => Some(Self::End),
            6 => Some(Self::Enter { shift: data != 0 }),
            7 => Some(Self::Escape),
            8 => Some(Self::Delete { shift: data != 0 }),
            9 => Some(Self::CtrlF),
            10 => Some(Self::CtrlP),
            11 => Some(Self::CtrlZ),
            12 => Some(Self::CtrlComma),
            13 => {
                let digit = (data >> 1) as u8;
                if (1..=9).contains(&digit) {
                    Some(Self::CtrlDigit {
                        digit,
                        shift: (data & 1) != 0,
                    })
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

/// Pure classifier mapping a Win32 virtual key + modifier state to a Stage-1 overlay command.
/// Returns `None` for normal typing and system shortcuts (`Alt+*`, `Win+*`) so they pass through.
pub fn classify_stage1_key(
    vk: u32,
    ctrl: bool,
    shift: bool,
    alt: bool,
    win: bool,
) -> Option<OverlayKey> {
    if alt || win {
        return None;
    }
    match vk {
        0x1B => Some(OverlayKey::Escape),            // VK_ESCAPE
        0x20 => Some(OverlayKey::Space),             // VK_SPACE (Quick Look toggle)
        0x26 if !ctrl => Some(OverlayKey::ArrowUp),  // VK_UP
        0x28 if !ctrl => Some(OverlayKey::ArrowDown),// VK_DOWN
        0x24 if !ctrl => Some(OverlayKey::Home),     // VK_HOME
        0x23 if !ctrl => Some(OverlayKey::End),      // VK_END
        0x0D if !ctrl => Some(OverlayKey::Enter { shift }), // VK_RETURN
        0x2E if !ctrl => Some(OverlayKey::Delete { shift }), // VK_DELETE
        0x46 if ctrl => Some(OverlayKey::CtrlF),     // Ctrl+F
        0x50 if ctrl => Some(OverlayKey::CtrlP),     // Ctrl+P
        0x5A if ctrl => Some(OverlayKey::CtrlZ),     // Ctrl+Z (Undo delete)
        0xBC if ctrl => Some(OverlayKey::CtrlComma), // Ctrl+, (Settings)
        0x31..=0x39 if ctrl => Some(OverlayKey::CtrlDigit {
            digit: (vk - 0x30) as u8,
            shift,
        }),
        _ => None,
    }
}

static SWALLOWED_STAGE1_VKS: [AtomicBool; 256] = {
    const FALSE: AtomicBool = AtomicBool::new(false);
    [FALSE; 256]
};

fn clear_swallowed_stage1_vks() {
    for slot in &SWALLOWED_STAGE1_VKS {
        slot.store(false, Ordering::Relaxed);
    }
}

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static LAST_TARGET_HWND: AtomicIsize = AtomicIsize::new(0);
static LAST_EXTERNAL_APP_HWND: AtomicIsize = AtomicIsize::new(0);
static OVERLAY_VISIBLE: AtomicBool = AtomicBool::new(false);
static ACTIVE_MODE: AtomicBool = AtomicBool::new(false);
static KEEP_OPEN: AtomicBool = AtomicBool::new(false);
static SPACE_QUICKLOOK_ARMED: AtomicBool = AtomicBool::new(false);
static DRAGGING: AtomicBool = AtomicBool::new(false);
static SHOWN_AT_MS: AtomicU64 = AtomicU64::new(0);
static LAST_OUTSIDE_DISMISS_MS: AtomicU64 = AtomicU64::new(0);
static DISMISS_THREAD_ID: AtomicU32 = AtomicU32::new(0);

static SUBCLASSED_HWNDS: OnceLock<Mutex<HashSet<isize>>> = OnceLock::new();
type DismissCallback = Arc<dyn Fn(&'static str) + Send + Sync>;
type WheelCallback = Arc<dyn Fn(f64, f64) + Send + Sync>;
type KeyCallback = Arc<dyn Fn(OverlayKey) + Send + Sync>;
type UiWakeCallback = Arc<dyn Fn() + Send + Sync>;
type WindowMovedCallback = Arc<dyn Fn(i32, i32) + Send + Sync>;
static DISMISS_CB: Mutex<Option<DismissCallback>> = Mutex::new(None);
static WHEEL_CB: Mutex<Option<WheelCallback>> = Mutex::new(None);
static KEY_CB: Mutex<Option<KeyCallback>> = Mutex::new(None);
static UI_WAKE_CB: Mutex<Option<UiWakeCallback>> = Mutex::new(None);
static WINDOW_MOVED_CB: Mutex<Option<WindowMovedCallback>> = Mutex::new(None);

/// Registers the callback invoked when Stage-1 non-activating keyboard routing intercepts
/// a navigation/action key (`Space`, `Arrows`, `Enter`, `Esc`, `Ctrl+Z`, etc.).
pub fn set_key_callback(on_key: KeyCallback) {
    *KEY_CB.lock() = Some(on_key);
}

/// Registers a callback executed on the main UI Win32 thread whenever `post_ui_wake()` is called.
/// Works even when the overlay HWND is `SW_HIDE` (where `WM_PAINT` is not dispatched).
pub fn set_ui_wake_callback(on_wake: UiWakeCallback) {
    *UI_WAKE_CB.lock() = Some(on_wake);
}

/// Registers a callback invoked on the main UI thread when a user finishes dragging the window.
pub fn set_window_moved_callback(on_moved: WindowMovedCallback) {
    *WINDOW_MOVED_CB.lock() = Some(on_moved);
}

/// Posts a lightweight wake message to the main overlay HWND so pending commands run on the UI thread immediately.
pub fn post_ui_wake() {
    let raw = MAIN_HWND.load(Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let _ = PostMessageW(
                HWND(raw as *mut std::ffi::c_void),
                WM_KLIP_UI_WAKE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

/// Registers the callback invoked when hover-to-scroll intercepts a wheel event over Klip
/// in Stage-1 non-activating mode (`WS_EX_NOACTIVATE`).
pub fn set_wheel_callback(on_wheel: WheelCallback) {
    *WHEEL_CB.lock() = Some(on_wheel);
}

/// Extracts the signed 16-bit wheel delta from the high word of `MSLLHOOKSTRUCT.mouseData`.
pub fn extract_wheel_delta(mouse_data: u32) -> i16 {
    ((mouse_data >> 16) as u16) as i16
}

/// Converts a signed Win32 `WM_MOUSEWHEEL` / `WM_MOUSEHWHEEL` delta (`WHEEL_DELTA = 120`)
/// into CSS scroll pixels respecting Windows `SPI_GETWHEELSCROLLLINES`.
pub fn wheel_delta_to_pixels(raw_delta: i16, scroll_lines: u32, horizontal: bool) -> f64 {
    let lines = scroll_lines.clamp(1, 20) as f64;
    let step_px = (raw_delta as f64 / 120.0) * lines * 28.0;
    if horizontal {
        step_px
    } else {
        -step_px
    }
}

fn system_wheel_scroll_lines() -> u32 {
    unsafe {
        let mut lines: u32 = 3;
        let ok = SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some((&mut lines as *mut u32).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok();
        if ok && lines > 0 && lines < 100 {
            lines
        } else {
            3
        }
    }
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn subclass_set() -> &'static Mutex<HashSet<isize>> {
    SUBCLASSED_HWNDS.get_or_init(|| Mutex::new(HashSet::new()))
}

pub fn is_visible() -> bool {
    OVERLAY_VISIBLE.load(Ordering::SeqCst)
}

pub fn is_active_mode() -> bool {
    ACTIVE_MODE.load(Ordering::SeqCst)
}

pub fn is_dragging() -> bool {
    DRAGGING.load(Ordering::SeqCst)
}

pub fn set_keep_open(enabled: bool) {
    KEEP_OPEN.store(enabled, Ordering::SeqCst);
}

pub fn is_keep_open() -> bool {
    KEEP_OPEN.load(Ordering::SeqCst)
}

pub fn main_hwnd() -> isize {
    MAIN_HWND.load(Ordering::SeqCst)
}

pub fn set_last_target_hwnd(hwnd: isize) {
    LAST_TARGET_HWND.store(hwnd, Ordering::SeqCst);
}

pub fn since_shown_ms() -> u64 {
    now_epoch_ms().saturating_sub(SHOWN_AT_MS.load(Ordering::SeqCst))
}

/// Returns `true` if the overlay was dismissed by an outside click within `within_ms`.
/// Prevents a click on the System Tray icon from dismissing on `WM_LBUTTONDOWN` and
/// immediately re-opening on `WM_LBUTTONUP`.
pub fn recently_dismissed_by_outside_click(within_ms: u64) -> bool {
    let last = LAST_OUTSIDE_DISMISS_MS.load(Ordering::SeqCst);
    last != 0 && now_epoch_ms().saturating_sub(last) <= within_ms
}

/// Pure predicate deciding whether hover-to-scroll should intercept wheel events via `WH_MOUSE_LL`.
/// In Stage-1 (`!active_mode`), Klip holds `WS_EX_NOACTIVATE` and never receives native focus even if
/// Windows falls back `GetForegroundWindow()` to `main_hwnd` (e.g. after Tray/Taskbar activation).
pub fn should_forward_hover_wheel(
    overlay_visible: bool,
    dragging: bool,
    active_mode: bool,
    main_hwnd: isize,
    fg_hwnd: isize,
) -> bool {
    overlay_visible && !dragging && main_hwnd != 0 && (!active_mode || fg_hwnd != main_hwnd)
}

/// Pure predicate deciding whether an `EVENT_SYSTEM_FOREGROUND` transition should dismiss the overlay.
/// Pin-open (`keep_open == true`) prevents auto-dismiss when switching across target apps.
pub fn should_dismiss_on_foreground_change(
    overlay_visible: bool,
    active_mode: bool,
    dragging: bool,
    keep_open: bool,
    since_shown_ms: u64,
    new_fg: isize,
    main_hwnd: isize,
    last_target_hwnd: isize,
) -> bool {
    if !overlay_visible || active_mode || dragging || keep_open || since_shown_ms <= 150 {
        return false;
    }
    new_fg != 0 && new_fg != main_hwnd && new_fg != last_target_hwnd
}

/// Returns `true` for Windows shell/taskbar/tray chrome window classes that should not be treated
/// as paste targets when opening Klip from the System Tray or Taskbar.
pub fn is_shell_chrome_class(class_name: &str) -> bool {
    matches!(
        class_name,
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "TrayNotifyWnd"
            | "Progman"
            | "WorkerW"
            | "#32768"
    )
}

fn record_external_app_if_valid(hwnd: HWND) {
    if hwnd.0.is_null() {
        return;
    }
    let raw = hwnd.0 as isize;
    if raw == MAIN_HWND.load(Ordering::Relaxed) {
        return;
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == std::process::id() {
        return;
    }
    let cls = window_class_name(hwnd);
    if !is_shell_chrome_class(&cls) {
        LAST_EXTERNAL_APP_HWND.store(raw, Ordering::SeqCst);
    }
}

/// Resolves the best real application window to paste into when Klip is toggled.
/// When opened from the System Tray or Taskbar, `current_fg` may be a shell window or Klip's
/// own process; in that case, fall back to the most recent external app window.
pub fn resolve_paste_target_hwnd(current_fg: isize) -> isize {
    if current_fg != 0 && current_fg != MAIN_HWND.load(Ordering::SeqCst) {
        let hwnd = HWND(current_fg as *mut std::ffi::c_void);
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid != std::process::id() && !is_shell_chrome_class(&window_class_name(hwnd)) {
            LAST_EXTERNAL_APP_HWND.store(current_fg, Ordering::SeqCst);
            return current_fg;
        }
    }
    let cached = LAST_EXTERNAL_APP_HWND.load(Ordering::SeqCst);
    if cached != 0 && unsafe { IsWindow(HWND(cached as *mut std::ffi::c_void)).as_bool() } {
        cached
    } else {
        if cached != 0 {
            LAST_EXTERNAL_APP_HWND.store(0, Ordering::SeqCst);
        }
        current_fg
    }
}

/// Captures raw Win32 foreground + GUI thread focus/caret diagnostics for verification.
pub fn focus_state_diag() -> String {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return "fg=0x0 focus=0x0 caret=0x0".to_string();
        }
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(fg, Some(&mut pid));
        let mut gti = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if GetGUIThreadInfo(tid, &mut gti).is_ok() {
            format!(
                "fg=0x{:X} tid={tid} hwndFocus=0x{:X} hwndCaret=0x{:X} caretRect=({},{},{},{})",
                fg.0 as usize,
                gti.hwndFocus.0 as usize,
                gti.hwndCaret.0 as usize,
                gti.rcCaret.left,
                gti.rcCaret.top,
                gti.rcCaret.right,
                gti.rcCaret.bottom
            )
        } else {
            format!("fg=0x{:X} tid={tid} gti=ERR", fg.0 as usize)
        }
    }
}

fn window_class_name(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 128];
        let len = GetClassNameW(hwnd, &mut buf);
        if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::from("?")
        }
    }
}

unsafe extern "system" fn overlay_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid_subclass: usize,
    _dw_ref_data: usize,
) -> LRESULT {
    let is_main = hwnd.0 as isize == MAIN_HWND.load(Ordering::Relaxed);
    if is_main {
        if msg == WM_NCCALCSIZE && wparam.0 != 0 {
            // Strip all Win32 non-client frame margins (eliminates 6-8px white border on borderless toolwindow)
            return LRESULT(0);
        }
        if msg == WM_NCPAINT {
            // Suppress any residual OS non-client title bar / border painting
            return LRESULT(0);
        }
        if msg == WM_NCACTIVATE {
            // Prevent DefWindowProc from painting classic caption bar / title text ("Klip") on activation transitions
            return LRESULT(1);
        }
        if msg == WM_KLIP_UI_WAKE {
            if let Some(cb) = UI_WAKE_CB.lock().clone() {
                cb();
            }
            return LRESULT(0);
        }
        if msg == WM_ACTIVATE {
            let active_state = (wparam.0 & 0xFFFF) as u32;
            if active_state == 0
                && OVERLAY_VISIBLE.load(Ordering::SeqCst)
                && ACTIVE_MODE.load(Ordering::SeqCst)
                && !DRAGGING.load(Ordering::SeqCst)
                && since_shown_ms() > 350
            {
                if let Some(cb) = DISMISS_CB.lock().clone() {
                    cb("active_blur");
                }
            }
        }
        if msg == WM_ENTERSIZEMOVE {
            DRAGGING.store(true, Ordering::SeqCst);
        } else if msg == WM_EXITSIZEMOVE {
            DRAGGING.store(false, Ordering::SeqCst);
            let mut wr = RECT::default();
            if GetWindowRect(hwnd, &mut wr).is_ok() {
                if let Some(cb) = WINDOW_MOVED_CB.lock().clone() {
                    cb(wr.left, wr.top);
                }
            }
        }
    }
    if msg == WM_MOUSEACTIVATE && !ACTIVE_MODE.load(Ordering::SeqCst) {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

fn subclass_if_new(hwnd: HWND, label: &str) {
    let raw = hwnd.0 as isize;
    if raw == 0 {
        return;
    }
    let mut set = subclass_set().lock();
    if set.contains(&raw) {
        return;
    }
    let cls = window_class_name(hwnd);
    let ok = unsafe { SetWindowSubclass(hwnd, Some(overlay_subclass_proc), SUBCLASS_ID, 0).as_bool() };
    // Record attempted HWNDs even when cross-process WebView2 children reject SetWindowSubclass
    // so show_noactivate does not retry and flush trace logs on every Win+V press.
    set.insert(raw);
    win32_hotkey::trace_log(format!(
        "OVERLAY_SUBCLASS role={label} hwnd=0x{:X} class={cls} ok={ok}",
        raw as usize
    ));
}

unsafe extern "system" fn enum_child_proc(hwnd: HWND, _lparam: LPARAM) -> BOOL {
    subclass_if_new(hwnd, "child");
    BOOL(1)
}

/// Ensures the top-level HWND and all current WebView2 child HWNDs have the WM_MOUSEACTIVATE subclass.
pub fn ensure_subclasses(top_hwnd: HWND) {
    subclass_if_new(top_hwnd, "top");
    unsafe {
        let _ = EnumChildWindows(top_hwnd, Some(enum_child_proc), LPARAM(0));
    }
}

fn strip_nonclient_frame_styles(hwnd: HWND) {
    unsafe {
        let cur = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let chrome_mask = (WS_CAPTION.0
            | WS_THICKFRAME.0
            | WS_BORDER.0
            | WS_DLGFRAME.0
            | WS_SYSMENU.0
            | WS_MINIMIZEBOX.0
            | WS_MAXIMIZEBOX.0) as isize;
        let next = (cur & !chrome_mask) | (WS_POPUP.0 as isize);
        if next != cur {
            SetWindowLongPtrW(hwnd, GWL_STYLE, next);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

pub fn frame_geometry_diag(hwnd: HWND) -> String {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let mut wr = RECT::default();
        let mut cr = RECT::default();
        let _ = GetWindowRect(hwnd, &mut wr);
        let _ = GetClientRect(hwnd, &mut cr);
        let ww = wr.right - wr.left;
        let wh = wr.bottom - wr.top;
        let cw = cr.right - cr.left;
        let ch = cr.bottom - cr.top;
        let is_popup = (style & WS_POPUP.0) != 0;
        let has_sysmenu = (style & WS_SYSMENU.0) != 0;
        let has_appwin = (ex & WS_EX_APPWINDOW.0) != 0;
        format!(
            "style=0x{style:X} ex=0x{ex:X} popup={is_popup} sysmenu={has_sysmenu} appwin={has_appwin} win=({ww}x{wh}) client=({cw}x{ch}) nc_delta=({},{})",
            ww - cw,
            wh - ch
        )
    }
}

fn apply_noactivate_style(hwnd: HWND, enable_noactivate: bool) {
    strip_nonclient_frame_styles(hwnd);
    unsafe {
        let cur = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let base = cur & !(WS_EX_APPWINDOW.0 as isize);
        let next = if enable_noactivate {
            base | (WS_EX_NOACTIVATE.0 as isize) | (WS_EX_TOOLWINDOW.0 as isize)
        } else {
            (base & !(WS_EX_NOACTIVATE.0 as isize)) | (WS_EX_TOOLWINDOW.0 as isize)
        };
        if next != cur {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

/// Installs WS_EX_NOACTIVATE + subclassing at startup and clears Win32 caption text.
pub fn init_overlay(hwnd: HWND) {
    MAIN_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
    ACTIVE_MODE.store(false, Ordering::SeqCst);
    DRAGGING.store(false, Ordering::SeqCst);
    unsafe {
        let _ = SetWindowTextW(hwnd, w!(""));
    }
    apply_noactivate_style(hwnd, true);
    ensure_subclasses(hwnd);
}

fn set_escape_hotkey_enabled(enabled: bool) {
    let tid = DISMISS_THREAD_ID.load(Ordering::Relaxed);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(
                tid,
                WM_SET_ESC_HOTKEY,
                WPARAM(if enabled { 1 } else { 0 }),
                LPARAM(0),
            );
        }
    }
}

fn set_mouse_hook_enabled(enabled: bool) {
    let tid = DISMISS_THREAD_ID.load(Ordering::Relaxed);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(
                tid,
                WM_SET_MOUSE_HOOK,
                WPARAM(if enabled { 1 } else { 0 }),
                LPARAM(0),
            );
        }
    }
}

fn set_stage1_kb_hook_enabled(enabled: bool) {
    let tid = DISMISS_THREAD_ID.load(Ordering::Relaxed);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(
                tid,
                WM_SET_STAGE1_KB_HOOK,
                WPARAM(if enabled { 1 } else { 0 }),
                LPARAM(0),
            );
        }
    }
}

/// Shows the Klip overlay without stealing Win32 foreground activation or browser caret.
pub fn show_noactivate(hwnd: HWND) {
    MAIN_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
    ACTIVE_MODE.store(false, Ordering::SeqCst);
    apply_noactivate_style(hwnd, true);
    ensure_subclasses(hwnd);

    SHOWN_AT_MS.store(now_epoch_ms(), Ordering::SeqCst);
    OVERLAY_VISIBLE.store(true, Ordering::SeqCst);
    set_mouse_hook_enabled(true);
    set_stage1_kb_hook_enabled(true);
    set_escape_hotkey_enabled(true);

    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    win32_hotkey::trace_log(format!("FRAME_GEOM {}", frame_geometry_diag(hwnd)));
}

pub fn set_space_quicklook_armed(armed: bool) {
    SPACE_QUICKLOOK_ARMED.store(armed, Ordering::Relaxed);
}

/// Hides the overlay and resets back to Stage-1 non-activating mode.
pub fn hide_overlay(hwnd: HWND) {
    OVERLAY_VISIBLE.store(false, Ordering::SeqCst);
    ACTIVE_MODE.store(false, Ordering::SeqCst);
    KEEP_OPEN.store(false, Ordering::SeqCst);
    SPACE_QUICKLOOK_ARMED.store(false, Ordering::Relaxed);
    DRAGGING.store(false, Ordering::SeqCst);
    set_escape_hotkey_enabled(false);
    set_stage1_kb_hook_enabled(false);
    set_mouse_hook_enabled(false);
    apply_noactivate_style(hwnd, true);
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// Stage-2 Two-Stage Focus: explicitly promotes Klip to an active window when user clicks search/settings.
/// Uses AttachThreadInput fallback when Windows foreground lock blocks direct SetForegroundWindow.
pub fn promote_to_active(hwnd: HWND) {
    if !OVERLAY_VISIBLE.load(Ordering::SeqCst) {
        return;
    }
    ACTIVE_MODE.store(true, Ordering::SeqCst);
    set_escape_hotkey_enabled(false);
    set_stage1_kb_hook_enabled(false);
    apply_noactivate_style(hwnd, false);
    unsafe {
        let mut ok = SetForegroundWindow(hwnd).as_bool();
        if !ok {
            let fg = GetForegroundWindow();
            if !fg.0.is_null() && fg != hwnd {
                let fg_tid = GetWindowThreadProcessId(fg, None);
                let cur_tid = GetCurrentThreadId();
                if fg_tid != 0 && fg_tid != cur_tid {
                    let attached = AttachThreadInput(cur_tid, fg_tid, true).as_bool();
                    ok = SetForegroundWindow(hwnd).as_bool();
                    let _ = BringWindowToTop(hwnd);
                    if attached {
                        let _ = AttachThreadInput(cur_tid, fg_tid, false);
                    }
                }
            }
        }
        win32_hotkey::trace_log(format!(
            "OVERLAY_PROMOTE_ACTIVE hwnd=0x{:X} set_fg={ok} {}",
            hwnd.0 as usize,
            focus_state_diag()
        ));
    }
}

/// Returns Klip back to Stage-1 non-activating mode while keeping the overlay visible.
pub fn demote_to_noactivate(hwnd: HWND) {
    if !OVERLAY_VISIBLE.load(Ordering::SeqCst) {
        return;
    }
    ACTIVE_MODE.store(false, Ordering::SeqCst);
    apply_noactivate_style(hwnd, true);
    set_stage1_kb_hook_enabled(true);
    set_escape_hotkey_enabled(true);
}

/// Starts background dismiss watcher (outside-click WH_MOUSE_LL + EVENT_SYSTEM_FOREGROUND).
pub fn start_dismiss_watcher(on_dismiss: DismissCallback) {
    *DISMISS_CB.lock() = Some(on_dismiss);

    thread::Builder::new()
        .name("klip-overlay-dismiss".to_string())
        .spawn(|| unsafe {
            let tid = GetCurrentThreadId();
            // Force Win32 to create this thread's message queue BEFORE publishing `DISMISS_THREAD_ID`,
            // preventing `PostThreadMessageW` from silently failing on the very first `show_noactivate`.
            let mut init_msg = MSG::default();
            let _ = PeekMessageW(&mut init_msg, None, 0, 0, PM_NOREMOVE);
            DISMISS_THREAD_ID.store(tid, Ordering::SeqCst);

            let hmod = GetModuleHandleW(None).unwrap_or_default();
            // Dynamic WH_MOUSE_LL + Stage-1 WH_KEYBOARD_LL lifecycle: installed only while overlay is visible to keep idle CPU at 0%.
            let mut mouse_hook: Option<HHOOK> = None;
            let mut stage1_kb_hook: Option<HHOOK> = None;
            let mut esc_registered = false;

            if OVERLAY_VISIBLE.load(Ordering::SeqCst) {
                mouse_hook =
                    SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), hmod, 0).ok();
                if !ACTIVE_MODE.load(Ordering::SeqCst) {
                    clear_swallowed_stage1_vks();
                    stage1_kb_hook = SetWindowsHookExW(
                        WH_KEYBOARD_LL,
                        Some(low_level_stage1_keyboard_proc),
                        hmod,
                        0,
                    )
                    .ok();
                    esc_registered = RegisterHotKey(
                        HWND(std::ptr::null_mut()),
                        ESCAPE_HOTKEY_ID,
                        HOT_KEY_MODIFIERS(MOD_NOREPEAT.0),
                        VK_ESCAPE.0 as u32,
                    )
                    .is_ok();
                }
            }

            record_external_app_if_valid(GetForegroundWindow());

            let fg_hook: HWINEVENTHOOK = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(win_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );

            win32_hotkey::trace_log(format!(
                "DISMISS_WATCHER_START tid={tid} mouse_hook=dynamic kb_hook=dynamic fg_hook={}",
                !fg_hook.0.is_null()
            ));

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                if msg.message == WM_SET_MOUSE_HOOK {
                    let want = msg.wParam.0 != 0;
                    if want && mouse_hook.is_none() {
                        mouse_hook =
                            SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), hmod, 0).ok();
                    } else if !want {
                        if let Some(h) = mouse_hook.take() {
                            let _ = UnhookWindowsHookEx(h);
                        }
                    }
                } else if msg.message == WM_SET_STAGE1_KB_HOOK {
                    let want = msg.wParam.0 != 0;
                    if want && stage1_kb_hook.is_none() {
                        clear_swallowed_stage1_vks();
                        stage1_kb_hook = SetWindowsHookExW(
                            WH_KEYBOARD_LL,
                            Some(low_level_stage1_keyboard_proc),
                            hmod,
                            0,
                        )
                        .ok();
                    } else if !want {
                        if let Some(h) = stage1_kb_hook.take() {
                            let _ = UnhookWindowsHookEx(h);
                        }
                        clear_swallowed_stage1_vks();
                    }
                } else if msg.message == WM_SET_ESC_HOTKEY {
                    let want = msg.wParam.0 != 0;
                    if want && !esc_registered {
                        esc_registered = RegisterHotKey(
                            HWND(std::ptr::null_mut()),
                            ESCAPE_HOTKEY_ID,
                            HOT_KEY_MODIFIERS(MOD_NOREPEAT.0),
                            VK_ESCAPE.0 as u32,
                        )
                        .is_ok();
                    } else if !want && esc_registered {
                        let _ = UnregisterHotKey(HWND(std::ptr::null_mut()), ESCAPE_HOTKEY_ID);
                        esc_registered = false;
                    }
                } else if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == ESCAPE_HOTKEY_ID {
                    if OVERLAY_VISIBLE.load(Ordering::SeqCst)
                        && !ACTIVE_MODE.load(Ordering::SeqCst)
                        && !KEEP_OPEN.load(Ordering::SeqCst)
                    {
                        if let Some(cb) = KEY_CB.lock().clone() {
                            cb(OverlayKey::Escape);
                        } else if let Some(cb) = DISMISS_CB.lock().clone() {
                            cb("escape_hotkey");
                        }
                    }
                } else if msg.message == WM_FORWARD_STAGE1_KEY {
                    if OVERLAY_VISIBLE.load(Ordering::SeqCst) && !ACTIVE_MODE.load(Ordering::SeqCst) {
                        if let Some(key) = OverlayKey::decode(msg.wParam.0, msg.lParam.0) {
                            win32_hotkey::trace_log(format!(
                                "STAGE1_KEY_INTERCEPT key={key:?} {}",
                                focus_state_diag()
                            ));
                            if let Some(cb) = KEY_CB.lock().clone() {
                                cb(key);
                            }
                        }
                    }
                } else if msg.message == WM_FORWARD_WHEEL {
                    let raw = MAIN_HWND.load(Ordering::Relaxed);
                    let fg = GetForegroundWindow().0 as isize;
                    if should_forward_hover_wheel(
                        OVERLAY_VISIBLE.load(Ordering::SeqCst),
                        DRAGGING.load(Ordering::SeqCst),
                        ACTIVE_MODE.load(Ordering::SeqCst),
                        raw,
                        fg,
                    ) {
                        let horizontal = msg.wParam.0 != 0;
                        let raw_delta = msg.lParam.0 as i16;
                        let lines = system_wheel_scroll_lines();
                        let px = wheel_delta_to_pixels(raw_delta, lines, horizontal);
                        let (dx, dy) = if horizontal { (px, 0.0) } else { (0.0, px) };
                        if let Some(cb) = WHEEL_CB.lock().clone() {
                            cb(dx, dy);
                        }
                    }
                } else if msg.message == WM_DISMISS_OVERLAY {
                    let reason = match msg.wParam.0 {
                        1 => {
                            LAST_OUTSIDE_DISMISS_MS.store(now_epoch_ms(), Ordering::SeqCst);
                            "outside_click"
                        }
                        2 => "foreground_changed",
                        _ => "unknown",
                    };
                    if OVERLAY_VISIBLE.load(Ordering::SeqCst) {
                        if let Some(cb) = DISMISS_CB.lock().clone() {
                            cb(reason);
                        }
                    }
                } else {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            if esc_registered {
                let _ = UnregisterHotKey(HWND(std::ptr::null_mut()), ESCAPE_HOTKEY_ID);
            }
            if let Some(h) = stage1_kb_hook {
                let _ = UnhookWindowsHookEx(h);
            }
            if let Some(h) = mouse_hook {
                let _ = UnhookWindowsHookEx(h);
            }
            if !fg_hook.0.is_null() {
                let _ = UnhookWinEvent(fg_hook);
            }
        })
        .expect("Failed to spawn overlay dismiss watcher thread");
}

unsafe extern "system" fn low_level_stage1_keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0
        && OVERLAY_VISIBLE.load(Ordering::Relaxed)
        && !ACTIVE_MODE.load(Ordering::Relaxed)
        && !KEEP_OPEN.load(Ordering::Relaxed)
    {
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let injected = (kb.flags.0 & 0x10) != 0;
        if !injected {
            let msg = wparam.0 as u32;
            let vk = kb.vkCode;
            if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                let alt = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
                let win = ((GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0)
                    || ((GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0);

                if let Some(ov_key) = classify_stage1_key(vk, ctrl, shift, alt, win) {
                    if ov_key == OverlayKey::Space
                        && !SPACE_QUICKLOOK_ARMED.load(Ordering::Relaxed)
                    {
                        return CallNextHookEx(None, code, wparam, lparam);
                    }
                    if (vk as usize) < SWALLOWED_STAGE1_VKS.len() {
                        SWALLOWED_STAGE1_VKS[vk as usize].store(true, Ordering::Relaxed);
                    }
                    let tid = DISMISS_THREAD_ID.load(Ordering::Relaxed);
                    if tid != 0 {
                        let (tag, data) = ov_key.encode();
                        let _ = PostThreadMessageW(
                            tid,
                            WM_FORWARD_STAGE1_KEY,
                            WPARAM(tag),
                            LPARAM(data),
                        );
                    }
                    return LRESULT(1);
                }
            } else if msg == WM_KEYUP || msg == WM_SYSKEYUP {
                if (vk as usize) < SWALLOWED_STAGE1_VKS.len()
                    && SWALLOWED_STAGE1_VKS[vk as usize].swap(false, Ordering::Relaxed)
                {
                    return LRESULT(1);
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

unsafe extern "system" fn low_level_mouse_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 && OVERLAY_VISIBLE.load(Ordering::Relaxed) && !DRAGGING.load(Ordering::Relaxed) {
        let msg = wparam.0 as u32;
        if msg == WM_MOUSEWHEEL || msg == WM_MOUSEHWHEEL {
            let raw = MAIN_HWND.load(Ordering::Relaxed);
            // Forward hover-wheel in Stage-1 even if Windows fell back foreground to `raw`,
            // as well as in Stage-2 when foreground focus is elsewhere.
            if should_forward_hover_wheel(
                OVERLAY_VISIBLE.load(Ordering::Relaxed),
                DRAGGING.load(Ordering::Relaxed),
                ACTIVE_MODE.load(Ordering::Relaxed),
                raw,
                GetForegroundWindow().0 as isize,
            ) {
                let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
                let mut rect = RECT::default();
                if GetWindowRect(HWND(raw as *mut std::ffi::c_void), &mut rect).is_ok() {
                    let pt = POINT { x: info.pt.x, y: info.pt.y };
                    if PtInRect(&rect, pt).as_bool() {
                        // Z-order check: only hijack scroll if Klip is actually the topmost window at cursor
                        let hit = WindowFromPoint(pt);
                        let hit_raw = hit.0 as isize;
                        let root = if !hit.0.is_null() {
                            GetAncestor(hit, GA_ROOT).0 as isize
                        } else {
                            0
                        };
                        if hit_raw == raw || root == raw {
                            let tid = DISMISS_THREAD_ID.load(Ordering::Relaxed);
                            if tid != 0 {
                                let raw_delta = extract_wheel_delta(info.mouseData);
                                let horiz = usize::from(msg == WM_MOUSEHWHEEL);
                                let _ = PostThreadMessageW(
                                    tid,
                                    WM_FORWARD_WHEEL,
                                    WPARAM(horiz),
                                    LPARAM(raw_delta as isize),
                                );
                            }
                            // Swallow wheel event so underlying app does not scroll while hovering Klip
                            return LRESULT(1);
                        }
                    }
                }
            }
        } else if msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN || msg == WM_MBUTTONDOWN {
            if !KEEP_OPEN.load(Ordering::Relaxed) && since_shown_ms() > 150 {
                let raw = MAIN_HWND.load(Ordering::Relaxed);
                if raw != 0 {
                    let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
                    let mut rect = RECT::default();
                    if GetWindowRect(HWND(raw as *mut std::ffi::c_void), &mut rect).is_ok() {
                        let inside = PtInRect(&rect, POINT { x: info.pt.x, y: info.pt.y }).as_bool();
                        if !inside {
                            let tid = DISMISS_THREAD_ID.load(Ordering::Relaxed);
                            if tid != 0 {
                                let _ = PostThreadMessageW(
                                    tid,
                                    WM_DISMISS_OVERLAY,
                                    WPARAM(1),
                                    LPARAM(0),
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if event != EVENT_SYSTEM_FOREGROUND {
        return;
    }
    record_external_app_if_valid(hwnd);
    let new_fg = hwnd.0 as isize;
    if should_dismiss_on_foreground_change(
        OVERLAY_VISIBLE.load(Ordering::Relaxed),
        ACTIVE_MODE.load(Ordering::Relaxed),
        DRAGGING.load(Ordering::Relaxed),
        KEEP_OPEN.load(Ordering::Relaxed),
        since_shown_ms(),
        new_fg,
        MAIN_HWND.load(Ordering::Relaxed),
        LAST_TARGET_HWND.load(Ordering::Relaxed),
    ) {
        let tid = DISMISS_THREAD_ID.load(Ordering::Relaxed);
        if tid != 0 {
            let _ = PostThreadMessageW(tid, WM_DISMISS_OVERLAY, WPARAM(2), LPARAM(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        classify_stage1_key, extract_wheel_delta, is_shell_chrome_class,
        should_dismiss_on_foreground_change, should_forward_hover_wheel, wheel_delta_to_pixels,
        OverlayKey,
    };

    #[test]
    fn stage1_key_classifier_routes_navigation_and_preserves_typing_and_system_shortcuts() {
        assert_eq!(
            classify_stage1_key(0x20, false, false, false, false),
            Some(OverlayKey::Space)
        );
        assert_eq!(
            classify_stage1_key(0x20, true, false, false, false),
            Some(OverlayKey::Space)
        );
        assert_eq!(
            classify_stage1_key(0x28, false, false, false, false),
            Some(OverlayKey::ArrowDown)
        );
        assert_eq!(
            classify_stage1_key(0x26, false, false, false, false),
            Some(OverlayKey::ArrowUp)
        );
        assert_eq!(
            classify_stage1_key(0x0D, false, true, false, false),
            Some(OverlayKey::Enter { shift: true })
        );
        assert_eq!(
            classify_stage1_key(0x1B, false, false, false, false),
            Some(OverlayKey::Escape)
        );
        assert_eq!(
            classify_stage1_key(0x5A, true, false, false, false),
            Some(OverlayKey::CtrlZ)
        );
        assert_eq!(
            classify_stage1_key(0x33, true, true, false, false),
            Some(OverlayKey::CtrlDigit {
                digit: 3,
                shift: true
            })
        );
        // Plain letter typing passes through to underlying app in Stage-1
        assert_eq!(classify_stage1_key(0x41, false, false, false, false), None);
        // Win+* and Alt+* system shortcuts never intercepted
        assert_eq!(classify_stage1_key(0x56, false, false, false, true), None);
        assert_eq!(classify_stage1_key(0x56, false, false, true, false), None);

        // Round-trip encode/decode for all variants
        for key in [
            OverlayKey::Space,
            OverlayKey::ArrowUp,
            OverlayKey::ArrowDown,
            OverlayKey::Home,
            OverlayKey::End,
            OverlayKey::Enter { shift: false },
            OverlayKey::Enter { shift: true },
            OverlayKey::Escape,
            OverlayKey::Delete { shift: false },
            OverlayKey::Delete { shift: true },
            OverlayKey::CtrlF,
            OverlayKey::CtrlP,
            OverlayKey::CtrlZ,
            OverlayKey::CtrlComma,
            OverlayKey::CtrlDigit {
                digit: 9,
                shift: true,
            },
        ] {
            let (t, d) = key.encode();
            assert_eq!(OverlayKey::decode(t, d), Some(key));
        }
    }

    #[test]
    fn extract_wheel_delta_decodes_signed_i16_high_word() {
        let pack = |delta: i16| -> u32 { ((delta as u16) as u32) << 16 };
        assert_eq!(extract_wheel_delta(pack(120)), 120);
        assert_eq!(extract_wheel_delta(pack(-120)), -120);
        assert_eq!(extract_wheel_delta(pack(15)), 15);
        assert_eq!(extract_wheel_delta(pack(-15)), -15);
        assert_eq!(extract_wheel_delta(0), 0);
        // Low-word flags must be ignored
        assert_eq!(extract_wheel_delta(pack(-120) | 0x0000_FFFF), -120);
    }

    #[test]
    fn wheel_delta_handles_standard_detents_and_precision_touchpad() {
        // Scroll down (-120) with 3 lines -> positive scrollTop (+84px)
        assert!((wheel_delta_to_pixels(-120, 3, false) - 84.0).abs() < 1e-6);
        // Scroll up (+120) with 3 lines -> negative scrollTop (-84px)
        assert!((wheel_delta_to_pixels(120, 3, false) + 84.0).abs() < 1e-6);
        // Precision touchpad small high-res tick (-15 / +15) -> +10.5px / -10.5px
        assert!((wheel_delta_to_pixels(-15, 3, false) - 10.5).abs() < 1e-6);
        assert!((wheel_delta_to_pixels(15, 3, false) + 10.5).abs() < 1e-6);
        // Horizontal wheel (+120 / -120 / +15 / -15) -> positive/negative scrollLeft
        assert!((wheel_delta_to_pixels(120, 3, true) - 84.0).abs() < 1e-6);
        assert!((wheel_delta_to_pixels(-120, 3, true) + 84.0).abs() < 1e-6);
        assert!((wheel_delta_to_pixels(15, 3, true) - 10.5).abs() < 1e-6);
        assert!((wheel_delta_to_pixels(-15, 3, true) + 10.5).abs() < 1e-6);
        // Zero lines clamps to 1
        assert!((wheel_delta_to_pixels(-120, 0, false) - 28.0).abs() < 1e-6);
    }

    #[test]
    fn hover_wheel_forwards_in_stage1_even_if_tray_left_foreground_on_main_hwnd() {
        let main = 0x1234isize;
        let other = 0x5678isize;
        // Stage-1 (active_mode=false): forwards even when fg == main_hwnd (System Tray click case)
        assert!(should_forward_hover_wheel(true, false, false, main, main));
        assert!(should_forward_hover_wheel(true, false, false, main, other));
        // Stage-2 (active_mode=true): native winit handles wheel when fg == main_hwnd, hook handles fg != main_hwnd
        assert!(!should_forward_hover_wheel(true, false, true, main, main));
        assert!(should_forward_hover_wheel(true, false, true, main, other));
        // Never forwards when hidden, dragging, or main_hwnd missing
        assert!(!should_forward_hover_wheel(false, false, false, main, other));
        assert!(!should_forward_hover_wheel(true, true, false, main, other));
        assert!(!should_forward_hover_wheel(true, false, false, 0, other));
    }

    #[test]
    fn shell_chrome_class_identifies_tray_and_taskbar_windows() {
        assert!(is_shell_chrome_class("Shell_TrayWnd"));
        assert!(is_shell_chrome_class("NotifyIconOverflowWindow"));
        assert!(is_shell_chrome_class("TopLevelWindowForOverflowXamlIsland"));
        assert!(is_shell_chrome_class("#32768"));
        assert!(!is_shell_chrome_class("Chrome_WidgetWin_1"));
        assert!(!is_shell_chrome_class("Notepad"));
    }

    #[test]
    fn foreground_change_respects_keep_open_and_target() {
        let main = 0x1000isize;
        let target_a = 0x2000isize;
        let target_b = 0x3000isize;

        // Unpinned: switching to a different app dismisses after grace period
        assert!(should_dismiss_on_foreground_change(
            true, false, false, false, 200, target_b, main, target_a
        ));
        // Pin-open: switching to another app must NOT dismiss
        assert!(!should_dismiss_on_foreground_change(
            true, false, false, true, 200, target_b, main, target_a
        ));
        // Same target or main window or grace period or active/dragging/hidden never dismiss
        assert!(!should_dismiss_on_foreground_change(
            true, false, false, false, 200, target_a, main, target_a
        ));
        assert!(!should_dismiss_on_foreground_change(
            true, false, false, false, 200, main, main, target_a
        ));
        assert!(!should_dismiss_on_foreground_change(
            true, false, false, false, 150, target_b, main, target_a
        ));
        assert!(!should_dismiss_on_foreground_change(
            true, true, false, false, 200, target_b, main, target_a
        ));
        assert!(!should_dismiss_on_foreground_change(
            true, false, true, false, 200, target_b, main, target_a
        ));
        assert!(!should_dismiss_on_foreground_change(
            false, false, false, false, 200, target_b, main, target_a
        ));
    }
}
