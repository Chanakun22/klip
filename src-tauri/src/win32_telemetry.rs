use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;

use parking_lot::Mutex;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetMessageW, LoadIconW,
    LoadImageW, PostMessageW, RegisterClassExW, ShowWindow, TranslateMessage, CW_USEDEFAULT, HICON,
    IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTSIZE, MSG, SC_RESTORE, SW_HIDE, SW_SHOWMINNOACTIVE,
    WM_CLOSE, WM_SYSCOMMAND, WM_USER, WNDCLASSEXW, WS_EX_APPWINDOW, WS_MINIMIZE,
    WS_OVERLAPPEDWINDOW,
};

use crate::model::{ProcessMemoryEntry, ProcessTreeMemory};
use crate::win32_hotkey;

/// Windows 10/11 SDK `PROCESS_MEMORY_COUNTERS_EX2` layout, exposing exact Task Manager
/// `PrivateWorkingSetSize` and `PrivateUsage` (Commit Size).
#[repr(C)]
#[derive(Default)]
struct ProcessMemoryCountersEx2 {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_usage: usize,
    private_working_set_size: usize,
    shared_commit_usage: u64,
}

fn query_pid_memory(pid: u32) -> Option<(u64, u64, u64)> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut ex2 = ProcessMemoryCountersEx2 {
            cb: size_of::<ProcessMemoryCountersEx2>() as u32,
            ..Default::default()
        };
        let ok_ex2 = GetProcessMemoryInfo(
            handle,
            (&mut ex2 as *mut ProcessMemoryCountersEx2).cast::<PROCESS_MEMORY_COUNTERS>(),
            ex2.cb,
        )
        .is_ok();
        if ok_ex2 {
            let _ = CloseHandle(handle);
            return Some((
                ex2.private_working_set_size as u64,
                ex2.private_usage as u64,
                ex2.working_set_size as u64,
            ));
        }

        let mut ex = PROCESS_MEMORY_COUNTERS_EX {
            cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        let ok_ex = GetProcessMemoryInfo(
            handle,
            (&mut ex as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(),
            ex.cb,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok_ex {
            Some((
                ex.WorkingSetSize as u64,
                ex.PrivateUsage as u64,
                ex.WorkingSetSize as u64,
            ))
        } else {
            None
        }
    }
}

/// Collects live Task Manager `PrivateWorkingSetSize`, `Commit Size` (`PrivateUsage`), and
/// `WorkingSet` across `klip.exe` and all descendant processes (e.g. `msedgewebview2.exe`).
pub fn collect_process_tree_memory() -> ProcessTreeMemory {
    let self_pid = std::process::id();
    let mut all_procs: HashMap<u32, (u32, String)> = HashMap::new();

    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    let end = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                    all_procs.insert(entry.th32ProcessID, (entry.th32ParentProcessID, name));
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }

    let mut tree_pids: HashSet<u32> = HashSet::new();
    tree_pids.insert(self_pid);
    loop {
        let mut added = false;
        for (&pid, &(ppid, _)) in &all_procs {
            if tree_pids.contains(&ppid) && tree_pids.insert(pid) {
                added = true;
            }
        }
        if !added {
            break;
        }
    }

    let mut processes = Vec::with_capacity(tree_pids.len());
    let mut total_private_ws_bytes = 0u64;
    let mut total_commit_bytes = 0u64;
    let mut total_working_set_bytes = 0u64;

    for pid in tree_pids {
        let (ppid, name) = all_procs
            .get(&pid)
            .cloned()
            .unwrap_or_else(|| (0, "klip.exe".to_string()));
        let Some((private_ws_bytes, commit_bytes, working_set_bytes)) = query_pid_memory(pid)
        else {
            continue;
        };
        let role = if pid == self_pid {
            "host".to_string()
        } else if ppid == self_pid && name.eq_ignore_ascii_case("msedgewebview2.exe") {
            "browser".to_string()
        } else if name.eq_ignore_ascii_case("msedgewebview2.exe") {
            "webview2".to_string()
        } else {
            "child".to_string()
        };

        total_private_ws_bytes += private_ws_bytes;
        total_commit_bytes += commit_bytes;
        total_working_set_bytes += working_set_bytes;

        processes.push(ProcessMemoryEntry {
            pid,
            name,
            role,
            private_ws_bytes,
            commit_bytes,
            working_set_bytes,
        });
    }

    processes.sort_by(|a, b| {
        let a_host = a.pid == self_pid;
        let b_host = b.pid == self_pid;
        b_host
            .cmp(&a_host)
            .then_with(|| b.private_ws_bytes.cmp(&a.private_ws_bytes))
            .then_with(|| a.pid.cmp(&b.pid))
    });

    ProcessTreeMemory {
        total_private_ws_bytes,
        total_commit_bytes,
        total_working_set_bytes,
        process_count: processes.len(),
        processes,
    }
}

/// Formats a compact tooltip string for the System Tray icon.
pub fn format_tray_tooltip(mem: &ProcessTreeMemory) -> String {
    let ram_mb = mem.total_private_ws_bytes as f64 / (1024.0 * 1024.0);
    let commit_mb = mem.total_commit_bytes as f64 / (1024.0 * 1024.0);
    format!(
        "Klip (Win+V)\nRAM: {ram_mb:.1} MB · Commit: {commit_mb:.1} MB ({} procs)",
        mem.process_count
    )
}

// ============================================================================
// Zero-RAM Win32 Taskbar / Task Manager "Apps" Anchor Window
// ============================================================================

const WM_SET_ANCHOR_VISIBLE: u32 = WM_USER + 211;
const WM_WAKE_EXISTING_INSTANCE: u32 = WM_USER + 212;

/// Signals an already-running Klip instance (via its Win32 anchor window) to show/toggle its UI.
/// Returns `true` if the existing instance window was found and notified.
pub fn notify_existing_instance() -> bool {
    unsafe {
        if let Ok(hwnd) = FindWindowW(w!("KlipTaskbarAnchorClass"), None) {
            if !hwnd.0.is_null() {
                let _ = PostMessageW(hwnd, WM_WAKE_EXISTING_INSTANCE, WPARAM(0), LPARAM(0));
                return true;
            }
        }
    }
    false
}

static ANCHOR_HWND: AtomicIsize = AtomicIsize::new(0);
static ANCHOR_DESIRED_VISIBLE: AtomicBool = AtomicBool::new(false);
static ANCHOR_STARTED: OnceLock<()> = OnceLock::new();

type AnchorCallback = Arc<dyn Fn() + Send + Sync>;
static ON_ACTIVATE_CB: Mutex<Option<AnchorCallback>> = Mutex::new(None);
static ON_CLOSE_CB: Mutex<Option<AnchorCallback>> = Mutex::new(None);

unsafe extern "system" fn anchor_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_SET_ANCHOR_VISIBLE => {
            let show = wparam.0 != 0;
            let _ = ShowWindow(hwnd, if show { SW_SHOWMINNOACTIVE } else { SW_HIDE });
            win32_hotkey::trace_log(format!("TASKBAR_ANCHOR visible={show}"));
            return LRESULT(0);
        }
        WM_WAKE_EXISTING_INSTANCE => {
            win32_hotkey::trace_log("SINGLE_INSTANCE_WAKE received".to_string());
            if let Some(cb) = ON_ACTIVATE_CB.lock().clone() {
                cb();
            }
            return LRESULT(0);
        }
        WM_SYSCOMMAND => {
            if (wparam.0 & 0xFFF0) == SC_RESTORE as usize {
                // Keep the anchor window minimized and toggle the real Klip overlay instead.
                if let Some(cb) = ON_ACTIVATE_CB.lock().clone() {
                    cb();
                }
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            if let Some(cb) = ON_CLOSE_CB.lock().clone() {
                cb();
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Starts the dedicated lightweight Win32 thread that owns the minimized `"Klip"` anchor window.
/// When shown (`show_in_taskbar = true`), Windows 11 Task Manager promotes `Klip` into the top
/// `Apps` section (with full child process rollup) without altering the `Win+V` overlay HWND.
pub fn init_taskbar_anchor(
    initial_visible: bool,
    on_activate: AnchorCallback,
    on_close: AnchorCallback,
) {
    *ON_ACTIVATE_CB.lock() = Some(on_activate);
    *ON_CLOSE_CB.lock() = Some(on_close);
    ANCHOR_DESIRED_VISIBLE.store(initial_visible, Ordering::SeqCst);

    ANCHOR_STARTED.get_or_init(|| {
        thread::Builder::new()
            .name("klip-taskbar-anchor".into())
            .spawn(move || unsafe {
                let hinstance = GetModuleHandleW(None).unwrap_or_default();
                let class_name = w!("KlipTaskbarAnchorClass");

                // Try loading the embedded app icon (resource ID 1 from tauri-winres), fallback to default app icon.
                let icon = LoadImageW(
                    hinstance,
                    PCWSTR(1usize as *const u16),
                    IMAGE_ICON,
                    0,
                    0,
                    LR_DEFAULTSIZE,
                )
                .map(|h| HICON(h.0))
                .unwrap_or_else(|_| LoadIconW(None, IDI_APPLICATION).unwrap_or_default());

                let wc = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(anchor_wnd_proc),
                    hInstance: hinstance.into(),
                    hIcon: icon,
                    hIconSm: icon,
                    lpszClassName: class_name,
                    ..Default::default()
                };
                RegisterClassExW(&wc);

                let hwnd = match CreateWindowExW(
                    WS_EX_APPWINDOW,
                    class_name,
                    w!("Klip"),
                    WS_OVERLAPPEDWINDOW | WS_MINIMIZE,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    0,
                    0,
                    None,
                    None,
                    hinstance,
                    None,
                ) {
                    Ok(h) => h,
                    Err(e) => {
                        win32_hotkey::trace_log(format!("TASKBAR_ANCHOR create_err={e}"));
                        return;
                    }
                };

                ANCHOR_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
                if ANCHOR_DESIRED_VISIBLE.load(Ordering::SeqCst) {
                    let _ = ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
                    win32_hotkey::trace_log("TASKBAR_ANCHOR init visible=true".to_string());
                }

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
            .expect("Failed to spawn klip-taskbar-anchor thread");
    });
}

/// Toggles the minimized `"Klip"` Taskbar / Task Manager Apps anchor window on or off.
pub fn set_taskbar_anchor_visible(visible: bool) {
    ANCHOR_DESIRED_VISIBLE.store(visible, Ordering::SeqCst);
    let raw = ANCHOR_HWND.load(Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let _ = PostMessageW(
                HWND(raw as *mut _),
                WM_SET_ANCHOR_VISIBLE,
                WPARAM(usize::from(visible)),
                LPARAM(0),
            );
        }
    }
}

// ============================================================================
// Per-User Windows Startup (HKCU\Software\Microsoft\Windows\CurrentVersion\Run)
// ============================================================================

const RUN_SUBKEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const STARTUP_APPROVED_RUN_SUBKEY: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
const RUN_VALUE_NAME: PCWSTR = w!("Klip");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartReconcileAction {
    NoOp,
    Register,
    Unregister,
    SyncDisabledFromOs,
}

/// Formats the registry command line used to launch Klip silently at Windows sign-in.
pub fn format_autostart_command(exe_path: &std::path::Path) -> String {
    format!("\"{}\" --autostart", exe_path.to_string_lossy())
}

/// Windows Task Manager stores per-entry enable/disable state under `StartupApproved\Run`.
/// A non-empty binary payload whose first byte is odd (e.g. `0x03`) means disabled by Windows.
pub fn is_startup_approved_disabled(bytes: &[u8]) -> bool {
    bytes.first().map(|b| (b & 1) == 1).unwrap_or(false)
}

/// Pure reconciliation decision between desired app config (`settings.json`) and OS registry state.
pub fn decide_autostart_reconcile(
    desired_enabled: bool,
    registered_cmd: Option<&str>,
    expected_cmd: &str,
    disabled_by_os: bool,
    is_debug_build: bool,
) -> AutostartReconcileAction {
    if is_debug_build {
        return AutostartReconcileAction::NoOp;
    }
    if desired_enabled {
        if registered_cmd.is_some() && disabled_by_os {
            AutostartReconcileAction::SyncDisabledFromOs
        } else if registered_cmd != Some(expected_cmd) {
            AutostartReconcileAction::Register
        } else {
            AutostartReconcileAction::NoOp
        }
    } else if registered_cmd.is_some() {
        AutostartReconcileAction::Unregister
    } else {
        AutostartReconcileAction::NoOp
    }
}

fn read_run_command() -> Option<String> {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_QUERY_VALUE, &mut hkey).is_err() {
            return None;
        }
        let mut byte_len = 0u32;
        let query_len = RegQueryValueExW(
            hkey,
            RUN_VALUE_NAME,
            None,
            None,
            None,
            Some(&mut byte_len),
        );
        if query_len.is_err() || byte_len == 0 {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u8; byte_len as usize];
        let query_data = RegQueryValueExW(
            hkey,
            RUN_VALUE_NAME,
            None,
            None,
            Some(buf.as_mut_ptr()),
            Some(&mut byte_len),
        );
        let _ = RegCloseKey(hkey);
        if query_data.is_err() {
            return None;
        }
        let u16_len = (byte_len as usize) / 2;
        let wide: Vec<u16> = (0..u16_len)
            .map(|i| u16::from_le_bytes([buf[i * 2], buf[i * 2 + 1]]))
            .collect();
        let trimmed = wide
            .iter()
            .position(|&c| c == 0)
            .map(|end| &wide[..end])
            .unwrap_or(&wide);
        Some(String::from_utf16_lossy(trimmed))
    }
}

fn is_disabled_in_startup_approved() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            STARTUP_APPROVED_RUN_SUBKEY,
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut byte_len = 0u32;
        if RegQueryValueExW(
            hkey,
            RUN_VALUE_NAME,
            None,
            None,
            None,
            Some(&mut byte_len),
        )
        .is_err()
            || byte_len == 0
        {
            let _ = RegCloseKey(hkey);
            return false;
        }
        let mut buf = vec![0u8; byte_len as usize];
        let ok = RegQueryValueExW(
            hkey,
            RUN_VALUE_NAME,
            None,
            None,
            Some(buf.as_mut_ptr()),
            Some(&mut byte_len),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        ok && is_startup_approved_disabled(&buf[..byte_len as usize])
    }
}

fn clear_startup_approved_override() {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            STARTUP_APPROVED_RUN_SUBKEY,
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
        .is_ok()
        {
            let _ = RegDeleteValueW(hkey, RUN_VALUE_NAME);
            let _ = RegCloseKey(hkey);
        }
    }
}

/// Returns `true` if Klip is registered in `HKCU\...\Run` and not disabled in Task Manager.
pub fn is_autostart_enabled() -> bool {
    read_run_command().is_some() && !is_disabled_in_startup_approved()
}

/// Registers or removes Klip from per-user Windows Startup (`HKCU\...\Run`).
/// Uses `--autostart` so Windows sign-in launches silently into the System Tray.
pub fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
    let exe_cmd_bytes = if enabled {
        let exe = std::env::current_exe()
            .map_err(|e| format!("Failed to resolve klip.exe path: {e}"))?;
        let cmd = format_autostart_command(&exe);
        let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        Some(wide)
    } else {
        None
    };

    unsafe {
        let mut hkey = HKEY::default();
        RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_SET_VALUE, &mut hkey)
            .ok()
            .map_err(|e| format!("Failed to open Startup registry key: {e}"))?;

        let result = if let Some(ref wide) = exe_cmd_bytes {
            let bytes: &[u8] = std::slice::from_raw_parts(
                wide.as_ptr() as *const u8,
                wide.len() * std::mem::size_of::<u16>(),
            );
            RegSetValueExW(hkey, RUN_VALUE_NAME, 0, REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| format!("Failed to write Startup registry value: {e}"))
        } else {
            let _ = RegDeleteValueW(hkey, RUN_VALUE_NAME);
            Ok(())
        };

        let _ = RegCloseKey(hkey);
        if enabled && result.is_ok() && is_disabled_in_startup_approved() {
            clear_startup_approved_override();
        }
        result
    }
}

/// Reconciles `settings.json` desired autostart state with `HKCU\...\Run` and `StartupApproved\Run`.
/// Returns the effective `launch_at_startup` boolean after reconciliation.
pub fn reconcile_autostart(desired_enabled: bool) -> Result<bool, String> {
    let exe =
        std::env::current_exe().map_err(|e| format!("Failed to resolve klip.exe path: {e}"))?;
    let expected_cmd = format_autostart_command(&exe);
    let registered_cmd = read_run_command();
    let disabled_by_os = is_disabled_in_startup_approved();

    match decide_autostart_reconcile(
        desired_enabled,
        registered_cmd.as_deref(),
        &expected_cmd,
        disabled_by_os,
        cfg!(debug_assertions),
    ) {
        AutostartReconcileAction::Register => {
            set_autostart_enabled(true)?;
            Ok(true)
        }
        AutostartReconcileAction::Unregister => {
            set_autostart_enabled(false)?;
            Ok(false)
        }
        AutostartReconcileAction::SyncDisabledFromOs => Ok(false),
        AutostartReconcileAction::NoOp => {
            if cfg!(debug_assertions) {
                Ok(is_autostart_enabled())
            } else {
                Ok(desired_enabled)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn startup_approved_detects_disabled_vs_enabled() {
        assert!(is_startup_approved_disabled(&[0x03, 0x00, 0x00, 0x00]));
        assert!(is_startup_approved_disabled(&[0x01]));
        assert!(!is_startup_approved_disabled(&[0x02, 0x00, 0x00, 0x00]));
        assert!(!is_startup_approved_disabled(&[0x06, 0x00, 0x00, 0x00]));
        assert!(!is_startup_approved_disabled(&[]));
    }

    #[test]
    fn reconcile_self_heals_missing_or_stale_run_key() {
        let expected = format_autostart_command(Path::new(r"C:\Tools\Klip\klip.exe"));
        assert_eq!(
            decide_autostart_reconcile(true, None, &expected, false, false),
            AutostartReconcileAction::Register
        );
        assert_eq!(
            decide_autostart_reconcile(
                true,
                Some(r#""C:\Old\klip.exe" --autostart"#),
                &expected,
                false,
                false,
            ),
            AutostartReconcileAction::Register
        );
        assert_eq!(
            decide_autostart_reconcile(true, Some(&expected), &expected, false, false),
            AutostartReconcileAction::NoOp
        );
    }

    #[test]
    fn reconcile_respects_task_manager_disable_and_skips_debug_builds() {
        let expected = format_autostart_command(Path::new(r"C:\Tools\Klip\klip.exe"));
        assert_eq!(
            decide_autostart_reconcile(true, Some(&expected), &expected, true, false),
            AutostartReconcileAction::SyncDisabledFromOs
        );
        assert_eq!(
            decide_autostart_reconcile(false, Some(&expected), &expected, false, false),
            AutostartReconcileAction::Unregister
        );
        assert_eq!(
            decide_autostart_reconcile(true, None, &expected, false, true),
            AutostartReconcileAction::NoOp
        );
    }
}
