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
                while GetMessageW(&mut msg, None, 0, 0).into() {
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
const RUN_VALUE_NAME: PCWSTR = w!("Klip");

/// Returns `true` if Klip is currently registered to launch at Windows sign-in.
pub fn is_autostart_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_QUERY_VALUE, &mut hkey).is_err() {
            return false;
        }
        let mut size = 0u32;
        let exists = RegQueryValueExW(hkey, RUN_VALUE_NAME, None, None, None, Some(&mut size)).is_ok()
            && size > 0;
        let _ = RegCloseKey(hkey);
        exists
    }
}

/// Registers or removes Klip from per-user Windows Startup (`HKCU\...\Run`).
/// Uses `--autostart` so Windows sign-in launches silently into the System Tray.
pub fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
    unsafe {
        let mut hkey = HKEY::default();
        RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_SET_VALUE, &mut hkey)
            .ok()
            .map_err(|e| format!("Failed to open Startup registry key: {e}"))?;

        let result = if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Failed to resolve klip.exe path: {e}"))?;
            let cmd = format!("\"{}\" --autostart", exe.to_string_lossy());
            let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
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
        result
    }
}
