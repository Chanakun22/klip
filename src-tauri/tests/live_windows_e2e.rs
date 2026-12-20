#![cfg(target_os = "windows")]

use std::ffi::c_void;
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, GlobalFree, ERROR_ALREADY_EXISTS, HANDLE, HGLOBAL, HWND, LPARAM,
    LRESULT, RECT, WPARAM,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
    KEYEVENTF_KEYUP, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT, VIRTUAL_KEY,
    VK_CONTROL, VK_LWIN, VK_MENU, VK_SHIFT, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumWindows, GetGUIThreadInfo,
    GetForegroundWindow, GetMessageW, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId,
    IsWindowVisible, PostQuitMessage, PostThreadMessageW, RegisterClassW, SendMessageW,
    SetCursorPos, SetForegroundWindow, TranslateMessage, ES_AUTOHSCROLL, ES_AUTOVSCROLL,
    ES_MULTILINE, GUITHREADINFO, GWL_EXSTYLE, MSG, WINDOW_EX_STYLE, WINDOW_STYLE, WM_DESTROY,
    WM_GETTEXT, WM_GETTEXTLENGTH, WM_QUIT, WNDCLASSW, WS_CHILD, WS_EX_NOACTIVATE,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

struct CleanupGuard {
    child: Option<Child>,
    data_dir: PathBuf,
    target_tid: u32,
}

impl Drop for CleanupGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if self.target_tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(self.target_tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        let _ = fs::remove_dir_all(&self.data_dir);
    }
}

struct TargetWindows {
    a_top: isize,
    a_edit: isize,
    b_top: isize,
    b_edit: isize,
    tid: u32,
}

unsafe extern "system" fn target_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn spawn_target_windows() -> TargetWindows {
    let (tx, rx) = mpsc::channel::<TargetWindows>();
    thread::spawn(move || unsafe {
        let tid = GetCurrentThreadId();
        let hinst = GetModuleHandleW(None).expect("GetModuleHandleW failed");
        let class_name = w!("KlipLiveE2ETargetWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(target_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let a_top = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("Klip E2E Target A"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            40,
            40,
            420,
            220,
            None,
            None,
            hinst,
            None,
        )
        .expect("CreateWindowExW Target A failed");
        let a_edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            PCWSTR::null(),
            WS_CHILD
                | WS_VISIBLE
                | WINDOW_STYLE(ES_MULTILINE as u32 | ES_AUTOVSCROLL as u32 | ES_AUTOHSCROLL as u32),
            0,
            0,
            400,
            180,
            a_top,
            None,
            hinst,
            None,
        )
        .expect("CreateWindowExW Edit A failed");

        let b_top = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("Klip E2E Target B"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            480,
            40,
            420,
            220,
            None,
            None,
            hinst,
            None,
        )
        .expect("CreateWindowExW Target B failed");
        let b_edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            PCWSTR::null(),
            WS_CHILD
                | WS_VISIBLE
                | WINDOW_STYLE(ES_MULTILINE as u32 | ES_AUTOVSCROLL as u32 | ES_AUTOHSCROLL as u32),
            0,
            0,
            400,
            180,
            b_top,
            None,
            hinst,
            None,
        )
        .expect("CreateWindowExW Edit B failed");

        let _ = tx.send(TargetWindows {
            a_top: a_top.0 as isize,
            a_edit: a_edit.0 as isize,
            b_top: b_top.0 as isize,
            b_edit: b_edit.0 as isize,
            tid,
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });

    rx.recv_timeout(Duration::from_secs(5))
        .expect("timed out creating synthetic target windows")
}

fn ensure_no_running_klip_instance() {
    unsafe {
        let handle = CreateMutexW(None, false, w!("Local\\KlipClipboardSingleInstanceMutex"));
        let already = GetLastError() == ERROR_ALREADY_EXISTS;
        if let Ok(h) = handle {
            let _ = CloseHandle(HANDLE(h.0));
        }
        assert!(
            !already,
            "An existing klip.exe instance is already running (Local\\KlipClipboardSingleInstanceMutex exists). Stop it before running live_windows_e2e."
        );
    }
}

struct EnumCtx {
    target_pid: u32,
    found: isize,
}

unsafe extern "system" fn enum_find_noactivate(hwnd: HWND, lparam: LPARAM) -> windows::Win32::Foundation::BOOL {
    let ctx = &mut *(lparam.0 as *mut EnumCtx);
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == ctx.target_pid {
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_NOACTIVATE.0) != 0 {
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_ok()
                && (r.right - r.left) >= 200
                && (r.bottom - r.top) >= 200
            {
                ctx.found = hwnd.0 as isize;
                return windows::Win32::Foundation::FALSE;
            }
        }
    }
    windows::Win32::Foundation::TRUE
}

fn find_klip_overlay_hwnd(pid: u32, timeout: Duration) -> HWND {
    let start = Instant::now();
    while start.elapsed() < timeout {
        let mut ctx = EnumCtx {
            target_pid: pid,
            found: 0,
        };
        unsafe {
            let _ = EnumWindows(Some(enum_find_noactivate), LPARAM(&mut ctx as *mut _ as isize));
        }
        if ctx.found != 0 {
            return HWND(ctx.found as *mut c_void);
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("Timed out locating Klip WS_EX_NOACTIVATE overlay HWND for pid={pid}");
}

fn set_clipboard_text(text: &str) {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let byte_len = wide.len() * 2;
    let before_seq = unsafe { GetClipboardSequenceNumber() };

    unsafe {
        let mut opened = false;
        for attempt in 0..10 {
            if OpenClipboard(HWND(std::ptr::null_mut())).is_ok() {
                opened = true;
                break;
            }
            thread::sleep(Duration::from_millis(15 * (attempt + 1)));
        }
        assert!(opened, "Failed to open Windows clipboard to seed test clip");

        let _ = EmptyClipboard();
        let hglobal: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, byte_len).expect("GlobalAlloc failed");
        let ptr = GlobalLock(hglobal);
        assert!(!ptr.is_null(), "GlobalLock failed");
        std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr as *mut u8, byte_len);
        let _ = GlobalUnlock(hglobal);

        if SetClipboardData(CF_UNICODETEXT.0 as u32, HANDLE(hglobal.0)).is_err() {
            let _ = GlobalFree(hglobal);
            let _ = CloseClipboard();
            panic!("SetClipboardData(CF_UNICODETEXT) failed");
        }
        let _ = CloseClipboard();
    }

    let wait_start = Instant::now();
    while wait_start.elapsed() < Duration::from_millis(300) {
        if unsafe { GetClipboardSequenceNumber() } != before_seq {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn get_edit_text(edit_hwnd: HWND) -> String {
    unsafe {
        let len = SendMessageW(edit_hwnd, WM_GETTEXTLENGTH, WPARAM(0), LPARAM(0)).0 as usize;
        if len == 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len + 2];
        let copied = SendMessageW(
            edit_hwnd,
            WM_GETTEXT,
            WPARAM(buf.len()),
            LPARAM(buf.as_mut_ptr() as isize),
        )
        .0 as usize;
        String::from_utf16_lossy(&buf[..copied])
    }
}

fn wait_for_edit_text(edit_hwnd: HWND, expected: &str, timeout: Duration) -> Result<(), String> {
    let start = Instant::now();
    let mut last = String::new();
    while start.elapsed() < timeout {
        last = get_edit_text(edit_hwnd);
        if last == expected {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(25));
    }
    Err(format!("expected {expected:?}, got {last:?}"))
}

fn key_input(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if key_up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send_chord(mod_vk: VIRTUAL_KEY, key_vk: VIRTUAL_KEY) {
    let inputs = [
        key_input(mod_vk, false),
        key_input(key_vk, false),
        key_input(key_vk, true),
        key_input(mod_vk, true),
    ];
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    assert_eq!(sent as usize, inputs.len(), "SendInput chord failed");
}

fn left_click_screen(x: i32, y: i32) {
    unsafe {
        let _ = SetCursorPos(x, y);
        thread::sleep(Duration::from_millis(20));
        let inputs = [
            INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dwFlags: MOUSEEVENTF_LEFTDOWN,
                        ..Default::default()
                    },
                },
            },
            INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dwFlags: MOUSEEVENTF_LEFTUP,
                        ..Default::default()
                    },
                },
            },
        ];
        let sent = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        assert_eq!(sent as usize, inputs.len(), "SendInput mouse click failed");
    }
}

fn focus_target_edit(top_hwnd: HWND, edit_hwnd: HWND) {
    unsafe {
        let _ = SetForegroundWindow(top_hwnd);
        let mut rect = RECT::default();
        if GetWindowRect(edit_hwnd, &mut rect).is_ok() {
            left_click_screen((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2);
        }
    }
    thread::sleep(Duration::from_millis(80));
}

#[test]
#[ignore = "Live interactive Windows desktop E2E test; stop running klip.exe and avoid mouse/keyboard input during run"]
fn live_windows_e2e_stage1_pin_open_and_rapid_batch_paste() {
    ensure_no_running_klip_instance();

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let data_dir = std::env::temp_dir().join(format!("klip_live_e2e_{}_{}", std::process::id(), ts));
    fs::create_dir_all(&data_dir).expect("create temp KLIP_DATA_DIR failed");

    let targets = spawn_target_windows();
    let mut guard = CleanupGuard {
        child: None,
        data_dir: data_dir.clone(),
        target_tid: targets.tid,
    };

    let exe = env!("CARGO_BIN_EXE_klip");
    let child = Command::new(exe)
        .arg("--autostart")
        .env("KLIP_DATA_DIR", &data_dir)
        .env("KLIP_TRACE", "1")
        .spawn()
        .expect("failed to spawn klip.exe");
    let pid = child.id();
    guard.child = Some(child);

    let klip_hwnd = find_klip_overlay_hwnd(pid, Duration::from_secs(5));
    let target_a_top = HWND(targets.a_top as *mut c_void);
    let target_a_edit = HWND(targets.a_edit as *mut c_void);
    let target_b_top = HWND(targets.b_top as *mut c_void);
    let target_b_edit = HWND(targets.b_edit as *mut c_void);

    // Allow clipboard listener thread to initialize before seeding clips
    thread::sleep(Duration::from_millis(350));

    // Seed clips (newest-first order inside Klip: [0: KLIP_LIVE_BETA_, 1: KLIP_LIVE_ALPHA_])
    set_clipboard_text("KLIP_LIVE_ALPHA_");
    thread::sleep(Duration::from_millis(250));
    set_clipboard_text("KLIP_LIVE_BETA_");
    thread::sleep(Duration::from_millis(300));

    // Scenario 1: Stage-1 Non-Activating + Caret/Focus Invariance
    focus_target_edit(target_a_top, target_a_edit);
    let fg_before = unsafe { GetForegroundWindow().0 as isize };
    assert_eq!(fg_before, targets.a_top, "Target A must be foreground before opening Klip");

    send_chord(VK_MENU, VK_V);
    let vis_start = Instant::now();
    let mut became_visible = false;
    while vis_start.elapsed() < Duration::from_millis(2500) {
        if unsafe { IsWindowVisible(klip_hwnd).as_bool() } {
            became_visible = true;
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    assert!(became_visible, "Klip overlay did not become visible after Alt+V");
    thread::sleep(Duration::from_millis(120));

    let ex_style = unsafe { GetWindowLongPtrW(klip_hwnd, GWL_EXSTYLE) as u32 };
    assert_ne!(
        ex_style & WS_EX_NOACTIVATE.0,
        0,
        "Klip must keep WS_EX_NOACTIVATE in Stage-1"
    );
    let fg_after = unsafe { GetForegroundWindow().0 as isize };
    assert_eq!(fg_after, targets.a_top, "Stage-1 overlay stole foreground from Target A");

    let mut gti = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetGUIThreadInfo(targets.tid, &mut gti).expect("GetGUIThreadInfo failed");
    }
    assert_eq!(
        gti.hwndFocus.0 as isize, targets.a_edit,
        "Stage-1 overlay stole hwndFocus from Target A edit control"
    );

    // Scenario 2: Rapid Batch Paste A->B via real mouse clicks inside Stage-1 WS_EX_NOACTIVATE overlay
    // (15ms gap; SendInput keyboard chords set LLKHF_INJECTED which the Stage-1 hook intentionally ignores).
    let mut rect = RECT::default();
    unsafe {
        GetWindowRect(klip_hwnd, &mut rect).expect("GetWindowRect(klip_hwnd) failed");
    }
    let width = rect.right - rect.left;
    let scale = width as f64 / 384.0;
    let list_x = rect.left + width / 2;
    let row0_y = rect.top + (132.0 * scale).round() as i32;
    let row1_y = rect.top + (200.0 * scale).round() as i32;

    left_click_screen(list_x, row0_y);
    thread::sleep(Duration::from_millis(15));
    left_click_screen(list_x, row1_y);

    if let Err(e) = wait_for_edit_text(
        target_a_edit,
        "KLIP_LIVE_BETA_KLIP_LIVE_ALPHA_",
        Duration::from_millis(2500),
    ) {
        let trace_path = data_dir.join("hotkey_trace.log");
        if let Ok(trace) = fs::read_to_string(&trace_path) {
            eprintln!("--- hotkey_trace.log (on Scenario 2 failure) ---\n{trace}");
        }
        panic!("Rapid batch paste FIFO mismatch in Target A: {e}");
    }

    assert!(
        unsafe { IsWindowVisible(klip_hwnd).as_bool() },
        "Overlay should remain open after paste when keep_open_after_paste defaults to true"
    );
    for (name, vk) in [
        ("VK_CONTROL", VK_CONTROL),
        ("VK_SHIFT", VK_SHIFT),
        ("VK_MENU", VK_MENU),
        ("VK_LWIN", VK_LWIN),
    ] {
        let down = unsafe { (GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000) != 0 };
        assert!(!down, "Modifier key {name} remained stuck down after rapid paste");
    }

    // Scenario 3: Pin-Open + App Switch to Target B
    let pin_x = rect.right - (88.0 * scale).round() as i32;
    let pin_y = rect.top + (26.0 * scale).round() as i32;
    left_click_screen(pin_x, pin_y);
    thread::sleep(Duration::from_millis(150));

    focus_target_edit(target_b_top, target_b_edit);
    thread::sleep(Duration::from_millis(300));
    assert!(
        unsafe { IsWindowVisible(klip_hwnd).as_bool() },
        "Pinned-open overlay must NOT dismiss on foreground switch to Target B"
    );

    left_click_screen(list_x, row0_y);

    if let Err(e) = wait_for_edit_text(target_b_edit, "KLIP_LIVE_BETA_", Duration::from_millis(2500)) {
        let trace_path = data_dir.join("hotkey_trace.log");
        if let Ok(trace) = fs::read_to_string(&trace_path) {
            eprintln!("--- hotkey_trace.log (on Scenario 3 failure) ---\n{trace}");
        }
        panic!("Pin-open paste into Target B failed: {e}");
    }

    // Trace-Oracle Verification
    thread::sleep(Duration::from_millis(150));
    let trace_path = data_dir.join("hotkey_trace.log");
    let trace = fs::read_to_string(&trace_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", trace_path.display()));
    let mut paste_post_count = 0usize;
    let mut clip_offer_count = 0usize;
    let mut pump_exit_count = 0usize;
    for line in trace.lines() {
        if line.contains("PASTE_PRE_SEND")
            || line.contains("PASTE_POST_SEND")
            || line.contains("CLIP_OFFER")
        {
            println!("{line}");
        }
        if line.contains("PASTE_POST_SEND") && line.contains("sent=4/4") {
            paste_post_count += 1;
        }
        if line.contains("CLIP_OFFER") {
            clip_offer_count += 1;
        }
        if line.contains("PUMP_EXIT") {
            pump_exit_count += 1;
        }
    }
    assert!(
        paste_post_count >= 3,
        "Expected >= 3 PASTE_POST_SEND sent=4/4 lines in trace, got {paste_post_count}"
    );
    assert_eq!(
        clip_offer_count, 2,
        "Expected exactly 2 CLIP_OFFER lines (seeded clips only, 0 self-paste re-ingestions), got {clip_offer_count}"
    );
    assert_eq!(pump_exit_count, 0, "Unexpected PUMP_EXIT in hotkey_trace.log");
}
