use crate::model::{
    AppSettings, ClipItem, PasteResult, PerfMetrics, ProcessTreeMemory, SearchQuery, SearchResponse,
};
use crate::transforms::apply_transform;
use crate::{win32_clipboard, win32_hotkey, win32_overlay, win32_telemetry, AppState};
use base64::Engine;
use std::fs;
use std::path::Path;
use tauri::{AppHandle, Manager, State};
use windows::Win32::Foundation::HWND;

#[tauri::command]
pub async fn search_clips(
    state: State<'_, AppState>,
    query: SearchQuery,
) -> Result<SearchResponse, String> {
    let storage = state.storage.clone();
    let last_search_ms = state.last_search_ms.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let resp = storage.search(&query)?;
        *last_search_ms.lock() = resp.search_ms;
        Ok(resp)
    })
    .await
    .map_err(|e| format!("search task join error: {e}"))?
}

#[tauri::command]
pub async fn get_clip(state: State<'_, AppState>, id: i64) -> Result<Option<ClipItem>, String> {
    let storage = state.storage.clone();
    tauri::async_runtime::spawn_blocking(move || storage.get_by_id(id))
        .await
        .map_err(|e| format!("get_clip task join error: {e}"))?
}

#[tauri::command]
pub async fn paste_clip(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    plain_only: bool,
) -> Result<PasteResult, String> {
    let storage = state.storage.clone();
    let target_hwnd = *state.last_foreground_hwnd.lock();
    let was_active = win32_overlay::is_active_mode();
    win32_hotkey::trace_log(format!(
        "PASTE_CMD_ENTER id={id} was_active={was_active} {}",
        win32_overlay::focus_state_diag()
    ));

    // Hide overlay immediately (<1ms UI dismiss) before clipboard write / PNG->BMP decode
    if let Some(win) = app.get_webview_window("main") {
        if let Ok(raw_hwnd) = win.hwnd() {
            win32_overlay::hide_overlay(HWND(raw_hwnd.0));
        } else {
            let _ = win.hide();
        }
        crate::set_webview_idle_state(&win, true);
    }

    tauri::async_runtime::spawn_blocking(move || {
        let item = storage
            .get_by_id(id)?
            .ok_or_else(|| "Clip not found".to_string())?;
        win32_clipboard::write_clip_to_clipboard(&item, plain_only, None)?;
        let _ = storage.touch_used(id);
        Ok(win32_clipboard::focus_and_send_paste(target_hwnd, was_active))
    })
    .await
    .map_err(|e| format!("paste_clip task join error: {e}"))?
}

#[tauri::command]
pub async fn transform_and_paste(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    transform: String,
) -> Result<PasteResult, String> {
    let storage = state.storage.clone();
    let target_hwnd = *state.last_foreground_hwnd.lock();
    let was_active = win32_overlay::is_active_mode();

    if let Some(win) = app.get_webview_window("main") {
        if let Ok(raw_hwnd) = win.hwnd() {
            win32_overlay::hide_overlay(HWND(raw_hwnd.0));
        } else {
            let _ = win.hide();
        }
        crate::set_webview_idle_state(&win, true);
    }

    tauri::async_runtime::spawn_blocking(move || {
        let item = storage
            .get_by_id(id)?
            .ok_or_else(|| "Clip not found".to_string())?;
        let text = item
            .text_content
            .as_deref()
            .ok_or_else(|| "Selected item has no text content".to_string())?;
        let transformed = apply_transform(text, &transform)?;
        win32_clipboard::write_clip_to_clipboard(&item, true, Some(&transformed))?;
        let _ = storage.touch_used(id);
        Ok(win32_clipboard::focus_and_send_paste(target_hwnd, was_active))
    })
    .await
    .map_err(|e| format!("transform_and_paste task join error: {e}"))?
}

#[tauri::command]
pub fn copy_clip_only(
    state: State<'_, AppState>,
    id: i64,
    plain_only: bool,
) -> Result<(), String> {
    let item = state
        .storage
        .get_by_id(id)?
        .ok_or_else(|| "Clip not found".to_string())?;
    win32_clipboard::write_clip_to_clipboard(&item, plain_only, None)?;
    let _ = state.storage.touch_used(id);
    Ok(())
}

#[tauri::command]
pub fn toggle_pin(state: State<'_, AppState>, id: i64) -> Result<ClipItem, String> {
    state.storage.toggle_pin(id)
}

#[tauri::command]
pub fn update_collection(
    state: State<'_, AppState>,
    id: i64,
    collection: Option<String>,
) -> Result<ClipItem, String> {
    state.storage.update_collection(id, collection)
}

#[tauri::command]
pub fn delete_clip(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    state.storage.delete_clip(id)
}

#[tauri::command]
pub fn clear_unpinned(state: State<'_, AppState>) -> Result<usize, String> {
    state.storage.clear_unpinned()
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> AppSettings {
    state.settings.read().clone()
}

#[tauri::command]
pub fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    win32_hotkey::set_intercept_win_v(settings.intercept_win_v);
    win32_telemetry::set_taskbar_anchor_visible(settings.show_in_taskbar);
    let _ = win32_telemetry::set_autostart_enabled(settings.launch_at_startup);
    state.storage.set_retention_hours(settings.retention_hours);
    let serialized = serde_json::to_string_pretty(&settings)
        .map_err(|e| format!("Failed to serialize settings: {e}"))?;
    fs::write(&state.settings_path, serialized)
        .map_err(|e| format!("Failed to save settings: {e}"))?;
    *state.settings.write() = settings.clone();
    if let Some(ref pause_item) = *state.pause_menu_item.lock() {
        crate::sync_pause_menu_label(pause_item, settings.paused);
    }
    if let Some(win) = app.get_webview_window("main") {
        crate::apply_apple_window_effects(&win, &settings.theme);
        if win32_overlay::is_visible() {
            crate::position_window_for_settings(&win, &settings);
        }
    }
    Ok(settings)
}

#[tauri::command]
pub fn reset_window_position(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AppSettings, String> {
    let updated = {
        let mut s = state.settings.write();
        s.saved_window_pos = None;
        s.clone()
    };
    let serialized = serde_json::to_string_pretty(&updated)
        .map_err(|e| format!("Failed to serialize settings: {e}"))?;
    fs::write(&state.settings_path, serialized)
        .map_err(|e| format!("Failed to save settings: {e}"))?;
    if let Some(win) = app.get_webview_window("main") {
        crate::position_window_for_settings(&win, &updated);
    }
    Ok(updated)
}

#[tauri::command]
pub async fn get_metrics(state: State<'_, AppState>) -> Result<PerfMetrics, String> {
    let storage = state.storage.clone();
    let settings = state.settings.clone();
    let last_hotkey_ms = state.last_hotkey_ms.clone();
    let last_search_ms = state.last_search_ms.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (total_items, pinned_items, blob_bytes) = storage.counts_and_blob_bytes()?;
        let (win_v_hook_active, fallback_hotkey_active) = win32_hotkey::status();
        let capture_paused = settings.read().paused;
        Ok(PerfMetrics {
            last_hotkey_to_visible_ms: *last_hotkey_ms.lock(),
            last_search_ms: *last_search_ms.lock(),
            total_items,
            pinned_items,
            blob_bytes,
            win_v_hook_active,
            fallback_hotkey_active,
            capture_paused,
        })
    })
    .await
    .map_err(|e| format!("get_metrics task join error: {e}"))?
}

#[tauri::command]
pub async fn get_process_memory(app: AppHandle) -> Result<ProcessTreeMemory, String> {
    let mem = tauri::async_runtime::spawn_blocking(win32_telemetry::collect_process_tree_memory)
        .await
        .map_err(|e| format!("get_process_memory task join error: {e}"))?;
    let tip = win32_telemetry::format_tray_tooltip(&mem);
    let h = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(tray) = h.tray_by_id("klip-tray") {
            let _ = tray.set_tooltip(Some(tip));
        }
    });
    Ok(mem)
}

#[tauri::command]
pub fn hide_window(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        if let Ok(raw_hwnd) = win.hwnd() {
            win32_overlay::hide_overlay(HWND(raw_hwnd.0));
        } else {
            let _ = win.hide();
        }
        crate::set_webview_idle_state(&win, true);
    }
}

#[tauri::command]
pub fn activate_window(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        if let Ok(raw_hwnd) = win.hwnd() {
            win32_overlay::promote_to_active(HWND(raw_hwnd.0));
        }
    }
}

#[tauri::command]
pub async fn get_blob_data_url(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = Path::new(&path);
        if !p.exists() {
            return Err("Image file no longer exists".to_string());
        }
        let bytes = fs::read(p).map_err(|e| format!("Failed to read image: {e}"))?;
        let mime = match p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref()
        {
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("webp") => "image/webp",
            Some("gif") => "image/gif",
            Some("bmp") => "image/bmp",
            _ => "image/png",
        };
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        Ok(format!("data:{mime};base64,{encoded}"))
    })
    .await
    .map_err(|e| format!("get_blob_data_url task join error: {e}"))?
}
