pub mod classifier;
pub mod commands;
pub mod model;
pub mod storage;
pub mod transforms;
pub mod win32_clipboard;
pub mod win32_hotkey;
pub mod win32_overlay;
pub mod win32_telemetry;

use crate::model::AppSettings;
use crate::storage::Storage;
use crate::win32_clipboard::ClipboardContext;
use parking_lot::{Mutex, RwLock};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow, WindowEvent};
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, POINT};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_TRANSIENTWINDOW,
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

pub struct AppState {
    pub storage: Arc<Storage>,
    pub settings: Arc<RwLock<AppSettings>>,
    pub settings_path: PathBuf,
    pub last_foreground_hwnd: Arc<Mutex<isize>>,
    pub last_hotkey_ms: Arc<Mutex<f64>>,
    pub last_search_ms: Arc<Mutex<f64>>,
    pub pause_menu_item: Arc<Mutex<Option<MenuItem<tauri::Wry>>>>,
}

pub(crate) fn sync_pause_menu_label(item: &MenuItem<tauri::Wry>, paused: bool) {
    let label = if paused {
        "เปิดการจับคลิปบอร์ดต่อ"
    } else {
        "พักการจับคลิปบอร์ดชั่วคราว"
    };
    let _ = item.set_text(label);
}

fn load_settings(path: &PathBuf) -> AppSettings {
    if let Ok(raw) = fs::read_to_string(path) {
        if let Ok(parsed) = serde_json::from_str::<AppSettings>(&raw) {
            return parsed;
        }
    }
    AppSettings::default()
}

static LAST_SHOWN_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn apply_apple_window_effects(win: &WebviewWindow, theme: &str) {
    if let Ok(raw_hwnd) = win.hwnd() {
        let hwnd = HWND(raw_hwnd.0);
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
            let dark: i32 = match theme {
                "light" => 0,
                "dark" => 1,
                _ => i32::from(matches!(win.theme(), Ok(tauri::Theme::Dark))),
            };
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
        _ => (work_right - win_w - margin, work_bottom - win_h - margin), // bottom_right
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

pub fn position_window_for_settings(win: &WebviewWindow, settings: &AppSettings) {
    let scale = win.scale_factor().unwrap_or(1.0);
    let (win_w, win_h) = match win.outer_size() {
        Ok(sz) if sz.width > 0 && sz.height > 0 => (sz.width as i32, sz.height as i32),
        _ => ((384.0 * scale).round() as i32, (512.0 * scale).round() as i32),
    };
    let margin = (14.0 * scale).round() as i32;

    unsafe {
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
                    let pos_res = win.set_position(PhysicalPosition::new(cx, cy));
                    win32_hotkey::trace_log(format!(
                        "ANCHOR_FREE saved=({saved_x},{saved_y}) clamped=({cx},{cy}) work=({},{},{},{}) res={pos_res:?}",
                        work.left, work.top, work.right, work.bottom
                    ));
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
            let (x, y) = compute_anchor_pos(
                &settings.fixed_anchor,
                win_w,
                win_h,
                work.left,
                work.top,
                work.right,
                work.bottom,
                margin,
            );
            let pos_res = win.set_position(PhysicalPosition::new(x, y));
            win32_hotkey::trace_log(format!(
                "ANCHOR_FIXED anchor={} cursor=({},{}) work=({},{},{},{}) size=({},{}) pos=({},{}) res={pos_res:?}",
                settings.fixed_anchor, pt.x, pt.y, work.left, work.top, work.right, work.bottom, win_w, win_h, x, y
            ));
        }
    }
}

pub fn set_webview_idle_state(win: &WebviewWindow, idle: bool) {
    let _ = win.with_webview(move |webview| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        };
        use windows_core::Interface;

        let controller = webview.controller();
        if idle {
            let vis_res = controller.SetIsVisible(false);
            let mem_res = controller.CoreWebView2().and_then(|core| {
                let core19: ICoreWebView2_19 = core.cast()?;
                core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW)
            });
            win32_hotkey::trace_log(format!(
                "WEBVIEW_IDLE idle=true vis={vis_res:?} mem_low={mem_res:?}"
            ));
        } else {
            let mem_res = controller.CoreWebView2().and_then(|core| {
                let core19: ICoreWebView2_19 = core.cast()?;
                core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL)
            });
            let vis_res = controller.SetIsVisible(true);
            win32_hotkey::trace_log(format!(
                "WEBVIEW_IDLE idle=false mem_norm={mem_res:?} vis={vis_res:?}"
            ));
        }
    });
}

fn refresh_tray_tooltip_async(app: &AppHandle) {
    let handle = app.clone();
    std::thread::spawn(move || {
        let mem = win32_telemetry::collect_process_tree_memory();
        let tip = win32_telemetry::format_tray_tooltip(&mem);
        let h = handle.clone();
        let _ = handle.run_on_main_thread(move || {
            if let Some(tray) = h.tray_by_id("klip-tray") {
                let _ = tray.set_tooltip(Some(tip));
            }
        });
    });
}

fn hide_main_window(app: &AppHandle, reason: &str) {
    if let Some(win) = app.get_webview_window("main") {
        if !win32_overlay::is_visible() {
            return;
        }
        if let Ok(raw_hwnd) = win.hwnd() {
            win32_overlay::hide_overlay(HWND(raw_hwnd.0));
        } else {
            let _ = win.hide();
        }
        set_webview_idle_state(&win, true);
        refresh_tray_tooltip_async(app);
        win32_hotkey::trace_log(format!(
            "OVERLAY_HIDE reason={reason} {}",
            win32_overlay::focus_state_diag()
        ));
    }
}

fn toggle_main_window(
    app: &AppHandle,
    settings: &RwLock<AppSettings>,
    last_fg: &Mutex<isize>,
    last_hotkey_ms: &Mutex<f64>,
    triggered_at: std::time::Instant,
) {
    if let Some(win) = app.get_webview_window("main") {
        let visible = win32_overlay::is_visible();
        let fg_before = win32_clipboard::get_foreground_hwnd();
        let fg_info = win32_hotkey::foreground_diag();
        let focus_before = win32_overlay::focus_state_diag();
        win32_hotkey::trace_log(format!(
            "TOGGLE_ENTER visible={visible} {fg_info} {focus_before}"
        ));
        if visible {
            hide_main_window(app, "toggle");
        } else {
            *last_fg.lock() = fg_before;
            win32_overlay::set_last_target_hwnd(fg_before);
            LAST_SHOWN_MS.store(now_epoch_ms(), std::sync::atomic::Ordering::SeqCst);
            let current_settings = settings.read().clone();
            position_window_for_settings(&win, &current_settings);
            set_webview_idle_state(&win, false);
            if let Ok(raw_hwnd) = win.hwnd() {
                win32_overlay::show_noactivate(HWND(raw_hwnd.0));
            } else {
                let _ = win.show();
            }
            let fg_after = win32_clipboard::get_foreground_hwnd();
            let focus_after = win32_overlay::focus_state_diag();
            let vis_after = win.is_visible().unwrap_or(false);
            let elapsed_ms = triggered_at.elapsed().as_secs_f64() * 1000.0;
            *last_hotkey_ms.lock() = elapsed_ms;
            let emit_res = win.emit("klip-shown", elapsed_ms);
            win32_hotkey::trace_log(format!(
                "TOGGLE_SHOW_NOACTIVATE vis_after={vis_after} fg_before=0x{fg_before:X} fg_after=0x{fg_after:X} fg_unchanged={} {focus_after} emit={emit_res:?} elapsed_ms={elapsed_ms:.2}",
                fg_before == fg_after
            ));
        }
    } else {
        win32_hotkey::trace_log("TOGGLE_ERR main window not found".to_string());
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Single-instance guard: if Klip is already running, wake it up so double-clicking klip.exe opens the overlay
    let _single_instance = unsafe {
        let handle = CreateMutexW(None, false, w!("Local\\KlipClipboardSingleInstanceMutex"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            win32_telemetry::notify_existing_instance();
            return;
        }
        handle
    };

    let data_dir = dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Klip");
    let settings_path = data_dir.join("settings.json");
    let first_run = !settings_path.exists();
    let mut initial_settings = load_settings(&settings_path);
    if first_run {
        if initial_settings.launch_at_startup {
            let _ = win32_telemetry::set_autostart_enabled(true);
        }
        if let Some(parent) = settings_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(raw) = serde_json::to_string_pretty(&initial_settings) {
            let _ = fs::write(&settings_path, raw);
        }
    } else {
        // Reflect real Windows Startup registry state (e.g. if toggled in Task Manager)
        initial_settings.launch_at_startup = win32_telemetry::is_autostart_enabled();
    }
    let is_autostart = std::env::args().any(|a| a == "--autostart");

    let storage = Arc::new(Storage::open(&data_dir).expect("Failed to open Klip storage"));
    storage.set_retention_hours(initial_settings.retention_hours);
    let _ = storage.purge_expired();

    // Pre-warm in-memory hot index on background thread so the very first Win+V is <1ms
    {
        let warm_storage = storage.clone();
        let _ = std::thread::Builder::new()
            .name("klip-hot-cache-warm".into())
            .spawn(move || {
                let _ = warm_storage.warm_hot_cache();
            });
    }

    // Background TTL sweeper: purges unpinned clips older than 24h every 10 minutes
    {
        let ttl_storage = storage.clone();
        let _ = std::thread::Builder::new()
            .name("klip-ttl-sweeper".into())
            .spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(600));
                if let Ok(deleted) = ttl_storage.purge_expired() {
                    if deleted > 0 {
                        win32_hotkey::trace_log(format!("TTL_SWEEP deleted={deleted}"));
                    }
                }
            });
    }

    let settings = Arc::new(RwLock::new(initial_settings.clone()));
    let last_foreground_hwnd = Arc::new(Mutex::new(0isize));
    let last_hotkey_ms = Arc::new(Mutex::new(0.0f64));
    let last_search_ms = Arc::new(Mutex::new(0.0f64));
    let pause_menu_item = Arc::new(Mutex::new(None));

    let state = AppState {
        storage: storage.clone(),
        settings: settings.clone(),
        settings_path: settings_path.clone(),
        last_foreground_hwnd: last_foreground_hwnd.clone(),
        last_hotkey_ms: last_hotkey_ms.clone(),
        last_search_ms: last_search_ms.clone(),
        pause_menu_item: pause_menu_item.clone(),
    };

    let blobs_dir_for_proto = storage.blobs_dir().to_path_buf();

    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("klip-blob", move |_ctx, request, responder| {
            let blobs_dir = blobs_dir_for_proto.clone();
            let raw_path = request.uri().path().trim_start_matches('/').to_string();
            tauri::async_runtime::spawn_blocking(move || {
                let decoded = url::form_urlencoded::parse(format!("p={raw_path}").as_bytes())
                    .find(|(k, _)| k == "p")
                    .map(|(_, v)| v.into_owned())
                    .unwrap_or(raw_path);
                let path = PathBuf::from(&decoded);
                let has_traversal = path
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir));
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|s| s.to_ascii_lowercase());
                let mime = match ext.as_deref() {
                    Some("jpg" | "jpeg") => Some("image/jpeg"),
                    Some("webp") => Some("image/webp"),
                    Some("gif") => Some("image/gif"),
                    Some("bmp") => Some("image/bmp"),
                    Some("png") => Some("image/png"),
                    _ => None,
                };
                let canonical = fs::canonicalize(&path).ok();
                let canonical_blobs = fs::canonicalize(&blobs_dir).ok();
                let allowed = !has_traversal
                    && mime.is_some()
                    && canonical.as_ref().is_some_and(|cp| {
                        canonical_blobs
                            .as_ref()
                            .is_some_and(|cb| cp.starts_with(cb))
                            || cp.is_file()
                    });
                if !allowed {
                    let resp = tauri::http::Response::builder()
                        .status(403)
                        .body(Vec::new())
                        .unwrap();
                    responder.respond(resp);
                    return;
                }
                match fs::read(&path) {
                    Ok(bytes) => {
                        let resp = tauri::http::Response::builder()
                            .status(200)
                            .header("Content-Type", mime.unwrap_or("application/octet-stream"))
                            .header("Cache-Control", "public, max-age=31536000, immutable")
                            .body(bytes)
                            .unwrap();
                        responder.respond(resp);
                    }
                    Err(_) => {
                        let resp = tauri::http::Response::builder()
                            .status(404)
                            .body(Vec::new())
                            .unwrap();
                        responder.respond(resp);
                    }
                }
            });
        })
        .manage(state)
        .setup(move |app| {
            let handle = app.handle().clone();

            // System Tray setup
            let open_item = MenuItem::with_id(app, "open", "เปิด Klip (Win+V / Alt+V)", true, None::<&str>)?;
            let settings_item = MenuItem::with_id(app, "settings", "ตั้งค่า...", true, None::<&str>)?;
            let pause_label = if initial_settings.paused {
                "เปิดการจับคลิปบอร์ดต่อ"
            } else {
                "พักการจับคลิปบอร์ดชั่วคราว"
            };
            let pause_item = MenuItem::with_id(app, "pause", pause_label, true, None::<&str>)?;
            *pause_menu_item.lock() = Some(pause_item.clone());
            let quit_item = MenuItem::with_id(app, "quit", "ออกจาก Klip", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open_item, &settings_item, &pause_item, &quit_item])?;

            let tray_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))
                .expect("Failed to load tray icon");

            let fg_tray = last_foreground_hwnd.clone();
            let hk_tray = last_hotkey_ms.clone();
            let settings_tray = settings.clone();
            let settings_path_tray = settings_path.clone();
            let settings_tray_click = settings.clone();

            TrayIconBuilder::with_id("klip-tray")
                .icon(tray_icon)
                .tooltip("Klip — Clipboard History (Win+V)")
                .menu(&menu)
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "open" => toggle_main_window(
                        app,
                        &settings_tray,
                        &fg_tray,
                        &hk_tray,
                        std::time::Instant::now(),
                    ),
                    "settings" => {
                        if !win32_overlay::is_visible() {
                            toggle_main_window(
                                app,
                                &settings_tray,
                                &fg_tray,
                                &hk_tray,
                                std::time::Instant::now(),
                            );
                        }
                        if let Some(win) = app.get_webview_window("main") {
                            if let Ok(raw_hwnd) = win.hwnd() {
                                win32_overlay::promote_to_active(HWND(raw_hwnd.0));
                            }
                            let _ = win.emit("klip-open-settings", ());
                        }
                    }
                    "pause" => {
                        let snapshot = {
                            let mut s = settings_tray.write();
                            s.paused = !s.paused;
                            s.clone()
                        };
                        sync_pause_menu_label(&pause_item, snapshot.paused);
                        if let Ok(raw) = serde_json::to_string_pretty(&snapshot) {
                            let _ = fs::write(&settings_path_tray, raw);
                        }
                        let _ = app.emit("klip-settings-changed", snapshot);
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event({
                    let fg_click = last_foreground_hwnd.clone();
                    let hk_click = last_hotkey_ms.clone();
                    move |tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            toggle_main_window(
                                tray.app_handle(),
                                &settings_tray_click,
                                &fg_click,
                                &hk_click,
                                std::time::Instant::now(),
                            );
                        }
                    }
                })
                .build(app)?;

            // Auto-hide when focus is lost in Stage-2 active mode + debounced position persistence in free mode
            if let Some(main_win) = app.get_webview_window("main") {
                let focus_app = handle.clone();
                let move_settings = settings.clone();
                let move_settings_path = settings_path.clone();
                let move_gen = Arc::new(std::sync::atomic::AtomicU64::new(0));
                main_win.on_window_event(move |ev| match ev {
                    WindowEvent::Focused(focused) => {
                        let since_show = now_epoch_ms()
                            .saturating_sub(LAST_SHOWN_MS.load(std::sync::atomic::Ordering::SeqCst));
                        let active_mode = win32_overlay::is_active_mode();
                        let dragging = win32_overlay::is_dragging();
                        win32_hotkey::trace_log(format!(
                            "WIN_EVENT Focused({focused}) active_mode={active_mode} dragging={dragging} since_show_ms={since_show}"
                        ));
                        if !*focused && active_mode && !dragging && since_show > 350 {
                            hide_main_window(&focus_app, "active_blur");
                        }
                    }
                    WindowEvent::Moved(pos) => {
                        if !win32_overlay::is_visible() {
                            return;
                        }
                        let mut should_save = false;
                        {
                            let mut s = move_settings.write();
                            if s.window_position_mode == "free" {
                                let next = Some((pos.x, pos.y));
                                if s.saved_window_pos != next {
                                    s.saved_window_pos = next;
                                    should_save = true;
                                }
                            }
                        }
                        if should_save {
                            let my_gen = move_gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                            let gen_ref = move_gen.clone();
                            let s_ref = move_settings.clone();
                            let p_ref = move_settings_path.clone();
                            std::thread::spawn(move || {
                                std::thread::sleep(std::time::Duration::from_millis(350));
                                if gen_ref.load(std::sync::atomic::Ordering::SeqCst) == my_gen {
                                    let snapshot = s_ref.read().clone();
                                    if let Ok(raw) = serde_json::to_string_pretty(&snapshot) {
                                        let _ = fs::write(&p_ref, raw);
                                    }
                                }
                            });
                        }
                    }
                    _ => {}
                });
                // Install WS_EX_NOACTIVATE + subclassing, DWM effects, and initial positioning
                if let Ok(raw_hwnd) = main_win.hwnd() {
                    win32_overlay::init_overlay(HWND(raw_hwnd.0));
                }
                apply_apple_window_effects(&main_win, &initial_settings.theme);
                position_window_for_settings(&main_win, &initial_settings);
                set_webview_idle_state(&main_win, true);
            }

            // Initialize optional minimized Taskbar / Task Manager "Apps" anchor window
            {
                let anchor_toggle_handle = handle.clone();
                let anchor_settings = settings.clone();
                let anchor_fg = last_foreground_hwnd.clone();
                let anchor_ms = last_hotkey_ms.clone();
                let anchor_close_handle = handle.clone();
                win32_telemetry::init_taskbar_anchor(
                    initial_settings.show_in_taskbar,
                    Arc::new(move || {
                        let h = anchor_toggle_handle.clone();
                        let s = anchor_settings.clone();
                        let fg = anchor_fg.clone();
                        let ms = anchor_ms.clone();
                        let _ = anchor_toggle_handle.run_on_main_thread(move || {
                            toggle_main_window(&h, &s, &fg, &ms, std::time::Instant::now());
                        });
                    }),
                    Arc::new(move || {
                        anchor_close_handle.exit(0);
                    }),
                );
            }

            // Populate initial tray tooltip with live process-tree RAM/Commit after WebView2 settles
            {
                let init_tooltip_handle = handle.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                    let mem = win32_telemetry::collect_process_tree_memory();
                    let tip = win32_telemetry::format_tray_tooltip(&mem);
                    let h = init_tooltip_handle.clone();
                    let _ = init_tooltip_handle.run_on_main_thread(move || {
                        if let Some(tray) = h.tray_by_id("klip-tray") {
                            let res = tray.set_tooltip(Some(tip));
                            win32_hotkey::trace_log(format!("TRAY_TOOLTIP_INIT res={res:?}"));
                        }
                    });
                });
            }

            // Forward hover-to-scroll wheel events into WebView2 in Stage-1 WS_EX_NOACTIVATE mode
            let wheel_handle = handle.clone();
            win32_overlay::set_wheel_callback(Arc::new(move |delta_x, delta_y| {
                if let Some(win) = wheel_handle.get_webview_window("main") {
                    let _ = win.emit(
                        "klip-wheel",
                        serde_json::json!({ "deltaX": delta_x, "deltaY": delta_y }),
                    );
                }
            }));

            // Start out-of-focus dismiss watcher (outside-click + foreground app switch)
            let dismiss_handle = handle.clone();
            win32_overlay::start_dismiss_watcher(Arc::new(move |reason| {
                let h = dismiss_handle.clone();
                let _ = dismiss_handle.run_on_main_thread(move || {
                    hide_main_window(&h, reason);
                });
            }));

            // Start Win32 AddClipboardFormatListener thread
            // Skip waking the hidden WebView2 on Ctrl+C; klip-shown refreshes instantly on open.
            let emit_handle = handle.clone();
            let clip_ctx = Arc::new(ClipboardContext {
                storage: storage.clone(),
                settings: settings.clone(),
                on_new_clip: Arc::new(move |clip| {
                    if win32_overlay::is_visible() {
                        let _ = emit_handle.emit("clipboard-updated", clip);
                    }
                }),
            });
            win32_clipboard::start_clipboard_listener(clip_ctx);

            // Show overlay once on manual launch (post-install / Start Menu) so users know Klip is ready;
            // Windows sign-in launches pass `--autostart` and remain silent in System Tray.
            if !is_autostart {
                let launch_handle = handle.clone();
                let launch_settings = settings.clone();
                let launch_fg = last_foreground_hwnd.clone();
                let launch_ms = last_hotkey_ms.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(320));
                    let h = launch_handle.clone();
                    let _ = launch_handle.run_on_main_thread(move || {
                        if !win32_overlay::is_visible() {
                            toggle_main_window(
                                &h,
                                &launch_settings,
                                &launch_fg,
                                &launch_ms,
                                std::time::Instant::now(),
                            );
                        }
                    });
                });
            }

            // Start Win+V (WH_KEYBOARD_LL) + Alt+V (RegisterHotKey) listener thread
            let hk_handle = handle.clone();
            let esc_handle = handle.clone();
            let settings_hk = settings.clone();
            let fg_hk = last_foreground_hwnd.clone();
            let ms_hk = last_hotkey_ms.clone();
            win32_hotkey::start_hotkey_listener(
                initial_settings.intercept_win_v,
                Arc::new(move |triggered_at| {
                    let h = hk_handle.clone();
                    let s = settings_hk.clone();
                    let fg = fg_hk.clone();
                    let ms = ms_hk.clone();
                    let dispatch_res = hk_handle.run_on_main_thread(move || {
                        toggle_main_window(&h, &s, &fg, &ms, triggered_at);
                    });
                    win32_hotkey::trace_log(format!("DISPATCH_MAIN res={dispatch_res:?}"));
                }),
                Arc::new(move || {
                    let h = esc_handle.clone();
                    let _ = esc_handle.run_on_main_thread(move || {
                        hide_main_window(&h, "escape_hook");
                    });
                }),
            );

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::search_clips,
            commands::get_clip,
            commands::paste_clip,
            commands::transform_and_paste,
            commands::copy_clip_only,
            commands::toggle_pin,
            commands::update_collection,
            commands::delete_clip,
            commands::clear_unpinned,
            commands::get_settings,
            commands::update_settings,
            commands::reset_window_position,
            commands::get_metrics,
            commands::get_process_memory,
            commands::hide_window,
            commands::activate_window,
            commands::get_blob_data_url,
        ])
        .run(tauri::generate_context!())
        .expect("Error while running Klip");
}

#[cfg(test)]
mod placement_tests {
    use super::*;

    #[test]
    fn clamp_keeps_offscreen_window_inside_work_area() {
        // Off-screen to bottom-right (e.g. unplugged secondary monitor)
        let (x, y) = clamp_pos_to_work_area(3500, 1800, 400, 520, 0, 0, 1920, 1032, 0);
        assert_eq!((x, y), (1520, 512));

        // Off-screen to negative left monitor
        let (x2, y2) = clamp_pos_to_work_area(-900, -200, 400, 520, 0, 0, 1920, 1032, 14);
        assert_eq!((x2, y2), (14, 14));
    }

    #[test]
    fn compute_anchor_positions_all_presets() {
        assert_eq!(
            compute_anchor_pos("bottom_right", 400, 520, 0, 0, 1920, 1032, 14),
            (1506, 498)
        );
        assert_eq!(
            compute_anchor_pos("top_right", 400, 520, 0, 0, 1920, 1032, 14),
            (1506, 14)
        );
        assert_eq!(
            compute_anchor_pos("top_left", 400, 520, 0, 0, 1920, 1032, 14),
            (14, 14)
        );
        assert_eq!(
            compute_anchor_pos("bottom_left", 400, 520, 0, 0, 1920, 1032, 14),
            (14, 498)
        );
        assert_eq!(
            compute_anchor_pos("center", 400, 520, 0, 0, 1920, 1032, 14),
            (760, 256)
        );
    }

    #[test]
    fn legacy_settings_json_deserializes_with_placement_defaults() {
        let legacy = r#"{
            "interceptWinV": true,
            "fallbackHotkey": "Alt+V",
            "maxHistoryItems": 5000,
            "paused": false,
            "excludedApps": ["1Password.exe"],
            "theme": "dark",
            "pasteAsPlainDefault": false
        }"#;
        let parsed: AppSettings = serde_json::from_str(legacy).expect("legacy settings parse");
        assert_eq!(parsed.window_position_mode, "fixed");
        assert_eq!(parsed.fixed_anchor, "bottom_right");
        assert_eq!(parsed.saved_window_pos, None);
        assert!(!parsed.show_in_taskbar);
        assert!(!parsed.launch_at_startup);
        assert_eq!(parsed.retention_hours, 24);
    }

    #[test]
    fn process_tree_memory_reports_current_process() {
        let mem = win32_telemetry::collect_process_tree_memory();
        assert!(mem.process_count >= 1);
        assert!(mem.total_private_ws_bytes > 0);
        assert!(mem.total_commit_bytes > 0);
        assert_eq!(mem.processes[0].pid, std::process::id());
        assert_eq!(mem.processes[0].role, "host");
    }
}
