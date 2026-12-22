use std::fs::OpenOptions;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThreadId, OpenProcess, OpenProcessToken,
    QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, SendInput, UnregisterHotKey, HOT_KEY_MODIFIERS, INPUT,
    INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MOD_ALT, MOD_NOREPEAT, MOD_WIN,
    VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId,
    PeekMessageW, PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
    HHOOK, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, WH_KEYBOARD_LL, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WM_USER,
};

const WM_KLIP_TOGGLE: u32 = WM_USER + 101;
const WM_KLIP_ESCAPE: u32 = WM_USER + 102;
const WM_SET_WIN_V_INTERCEPT: u32 = WM_USER + 103;
const FALLBACK_HOTKEY_ID: i32 = 0x4B4C;
const WIN_V_HOTKEY_ID: i32 = 0x4B4D;

static INTERCEPT_WIN_V: AtomicBool = AtomicBool::new(true);
static WIN_V_HOOK_ACTIVE: AtomicBool = AtomicBool::new(false);
static FALLBACK_HOTKEY_ACTIVE: AtomicBool = AtomicBool::new(false);
static HOOK_THREAD_ID: AtomicU32 = AtomicU32::new(0);
static LWIN_DOWN: AtomicBool = AtomicBool::new(false);
static RWIN_DOWN: AtomicBool = AtomicBool::new(false);
static LWIN_DOWN_AT_MS: AtomicU64 = AtomicU64::new(0);
static RWIN_DOWN_AT_MS: AtomicU64 = AtomicU64::new(0);
static WIN_V_HELD: AtomicBool = AtomicBool::new(false);
static SWALLOW_V_UP_UNTIL_MS: AtomicU64 = AtomicU64::new(0);
static HOOK_EVENT_COUNT: AtomicU64 = AtomicU64::new(0);
static HOTKEY_EVENT_COUNT: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

unsafe fn send_start_menu_mask_key() -> u32 {
    let mask = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0xFF),
                    wScan: 0,
                    dwFlags: Default::default(),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0xFF),
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
    ];
    SendInput(&mask, std::mem::size_of::<INPUT>() as i32)
}

static TRACE_TX: OnceLock<SyncSender<String>> = OnceLock::new();

fn trace_enabled() -> bool {
    cfg!(debug_assertions) || std::env::var_os("KLIP_TRACE").is_some()
}

fn init_trace_logger() {
    if !trace_enabled() {
        return;
    }
    TRACE_TX.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<String>(512);
        let _ = thread::Builder::new()
            .name("klip-hotkey-trace".to_string())
            .spawn(move || {
                let log_path = std::env::var_os("KLIP_DATA_DIR")
                    .filter(|v| !v.is_empty())
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| {
                        dirs::data_local_dir()
                            .unwrap_or_else(|| std::path::PathBuf::from("."))
                            .join("Klip")
                    })
                    .join("hotkey_trace.log");
                if let Some(parent) = log_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let mut file = OpenOptions::new()
                    .create(true)
                    .truncate(true)
                    .write(true)
                    .open(&log_path)
                    .ok();
                while let Ok(line) = rx.recv() {
                    if let Some(f) = file.as_mut() {
                        let _ = writeln!(f, "{line}");
                        let _ = f.flush();
                    }
                }
            });
        tx
    });
}

pub fn trace_log(msg: String) {
    if let Some(tx) = TRACE_TX.get() {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let _ = tx.try_send(format!("[{ts}] {msg}"));
    }
}

pub fn self_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elev = TOKEN_ELEVATION::default();
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elev as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elev.TokenIsElevated != 0
    }
}

pub fn foreground_diag() -> String {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return "fg=0x0".to_string();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut proc_name = String::from("?");
        let mut fg_elev = String::from("?");
        if let Ok(hproc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 260];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(
                hproc,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok()
            {
                let full = String::from_utf16_lossy(&buf[..len as usize]);
                proc_name = full.rsplit('\\').next().unwrap_or(&full).to_string();
            }
            let mut tok = HANDLE::default();
            if OpenProcessToken(hproc, TOKEN_QUERY, &mut tok).is_ok() {
                let mut elev = TOKEN_ELEVATION::default();
                let mut ret_len = 0u32;
                if GetTokenInformation(
                    tok,
                    TokenElevation,
                    Some(&mut elev as *mut _ as *mut _),
                    std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                    &mut ret_len,
                )
                .is_ok()
                {
                    fg_elev = if elev.TokenIsElevated != 0 {
                        "HIGH".to_string()
                    } else {
                        "MED".to_string()
                    };
                }
                let _ = CloseHandle(tok);
            } else {
                fg_elev = "DENIED(UIPI)".to_string();
            }
            let _ = CloseHandle(hproc);
        } else {
            fg_elev = "OPEN_DENIED(UIPI)".to_string();
        }
        format!("fg=0x{:X} pid={pid} proc={proc_name} elev={fg_elev}", hwnd.0 as usize)
    }
}

type ToggleCallback = Arc<dyn Fn(Instant) + Send + Sync>;
type EscapeCallback = Arc<dyn Fn() + Send + Sync>;
static TOGGLE_CB: parking_lot::Mutex<Option<ToggleCallback>> = parking_lot::Mutex::new(None);
static ESCAPE_CB: parking_lot::Mutex<Option<EscapeCallback>> = parking_lot::Mutex::new(None);

pub fn set_intercept_win_v(enabled: bool) {
    INTERCEPT_WIN_V.store(enabled, Ordering::SeqCst);
    let tid = HOOK_THREAD_ID.load(Ordering::SeqCst);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(
                tid,
                WM_SET_WIN_V_INTERCEPT,
                WPARAM(usize::from(enabled)),
                LPARAM(0),
            );
        }
    }
}

pub fn status() -> (bool, bool) {
    (
        WIN_V_HOOK_ACTIVE.load(Ordering::SeqCst),
        FALLBACK_HOTKEY_ACTIVE.load(Ordering::SeqCst),
    )
}

pub fn start_hotkey_listener(
    intercept_win_v: bool,
    on_toggle: ToggleCallback,
    on_escape: EscapeCallback,
) {
    init_trace_logger();
    INTERCEPT_WIN_V.store(intercept_win_v, Ordering::SeqCst);
    *TOGGLE_CB.lock() = Some(on_toggle);
    *ESCAPE_CB.lock() = Some(on_escape);

    thread::Builder::new()
        .name("klip-win32-hotkey".to_string())
        .spawn(|| unsafe {
            let tid = GetCurrentThreadId();
            let mut init_msg = MSG::default();
            let _ = PeekMessageW(&mut init_msg, None, 0, 0, PM_NOREMOVE);
            HOOK_THREAD_ID.store(tid, Ordering::SeqCst);

            // 1. Register fallback hotkey Alt+V via RegisterHotKey
            let reg_res = RegisterHotKey(
                HWND(std::ptr::null_mut()),
                FALLBACK_HOTKEY_ID,
                HOT_KEY_MODIFIERS(MOD_ALT.0 | MOD_NOREPEAT.0),
                VK_V.0 as u32,
            );
            let reg_ok = reg_res.is_ok();
            FALLBACK_HOTKEY_ACTIVE.store(reg_ok, Ordering::SeqCst);

            // 2. Try direct RegisterHotKey(Win+V) first when Win+V interception is enabled
            let (mut reg_win_v_ok, mut reg_win_v_err) = if INTERCEPT_WIN_V.load(Ordering::SeqCst) {
                let res = RegisterHotKey(
                    HWND(std::ptr::null_mut()),
                    WIN_V_HOTKEY_ID,
                    HOT_KEY_MODIFIERS(MOD_WIN.0 | MOD_NOREPEAT.0),
                    VK_V.0 as u32,
                );
                (res.is_ok(), res.err())
            } else {
                (false, None)
            };

            // 3. Fall back to WH_KEYBOARD_LL only if Win+V interception is enabled and Explorer holds Win+V
            let (mut hook, hook_err) = if !INTERCEPT_WIN_V.load(Ordering::SeqCst) || reg_win_v_ok {
                (None, None)
            } else {
                let hmod = GetModuleHandleW(None).unwrap_or_default();
                let hook_res =
                    SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_keyboard_proc), hmod, 0);
                let h: Option<HHOOK> = hook_res.as_ref().ok().copied();
                (h, hook_res.err())
            };
            WIN_V_HOOK_ACTIVE.store(reg_win_v_ok || hook.is_some(), Ordering::SeqCst);

            trace_log(format!(
                "STARTUP tid={tid} self_elevated={} reg_alt_v={reg_ok} reg_win_v={reg_win_v_ok} reg_win_v_err={:?} hook_ok={} hook_err={:?} intercept_win_v={}",
                self_elevated(),
                reg_win_v_err.take(),
                hook.is_some(),
                hook_err,
                INTERCEPT_WIN_V.load(Ordering::SeqCst)
            ));

            if trace_enabled() {
                if let Some(dir) = dirs::data_local_dir() {
                    let log_path = dir.join("Klip").join("hotkey.log");
                    let _ = std::fs::write(
                        log_path,
                        format!(
                            "reg_alt_v={reg_ok}\nreg_win_v={reg_win_v_ok}\nwin_v_hook={hook_err:?}\nintercept_win_v={}\n",
                            INTERCEPT_WIN_V.load(Ordering::SeqCst)
                        ),
                    );
                }
            }

            let mut msg = MSG::default();
            loop {
                let ret = GetMessageW(&mut msg, None, 0, 0).0;
                if ret <= 0 {
                    let err = GetLastError();
                    trace_log(format!("PUMP_EXIT ret={ret} last_err={err:?}"));
                    break;
                }
                if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == FALLBACK_HOTKEY_ID {
                    let c = HOTKEY_EVENT_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
                    trace_log(format!("PUMP WM_HOTKEY(Alt+V) count={c}"));
                    trigger_toggle();
                } else if msg.message == WM_HOTKEY
                    && msg.wParam.0 as i32 == WIN_V_HOTKEY_ID
                    && INTERCEPT_WIN_V.load(Ordering::Relaxed)
                {
                    let c = HOTKEY_EVENT_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
                    trace_log(format!("PUMP WM_HOTKEY(Win+V-Direct) count={c}"));
                    trigger_toggle();
                } else if msg.message == WM_KLIP_TOGGLE {
                    let c = HOTKEY_EVENT_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
                    let sent = send_start_menu_mask_key();
                    trace_log(format!("PUMP WM_KLIP_TOGGLE(Win+V-Hook) count={c} mask_sent={sent}"));
                    trigger_toggle();
                } else if msg.message == WM_KLIP_ESCAPE {
                    trace_log("PUMP WM_KLIP_ESCAPE(NoActivate)".to_string());
                    if let Some(cb) = ESCAPE_CB.lock().clone() {
                        cb();
                    }
                } else if msg.message == WM_SET_WIN_V_INTERCEPT {
                    let want = msg.wParam.0 != 0;
                    if want {
                        if !reg_win_v_ok && hook.is_none() {
                            reg_win_v_ok = RegisterHotKey(
                                HWND(std::ptr::null_mut()),
                                WIN_V_HOTKEY_ID,
                                HOT_KEY_MODIFIERS(MOD_WIN.0 | MOD_NOREPEAT.0),
                                VK_V.0 as u32,
                            )
                            .is_ok();
                            if !reg_win_v_ok {
                                let hmod = GetModuleHandleW(None).unwrap_or_default();
                                hook = SetWindowsHookExW(
                                    WH_KEYBOARD_LL,
                                    Some(low_level_keyboard_proc),
                                    hmod,
                                    0,
                                )
                                .ok();
                            }
                        }
                        WIN_V_HOOK_ACTIVE.store(reg_win_v_ok || hook.is_some(), Ordering::SeqCst);
                    } else {
                        if reg_win_v_ok {
                            let _ = UnregisterHotKey(HWND(std::ptr::null_mut()), WIN_V_HOTKEY_ID);
                            reg_win_v_ok = false;
                        }
                        if let Some(h) = hook.take() {
                            let _ = UnhookWindowsHookEx(h);
                        }
                        WIN_V_HELD.store(false, Ordering::Relaxed);
                        WIN_V_HOOK_ACTIVE.store(false, Ordering::SeqCst);
                    }
                } else {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            if let Some(h) = hook {
                let _ = UnhookWindowsHookEx(h);
            }
            if reg_win_v_ok {
                let _ = UnregisterHotKey(HWND(std::ptr::null_mut()), WIN_V_HOTKEY_ID);
            }
            if reg_ok {
                let _ = UnregisterHotKey(HWND(std::ptr::null_mut()), FALLBACK_HOTKEY_ID);
            }
        })
        .expect("Failed to spawn hotkey listener thread");
}

fn trigger_toggle() {
    let triggered_at = Instant::now();
    if let Some(cb) = TOGGLE_CB.lock().clone() {
        cb(triggered_at);
    }
}

/// Ultra-fast, zero-allocation low-level keyboard hook.
/// Tracks LWIN/RWIN state directly in the hook (since GetAsyncKeyState lags behind WH_KEYBOARD_LL)
/// and intercepts Win+V cleanly without triggering Windows Clipboard History or the Start Menu.
unsafe extern "system" fn low_level_keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let t0 = Instant::now();
    if code >= 0 {
        let msg = wparam.0 as u32;
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let injected = (kb.flags.0 & 0x10) != 0;
        if injected {
            return CallNextHookEx(None, code, wparam, lparam);
        }

        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        let ts = now_ms();

        if kb.vkCode == VK_LWIN.0 as u32 {
            LWIN_DOWN.store(is_down, Ordering::Relaxed);
            if is_down {
                LWIN_DOWN_AT_MS.store(ts, Ordering::Relaxed);
            } else {
                WIN_V_HELD.store(false, Ordering::Relaxed);
            }
        } else if kb.vkCode == VK_RWIN.0 as u32 {
            RWIN_DOWN.store(is_down, Ordering::Relaxed);
            if is_down {
                RWIN_DOWN_AT_MS.store(ts, Ordering::Relaxed);
            } else {
                WIN_V_HELD.store(false, Ordering::Relaxed);
            }
        } else if kb.vkCode == VK_V.0 as u32 && INTERCEPT_WIN_V.load(Ordering::Relaxed) {
            if is_down {
                let async_lwin = (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0;
                let async_rwin = (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0;
                let async_ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                let async_alt = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;

                // Self-heal stuck LWIN/RWIN state if key-up was missed (e.g., focus switch / UIPI)
                let lwin_age = ts.saturating_sub(LWIN_DOWN_AT_MS.load(Ordering::Relaxed));
                let rwin_age = ts.saturating_sub(RWIN_DOWN_AT_MS.load(Ordering::Relaxed));
                if !async_lwin && LWIN_DOWN.load(Ordering::Relaxed) && lwin_age > 60 {
                    LWIN_DOWN.store(false, Ordering::Relaxed);
                }
                if !async_rwin && RWIN_DOWN.load(Ordering::Relaxed) && rwin_age > 60 {
                    RWIN_DOWN.store(false, Ordering::Relaxed);
                }

                let win_down = async_lwin
                    || async_rwin
                    || (LWIN_DOWN.load(Ordering::Relaxed) && lwin_age <= 60)
                    || (RWIN_DOWN.load(Ordering::Relaxed) && rwin_age <= 60);

                if win_down && !async_ctrl && !async_alt {
                    SWALLOW_V_UP_UNTIL_MS.store(ts.saturating_add(500), Ordering::Relaxed);
                    // Suppress OS key auto-repeat while Win+V is held down (matches MOD_NOREPEAT)
                    if WIN_V_HELD.swap(true, Ordering::Relaxed) {
                        return LRESULT(1);
                    }
                    let tid = HOOK_THREAD_ID.load(Ordering::Relaxed);
                    let post_ok = if tid != 0 {
                        PostThreadMessageW(tid, WM_KLIP_TOGGLE, WPARAM(0), LPARAM(0)).is_ok()
                    } else {
                        false
                    };
                    let n = HOOK_EVENT_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
                    let us = t0.elapsed().as_micros();
                    trace_log(format!(
                        "HOOK_INTERCEPT #{n} Win+V async_win=({async_lwin},{async_rwin}) post_ok={post_ok} lat_us={us}"
                    ));
                    return LRESULT(1);
                }
            } else if is_up {
                WIN_V_HELD.store(false, Ordering::Relaxed);
                let until = SWALLOW_V_UP_UNTIL_MS.swap(0, Ordering::Relaxed);
                if until > ts {
                    trace_log(format!(
                        "HOOK_SWALLOW_UP Win+V lat_us={}",
                        t0.elapsed().as_micros()
                    ));
                    return LRESULT(1);
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}
