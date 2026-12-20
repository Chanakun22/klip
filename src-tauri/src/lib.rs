pub mod classifier;
pub mod i18n;
pub mod model;
pub mod storage;
pub mod transforms;
pub mod ui;
pub mod ui_icons;
pub mod ui_theme;
pub mod updater;
pub mod win32_clipboard;
pub mod win32_hotkey;
pub mod win32_overlay;
pub mod win32_telemetry;

use crate::model::AppSettings;
use crate::storage::Storage;
use crate::ui::{BootContext, KlipIced, UiEvent};
use iced::futures::channel::mpsc as futures_mpsc;
use iced::{Font, Size};
use parking_lot::{Mutex, RwLock};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::core::w;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, POINT, RECT,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_TRANSIENTWINDOW,
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
};

#[derive(Debug)]
pub(crate) enum MainWinCmd {
    Toggle(Instant),
    Hide(&'static str),
    OpenSettings,
    TogglePause,
    Quit,
}

pub struct SharedRuntime {
    pub storage: Arc<Storage>,
    pub settings: Arc<RwLock<AppSettings>>,
    pub settings_path: PathBuf,
    pub last_foreground_hwnd: Arc<Mutex<isize>>,
    pub last_hotkey_ms: Arc<Mutex<f64>>,
    pub last_search_ms: Arc<Mutex<f64>>,
    pub single_instance_mutex: Mutex<Option<isize>>,
}

impl SharedRuntime {
    /// Releases the single-instance Win32 mutex so a newly updated child process can acquire it immediately.
    pub fn release_single_instance_mutex(&self) {
        if let Some(raw) = self.single_instance_mutex.lock().take() {
            if raw != 0 {
                unsafe {
                    let _ = CloseHandle(HANDLE(raw as *mut _));
                }
            }
        }
    }
}

pub(crate) struct TrayHandles {
    pub _tray: TrayIcon,
    pub open_item: MenuItem,
    pub settings_item: MenuItem,
    pub pause_item: MenuItem,
    pub quit_item: MenuItem,
}

impl TrayHandles {
    pub(crate) fn set_tooltip(&self, tip: String) {
        let _ = self._tray.set_tooltip(Some(tip));
    }

    pub(crate) fn sync_labels(&self, lang: i18n::Lang, paused: bool) {
        let s = lang.strings();
        self.open_item.set_text(s.tray_open);
        self.settings_item.set_text(s.tray_settings);
        self.pause_item
            .set_text(if paused { s.tray_resume } else { s.tray_pause });
        self.quit_item.set_text(s.tray_quit);
    }
}

fn load_settings(path: &PathBuf) -> AppSettings {
    if let Ok(raw) = fs::read_to_string(path) {
        if let Ok(parsed) = serde_json::from_str::<AppSettings>(&raw) {
            return parsed;
        }
    }
    AppSettings::default()
}

pub(crate) fn apply_apple_window_effects(hwnd: HWND, theme: &str) {
    unsafe {
        let corner = DWMWCP_ROUND;
        let r_corner = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            std::mem::size_of_val(&corner) as u32,
        );
        let backdrop = DWMSBT_TRANSIENTWINDOW;
        let r_backdrop = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const _ as *const _,
            std::mem::size_of_val(&backdrop) as u32,
        );
        let dark: i32 = i32::from(ui_theme::resolve_is_dark(theme));
        let r_dark = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            std::mem::size_of_val(&dark) as u32,
        );
        let border_color: u32 = DWMWA_COLOR_NONE;
        let r_border = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border_color as *const _ as *const _,
            std::mem::size_of_val(&border_color) as u32,
        );
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let r_ext = DwmExtendFrameIntoClientArea(hwnd, &margins);
        win32_hotkey::trace_log(format!(
            "DWM_EFFECTS corner={r_corner:?} backdrop={r_backdrop:?} dark={r_dark:?} border={r_border:?} extend={r_ext:?}"
        ));
    }
}

pub fn clamp_pos_to_work_area(
    x: i32,
    y: i32,
    win_w: i32,
    win_h: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
    margin: i32,
) -> (i32, i32) {
    let min_x = work_left + margin;
    let max_x = (work_right - win_w - margin).max(min_x);
    let min_y = work_top + margin;
    let max_y = (work_bottom - win_h - margin).max(min_y);
    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

pub fn compute_anchor_pos(
    anchor: &str,
    win_w: i32,
    win_h: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
    margin: i32,
) -> (i32, i32) {
    let (raw_x, raw_y) = match anchor {
        "top_right" => (work_right - win_w - margin, work_top + margin),
        "bottom_left" => (work_left + margin, work_bottom - win_h - margin),
        "top_left" => (work_left + margin, work_top + margin),
        "center" => (
            work_left + ((work_right - work_left - win_w) / 2),
            work_top + ((work_bottom - work_top - win_h) / 2),
        ),
        _ => (work_right - win_w - margin, work_bottom - win_h - margin),
    };
    clamp_pos_to_work_area(
        raw_x,
        raw_y,
        win_w,
        win_h,
        work_left,
        work_top,
        work_right,
        work_bottom,
        margin,
    )
}

/// Computes a cursor-anchored popup position (Fitts's Law) that flips left/up
/// near screen edges and clamps strictly inside the active monitor's work area.
pub fn compute_cursor_pos(
    cursor_x: i32,
    cursor_y: i32,
    win_w: i32,
    win_h: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
    margin: i32,
) -> (i32, i32) {
    let raw_x = if cursor_x + 12 + win_w > work_right - margin {
        cursor_x - win_w - 12
    } else {
        cursor_x + 12
    };
    let raw_y = if cursor_y + 16 + win_h > work_bottom - margin {
        cursor_y - win_h - 12
    } else {
        cursor_y + 16
    };
    clamp_pos_to_work_area(
        raw_x,
        raw_y,
        win_w,
        win_h,
        work_left,
        work_top,
        work_right,
        work_bottom,
        margin,
    )
}

pub fn position_window_for_settings(hwnd: HWND, settings: &AppSettings) {
    unsafe {
        let mut wr = RECT::default();
        let (win_w, win_h) = if GetWindowRect(hwnd, &mut wr).is_ok()
            && (wr.right - wr.left) > 0
            && (wr.bottom - wr.top) > 0
        {
            (wr.right - wr.left, wr.bottom - wr.top)
        } else {
            (384, 512)
        };
        let margin = 14;

        if settings.window_position_mode == "free" {
            if let Some((saved_x, saved_y)) = settings.saved_window_pos {
                let probe = POINT {
                    x: saved_x + win_w / 2,
                    y: saved_y + win_h / 2,
                };
                let hmon = MonitorFromPoint(probe, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    let work = mi.rcWork;
                    let (cx, cy) = clamp_pos_to_work_area(
                        saved_x,
                        saved_y,
                        win_w,
                        win_h,
                        work.left,
                        work.top,
                        work.right,
                        work.bottom,
                        0,
                    );
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        cx,
                        cy,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    return;
                }
            }
        }

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let work = mi.rcWork;
            let (x, y) = if settings.window_position_mode == "cursor" {
                compute_cursor_pos(
                    pt.x,
                    pt.y,
                    win_w,
                    win_h,
                    work.left,
                    work.top,
                    work.right,
                    work.bottom,
                    margin,
                )
            } else {
                compute_anchor_pos(
                    &settings.fixed_anchor,
                    win_w,
                    win_h,
                    work.left,
                    work.top,
                    work.right,
                    work.bottom,
                    margin,
                )
            };
            let _ = SetWindowPos(
                hwnd,
                None,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

fn load_tray_icon() -> Option<Icon> {
    let img = image::load_from_memory(include_bytes!("../icons/32x32.png"))
        .ok()?
        .into_rgba8();
    let (w, h) = img.dimensions();
    Icon::from_rgba(img.into_raw(), w, h).ok()
}

pub(crate) fn build_tray(
    initial_paused: bool,
    lang: i18n::Lang,
    enqueue_cmd: Arc<dyn Fn(MainWinCmd) + Send + Sync>,
) -> Option<TrayHandles> {
    let s = lang.strings();
    let open_item = MenuItem::with_id("open", s.tray_open, true, None);
    let settings_item = MenuItem::with_id("settings", s.tray_settings, true, None);
    let pause_label = if initial_paused {
        s.tray_resume
    } else {
        s.tray_pause
    };
    let pause_item = MenuItem::with_id("pause", pause_label, true, None);
    let quit_item = MenuItem::with_id("quit", s.tray_quit, true, None);

    let menu = Menu::new();
    let _ = menu.append_items(&[&open_item, &settings_item, &pause_item, &quit_item]);

    let icon = load_tray_icon()?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("Klip — Clipboard History (Win+V)")
        .with_icon(icon)
        .build()
        .ok()?;

    let enq_menu = enqueue_cmd.clone();
    MenuEvent::set_event_handler(Some(move |ev: MenuEvent| match ev.id.0.as_str() {
        "open" => enq_menu(MainWinCmd::Toggle(Instant::now())),
        "settings" => enq_menu(MainWinCmd::OpenSettings),
        "pause" => enq_menu(MainWinCmd::TogglePause),
        "quit" => enq_menu(MainWinCmd::Quit),
        _ => {}
    }));

    TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = ev
        {
            if !win32_overlay::is_visible()
                && win32_overlay::recently_dismissed_by_outside_click(300)
            {
                return;
            }
            enqueue_cmd(MainWinCmd::Toggle(Instant::now()));
        }
    }));

    Some(TrayHandles {
        _tray: tray,
        open_item,
        settings_item,
        pause_item,
        quit_item,
    })
}

/// Appends a single timestamped line to `%LOCALAPPDATA%\Klip\startup.log` (bounded at 32 KB)
/// so errors/panics under `#![windows_subsystem = "windows"]` are never lost silently.
pub(crate) fn append_startup_log(data_dir: &std::path::Path, msg: &str) {
    use std::io::Write;
    let _ = fs::create_dir_all(data_dir);
    let log_path = data_dir.join("startup.log");
    let truncate = fs::metadata(&log_path)
        .map(|m| m.len() > 32 * 1024)
        .unwrap_or(false);
    let mut opts = fs::OpenOptions::new();
    opts.create(true).write(true);
    if truncate {
        opts.truncate(true);
    } else {
        opts.append(true);
    }
    if let Ok(mut file) = opts.open(&log_path) {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(file, "[{secs}] {msg}");
    }
}

fn install_panic_hook(data_dir: PathBuf) {
    std::panic::set_hook(Box::new(move |info| {
        append_startup_log(&data_dir, &format!("PANIC: {info}"));
    }));
}

pub fn run() {
    let custom_data_dir = std::env::var_os("KLIP_DATA_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let data_dir = custom_data_dir.clone().unwrap_or_else(|| {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Klip")
    });
    install_panic_hook(data_dir.clone());

    // Single-instance guard (must run before cleanup_previous_update so a second launch
    // cannot delete an in-progress `.klip-update-*.tmp` staged by the active instance)
    let single_instance_raw = unsafe {
        let handle = CreateMutexW(None, false, w!("Local\\KlipClipboardSingleInstanceMutex"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            win32_telemetry::notify_existing_instance();
            return;
        }
        handle.ok().map(|h| h.0 as isize)
    };
    updater::cleanup_previous_update();

    let settings_path = data_dir.join("settings.json");
    let first_run = !settings_path.exists();
    let mut initial_settings = load_settings(&settings_path);
    let desired_autostart = initial_settings.launch_at_startup;
    if custom_data_dir.is_none() {
        match win32_telemetry::reconcile_autostart(desired_autostart) {
            Ok(effective) => {
                initial_settings.launch_at_startup = effective;
            }
            Err(e) => {
                append_startup_log(&data_dir, &format!("autostart reconcile failed: {e}"));
            }
        }
    }
    if first_run || initial_settings.launch_at_startup != desired_autostart {
        if let Some(parent) = settings_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(raw) = serde_json::to_string_pretty(&initial_settings) {
            let _ = fs::write(&settings_path, raw);
        }
    }
    let is_autostart = std::env::args().any(|a| a == "--autostart");

    let storage = Arc::new(Storage::open(&data_dir).expect("Failed to open Klip storage"));
    storage.set_retention_hours(initial_settings.retention_hours);
    let _ = storage.purge_expired();

    // Pre-warm hot cache
    {
        let warm_storage = storage.clone();
        let _ = std::thread::Builder::new()
            .name("klip-hot-cache-warm".into())
            .spawn(move || {
                let _ = warm_storage.warm_hot_cache();
            });
    }

    // Background TTL sweeper
    {
        let ttl_storage = storage.clone();
        let _ = std::thread::Builder::new()
            .name("klip-ttl-sweeper".into())
            .spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(600));
                let _ = ttl_storage.purge_expired();
            });
    }

    let rt = Arc::new(SharedRuntime {
        storage,
        settings: Arc::new(RwLock::new(initial_settings)),
        settings_path,
        last_foreground_hwnd: Arc::new(Mutex::new(0isize)),
        last_hotkey_ms: Arc::new(Mutex::new(0.0f64)),
        last_search_ms: Arc::new(Mutex::new(0.0f64)),
        single_instance_mutex: Mutex::new(single_instance_raw),
    });

    let (ui_tx, ui_rx) = futures_mpsc::unbounded::<UiEvent>();

    // Silent background update checker (5s startup delay = 0ms startup impact; rechecks every 6h)
    {
        let update_tx = ui_tx.clone();
        let _ = std::thread::Builder::new()
            .name("klip-update-checker".into())
            .spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(5));
                loop {
                    if let Ok(Some(release)) = updater::check_for_update() {
                        let _ = update_tx.unbounded_send(UiEvent::UpdateAvailable(release));
                    }
                    std::thread::sleep(std::time::Duration::from_secs(6 * 60 * 60));
                }
            });
    }
    let boot_holder = Mutex::new(Some(BootContext {
        rt,
        ui_tx,
        ui_rx: Arc::new(Mutex::new(Some(ui_rx))),
        is_autostart,
    }));

    iced::application(KlipIced::title, KlipIced::update, KlipIced::view)
        .subscription(KlipIced::subscription)
        .theme(KlipIced::theme)
        .style(KlipIced::style)
        .font(ui::UI_FONT_REGULAR_BYTES)
        .font(ui::UI_FONT_BOLD_BYTES)
        .default_font(Font::with_name(ui::UI_FONT_FAMILY))
        .window(iced::window::Settings {
            size: Size::new(384.0, 512.0),
            decorations: false,
            transparent: true,
            resizable: false,
            visible: false,
            level: iced::window::Level::AlwaysOnTop,
            ..Default::default()
        })
        .run_with(move || {
            let boot = boot_holder.lock().take().expect("BootContext consumed once");
            KlipIced::boot(boot)
        })
        .expect("Error while running Klip");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_and_anchor_basic() {
        let (x, y) = compute_anchor_pos("bottom_right", 384, 512, 0, 0, 1920, 1040, 14);
        assert_eq!((x, y), (1920 - 384 - 14, 1040 - 512 - 14));
    }

    #[test]
    fn cursor_pos_offsets_flips_and_clamps_across_monitors() {
        // Primary monitor center: straightforward (+12, +16) offset
        let (x, y) = compute_cursor_pos(500, 400, 384, 512, 0, 0, 1920, 1040, 14);
        assert_eq!((x, y), (512, 416));

        // Near bottom-right corner: flips left & up and stays inside work area
        let (x2, y2) = compute_cursor_pos(1850, 980, 384, 512, 0, 0, 1920, 1040, 14);
        assert_eq!((x2, y2), (1850 - 384 - 12, 980 - 512 - 12));
        assert!(x2 >= 14 && x2 + 384 <= 1920 - 14);
        assert!(y2 >= 14 && y2 + 512 <= 1040 - 14);

        // Secondary monitor with negative X work area: stays strictly inside [-1920 + 14, -384 - 14]
        let (x3, y3) = compute_cursor_pos(-1910, 50, 384, 512, -1920, 0, 0, 1040, 14);
        assert!(x3 >= -1920 + 14 && x3 + 384 <= -14);
        assert!(y3 >= 14 && y3 + 512 <= 1040 - 14);
    }
}
