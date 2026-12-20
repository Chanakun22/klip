use crate::classifier::{classify_text, make_preview};
use crate::model::{AppSettings, ClipItem, ClipKind, NewClip, PasteResult};
use crate::storage::Storage;
use parking_lot::RwLock;
use std::ffi::OsString;
use std::io::Cursor;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use windows::core::w;
use windows::Win32::Foundation::{
    GetLastError, GlobalFree, BOOL, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, EnumClipboardFormats,
    GetClipboardData, GetClipboardFormatNameW, GetClipboardOwner, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
    RemoveClipboardFormatListener, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
    QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_CONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_V,
};
use windows::Win32::UI::Shell::{DragQueryFileW, DROPFILES, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetForegroundWindow, GetMessageW,
    GetWindowTextW, GetWindowThreadProcessId, RegisterClassW, SetForegroundWindow,
    TranslateMessage, HWND_MESSAGE, MSG, WM_CLIPBOARDUPDATE, WM_DESTROY, WNDCLASSW,
};

static SELF_PASTE_SEQ: AtomicU32 = AtomicU32::new(0);
static SELF_PASTE_IN_PROGRESS: AtomicBool = AtomicBool::new(false);
static LISTENER_STARTED: AtomicBool = AtomicBool::new(false);

pub struct ClipboardContext {
    pub storage: Arc<Storage>,
    pub settings: Arc<RwLock<AppSettings>>,
    pub on_new_clip: Arc<dyn Fn(&ClipItem) + Send + Sync>,
}

static GLOBAL_CTX: parking_lot::Mutex<Option<Arc<ClipboardContext>>> = parking_lot::Mutex::new(None);

pub fn start_clipboard_listener(ctx: Arc<ClipboardContext>) {
    if LISTENER_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    *GLOBAL_CTX.lock() = Some(ctx);

    thread::Builder::new()
        .name("klip-win32-clipboard".to_string())
        .spawn(|| unsafe {
            let instance = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("KlipClipboardMessageWindow");

            let wc = WNDCLASSW {
                lpfnWndProc: Some(clipboard_wnd_proc),
                hInstance: instance.into(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let hwnd = match CreateWindowExW(
                Default::default(),
                class_name,
                w!("KlipClipboardListener"),
                Default::default(),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                instance,
                None,
            ) {
                Ok(h) => h,
                Err(_) => return,
            };

            let _ = AddClipboardFormatListener(hwnd);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            let _ = RemoveClipboardFormatListener(hwnd);
        })
        .expect("Failed to spawn clipboard listener thread");
}

unsafe extern "system" fn clipboard_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CLIPBOARDUPDATE {
        handle_clipboard_update();
        return LRESULT(0);
    }
    if msg == WM_DESTROY {
        let _ = RemoveClipboardFormatListener(hwnd);
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn handle_clipboard_update() {
    if SELF_PASTE_IN_PROGRESS.load(Ordering::SeqCst) {
        return;
    }
    let seq = GetClipboardSequenceNumber();
    let ignored_seq = SELF_PASTE_SEQ.load(Ordering::SeqCst);
    if ignored_seq != 0 && seq == ignored_seq {
        return;
    }

    let ctx = match GLOBAL_CTX.lock().clone() {
        Some(c) => c,
        None => return,
    };

    let settings = ctx.settings.read().clone();
    if settings.paused {
        return;
    }

    // Source app attribution before opening clipboard
    let (source_app, source_title) = get_source_app_info();
    if let Some(ref app) = source_app {
        if settings
            .excluded_apps
            .iter()
            .any(|ex| ex.eq_ignore_ascii_case(app))
        {
            return;
        }
    }

    // Bounded retry for clipboard lock contention (e.g. Excel / Chrome)
    let mut opened = false;
    for attempt in 0..6 {
        if OpenClipboard(HWND(std::ptr::null_mut())).is_ok() {
            opened = true;
            break;
        }
        thread::sleep(Duration::from_millis(12 * (attempt + 1)));
    }
    if !opened {
        return;
    }

    // Re-check self-paste guard and sequence number after acquiring OpenClipboard to close TOCTOU window
    if SELF_PASTE_IN_PROGRESS.load(Ordering::SeqCst) {
        let _ = CloseClipboard();
        return;
    }
    let seq_after_open = GetClipboardSequenceNumber();
    let ignored_after_open = SELF_PASTE_SEQ.load(Ordering::SeqCst);
    if ignored_after_open != 0 && seq_after_open == ignored_after_open {
        let _ = CloseClipboard();
        return;
    }

    let raw_capture = capture_raw_while_open(source_app.clone(), source_title.clone());
    let _ = CloseClipboard();

    // Perform heavy PNG/DIB decoding, thumbnail resizing, hashing, and disk I/O
    // AFTER CloseClipboard() so we never hold the system-wide clipboard lock for 40ms+.
    let captured = raw_capture.and_then(|raw| finalize_raw_capture(&ctx.storage, raw));

    if let Some(new_clip) = captured {
        if let Ok(saved) = ctx.storage.upsert_clip(new_clip, settings.max_history_items) {
            (ctx.on_new_clip)(&saved);
        }
    }
}

enum RawCapturePayload {
    File(Vec<String>),
    PngBytes(Vec<u8>),
    DibBytes(Vec<u8>),
    EphemeralImagePath(String),
    Text { text: String, html: Option<String> },
}

struct RawCapture {
    payload: RawCapturePayload,
    source_app: Option<String>,
    source_title: Option<String>,
}

unsafe fn capture_raw_while_open(
    source_app: Option<String>,
    source_title: Option<String>,
) -> Option<RawCapture> {
    // 1. Privacy Guard: Windows Clipboard Privacy Formats
    let fmt_exclude = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
    if fmt_exclude != 0 && IsClipboardFormatAvailable(fmt_exclude).is_ok() {
        return None;
    }

    let fmt_can_include = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
    if fmt_can_include != 0 && IsClipboardFormatAvailable(fmt_can_include).is_ok() {
        if let Some(dword) = read_dword_format(fmt_can_include) {
            if dword == 0 {
                return None;
            }
        }
    }

    // Inspect full clipboard format set for diagnostics & precedence decisions
    let fmt_png = RegisterClipboardFormatW(w!("PNG"));
    let fmt_shell_idlist = RegisterClipboardFormatW(w!("Shell IDList Array"));
    let has_hdrop = IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok();
    let has_png = fmt_png != 0 && IsClipboardFormatAvailable(fmt_png).is_ok();
    let has_dib = IsClipboardFormatAvailable(CF_DIB.0 as u32).is_ok();
    let has_shell_idlist =
        fmt_shell_idlist != 0 && IsClipboardFormatAvailable(fmt_shell_idlist).is_ok();
    let has_text = IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok();

    let hdrop_files = if has_hdrop { read_hdrop_files() } else { None };
    let hdrop_slice: &[String] = hdrop_files.as_deref().unwrap_or(&[]);

    let decision = decide_capture_mode(
        has_hdrop && !hdrop_slice.is_empty(),
        has_png || has_dib,
        has_shell_idlist,
        has_text,
        hdrop_slice,
    );

    crate::win32_hotkey::trace_log(format!(
        "CLIP_OFFER decision={decision:?} formats=[{}] hdrop_count={} source_app={:?}",
        enumerate_clipboard_format_names().join(","),
        hdrop_slice.len(),
        source_app
    ));

    match decision {
        CaptureMode::File => {
            if let Some(files) = hdrop_files {
                if !files.is_empty() {
                    return Some(RawCapture {
                        payload: RawCapturePayload::File(files),
                        source_app,
                        source_title,
                    });
                }
            }
        }
        CaptureMode::Image => {
            if has_png {
                if let Some(bytes) = read_raw_format_bytes(fmt_png) {
                    return Some(RawCapture {
                        payload: RawCapturePayload::PngBytes(bytes),
                        source_app,
                        source_title,
                    });
                }
            } else if has_dib {
                if let Some(dib) = read_raw_format_bytes(CF_DIB.0 as u32) {
                    return Some(RawCapture {
                        payload: RawCapturePayload::DibBytes(dib),
                        source_app,
                        source_title,
                    });
                }
            }
        }
        CaptureMode::EphemeralImageFile => {
            if let Some(path) = hdrop_slice.first() {
                return Some(RawCapture {
                    payload: RawCapturePayload::EphemeralImagePath(path.clone()),
                    source_app,
                    source_title,
                });
            }
        }
        CaptureMode::Text | CaptureMode::None => {}
    }

    // Fallback: Unicode Text (+ optional HTML Format)
    if has_text {
        if let Some(text) = read_unicode_text() {
            if text.trim().is_empty() {
                return None;
            }
            let fmt_html = RegisterClipboardFormatW(w!("HTML Format"));
            let html_content = if fmt_html != 0 && IsClipboardFormatAvailable(fmt_html).is_ok() {
                read_raw_format_bytes(fmt_html).and_then(|b| {
                    let s = String::from_utf8_lossy(&b).trim_end_matches('\0').to_string();
                    if s.is_empty() { None } else { Some(s) }
                })
            } else {
                None
            };

            return Some(RawCapture {
                payload: RawCapturePayload::Text {
                    text,
                    html: html_content,
                },
                source_app,
                source_title,
            });
        }
    }

    None
}

fn finalize_raw_capture(storage: &Storage, raw: RawCapture) -> Option<NewClip> {
    let RawCapture {
        payload,
        source_app,
        source_title,
    } = raw;

    match payload {
        RawCapturePayload::File(files) => {
            let joined = files.join("\n");
            let hash = blake3::hash(joined.as_bytes()).to_hex().to_string();
            let preview = if files.len() == 1 {
                Path::new(&files[0])
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| files[0].clone())
            } else {
                format!("{} files — {}", files.len(), make_preview(&files[0], 80))
            };
            let (thumb_path, image_width, image_height) =
                if files.len() == 1 && has_image_extension(&files[0]) {
                    match storage.save_file_thumbnail(Path::new(&files[0])) {
                        Some((tp, w, h)) => (Some(tp), Some(w), Some(h)),
                        None => (None, None, None),
                    }
                } else {
                    (None, None, None)
                };
            Some(NewClip {
                content_hash: hash,
                kind: ClipKind::File,
                text_content: Some(joined.clone()),
                html_content: None,
                preview_text: preview,
                blob_path: None,
                thumb_path,
                image_width,
                image_height,
                byte_size: joined.len(),
                source_app,
                source_title,
            })
        }
        RawCapturePayload::PngBytes(bytes) => {
            let (hash, blob_path, thumb_path, w, h) = storage.save_image_blob(&bytes).ok()?;
            Some(NewClip {
                content_hash: hash,
                kind: ClipKind::Image,
                text_content: None,
                html_content: None,
                preview_text: format!("Image {w}×{h}"),
                blob_path: Some(blob_path),
                thumb_path: Some(thumb_path),
                image_width: Some(w),
                image_height: Some(h),
                byte_size: bytes.len(),
                source_app,
                source_title,
            })
        }
        RawCapturePayload::DibBytes(dib) => {
            let bytes = convert_dib_bytes_to_png(&dib)?;
            let (hash, blob_path, thumb_path, w, h) = storage.save_image_blob(&bytes).ok()?;
            Some(NewClip {
                content_hash: hash,
                kind: ClipKind::Image,
                text_content: None,
                html_content: None,
                preview_text: format!("Image {w}×{h}"),
                blob_path: Some(blob_path),
                thumb_path: Some(thumb_path),
                image_width: Some(w),
                image_height: Some(h),
                byte_size: bytes.len(),
                source_app,
                source_title,
            })
        }
        RawCapturePayload::EphemeralImagePath(path) => {
            let bytes = read_image_file_as_png(Path::new(&path))?;
            let (hash, blob_path, thumb_path, w, h) = storage.save_image_blob(&bytes).ok()?;
            Some(NewClip {
                content_hash: hash,
                kind: ClipKind::Image,
                text_content: None,
                html_content: None,
                preview_text: format!("Image {w}×{h}"),
                blob_path: Some(blob_path),
                thumb_path: Some(thumb_path),
                image_width: Some(w),
                image_height: Some(h),
                byte_size: bytes.len(),
                source_app,
                source_title,
            })
        }
        RawCapturePayload::Text { text, html } => {
            let hash = blake3::hash(text.as_bytes()).to_hex().to_string();
            let kind = classify_text(&text);
            let preview_text = make_preview(&text, 240);
            let byte_size = text.len();
            Some(NewClip {
                content_hash: hash,
                kind,
                text_content: Some(text),
                html_content: html,
                preview_text,
                blob_path: None,
                thumb_path: None,
                image_width: None,
                image_height: None,
                byte_size,
                source_app,
                source_title,
            })
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptureMode {
    File,
    Image,
    EphemeralImageFile,
    Text,
    None,
}

fn decide_capture_mode(
    has_hdrop: bool,
    has_image: bool,
    has_shell_idlist: bool,
    has_text: bool,
    hdrop_files: &[String],
) -> CaptureMode {
    let ephemeral_image = has_hdrop && is_ephemeral_image_sidecar(hdrop_files);

    if has_hdrop && !ephemeral_image {
        // Real user file drop from Explorer (Shell IDList Array) or non-image multi-file drop
        if has_image && !has_shell_idlist {
            return CaptureMode::Image;
        }
        return CaptureMode::File;
    }

    if has_image {
        return CaptureMode::Image;
    }

    if ephemeral_image {
        return CaptureMode::EphemeralImageFile;
    }

    if has_text {
        return CaptureMode::Text;
    }

    CaptureMode::None
}

fn has_image_extension(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".bmp", ".webp", ".gif"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn is_ephemeral_image_sidecar(files: &[String]) -> bool {
    if files.len() != 1 {
        return false;
    }
    let path = &files[0];
    if !has_image_extension(path) {
        return false;
    }
    let lower = path.to_ascii_lowercase().replace('/', "\\");
    lower.contains("\\tempstate\\screenclip\\")
        || lower.contains("\\appdata\\local\\temp\\")
        || lower.contains("\\inetcache\\")
        || lower.contains("\\content.outlook\\")
}

fn read_image_file_as_png(path: &Path) -> Option<Vec<u8>> {
    let raw = std::fs::read(path).ok()?;
    if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(raw);
    }
    let img = image::load_from_memory(&raw).ok()?;
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

unsafe fn enumerate_clipboard_format_names() -> Vec<String> {
    let mut names = Vec::new();
    let mut fmt = 0u32;
    for _ in 0..32 {
        fmt = EnumClipboardFormats(fmt);
        if fmt == 0 {
            break;
        }
        let label = match fmt {
            1 => "CF_TEXT".to_string(),
            2 => "CF_BITMAP".to_string(),
            7 => "CF_OEMTEXT".to_string(),
            8 => "CF_DIB".to_string(),
            13 => "CF_UNICODETEXT".to_string(),
            15 => "CF_HDROP".to_string(),
            16 => "CF_LOCALE".to_string(),
            17 => "CF_DIBV5".to_string(),
            other => {
                let mut buf = [0u16; 128];
                let len = GetClipboardFormatNameW(other, &mut buf);
                if len > 0 {
                    String::from_utf16_lossy(&buf[..len as usize])
                } else {
                    format!("FMT({other})")
                }
            }
        };
        names.push(label);
    }
    names
}

unsafe fn read_dword_format(format: u32) -> Option<u32> {
    let bytes = read_raw_format_bytes(format)?;
    if bytes.len() >= 4 {
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    } else {
        None
    }
}

unsafe fn read_raw_format_bytes(format: u32) -> Option<Vec<u8>> {
    let handle = GetClipboardData(format).ok()?;
    let hglobal = HGLOBAL(handle.0);
    let size = GlobalSize(hglobal);
    if size == 0 {
        return None;
    }
    let ptr = GlobalLock(hglobal) as *const u8;
    if ptr.is_null() {
        return None;
    }
    let slice = std::slice::from_raw_parts(ptr, size);
    let out = slice.to_vec();
    let _ = GlobalUnlock(hglobal);
    Some(out)
}

unsafe fn read_unicode_text() -> Option<String> {
    let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
    let hglobal = HGLOBAL(handle.0);
    let ptr = GlobalLock(hglobal) as *const u16;
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    let max_u16 = GlobalSize(hglobal) / 2;
    while len < max_u16 && *ptr.add(len) != 0 {
        len += 1;
    }
    let slice = std::slice::from_raw_parts(ptr, len);
    let text = String::from_utf16_lossy(slice);
    let _ = GlobalUnlock(hglobal);
    Some(text)
}

unsafe fn read_hdrop_files() -> Option<Vec<String>> {
    let handle = GetClipboardData(CF_HDROP.0 as u32).ok()?;
    let hdrop = HDROP(handle.0);
    let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
    if count == 0 {
        return None;
    }
    let mut files = Vec::with_capacity(count as usize);
    for i in 0..count {
        let len = DragQueryFileW(hdrop, i, None);
        if len > 0 {
            let mut buf = vec![0u16; (len + 1) as usize];
            DragQueryFileW(hdrop, i, Some(&mut buf));
            let s = OsString::from_wide(&buf[..len as usize])
                .to_string_lossy()
                .into_owned();
            files.push(s);
        }
    }
    Some(files)
}

fn convert_dib_bytes_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < std::mem::size_of::<BITMAPINFOHEADER>() {
        return None;
    }

    let hdr = unsafe { std::ptr::read_unaligned(dib.as_ptr() as *const BITMAPINFOHEADER) };
    let header_size = hdr.biSize as usize;
    let color_table_size = if hdr.biClrUsed != 0 {
        (hdr.biClrUsed as usize) * 4
    } else if hdr.biBitCount <= 8 {
        (1usize << hdr.biBitCount) * 4
    } else if hdr.biCompression == 3 && header_size == 40 {
        12
    } else {
        0
    };

    let pixel_offset = 14 + header_size + color_table_size;
    let file_size = 14 + dib.len();

    let mut bmp = Vec::with_capacity(file_size);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(file_size as u32).to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&(pixel_offset as u32).to_le_bytes());
    bmp.extend_from_slice(dib);

    let img = image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp).ok()?;
    let mut png_out = Cursor::new(Vec::new());
    img.write_to(&mut png_out, image::ImageFormat::Png).ok()?;
    Some(png_out.into_inner())
}

pub(crate) fn is_surrogate_process_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    matches!(
        stem,
        "svchost"
            | "applicationframehost"
            | "runtimebroker"
            | "dllhost"
            | "csrss"
            | "dwm"
            | "sihost"
            | "shellexperiencehost"
            | "textinputhost"
            | "searchhost"
            | "startmenuexperiencehost"
    )
}

unsafe fn get_source_app_info() -> (Option<String>, Option<String>) {
    let self_pid = GetCurrentProcessId();
    let mut fallback_surrogate: Option<(Option<String>, Option<String>)> = None;

    // Prefer actual clipboard owner over foreground window so background/overlay producers
    // (e.g. ScreenClippingHost) are not misattributed to Klip or the underlying window.
    // Skip Windows surrogate/broker processes (svchost, ApplicationFrameHost, etc.) so we
    // resolve the real foreground app whenever possible.
    if let Ok(owner_hwnd) = GetClipboardOwner() {
        if !owner_hwnd.0.is_null() {
            let (app, title, pid) = query_hwnd_app_info(owner_hwnd);
            if pid != 0 && pid != self_pid {
                if let Some(ref app_name) = app {
                    if !is_surrogate_process_name(app_name) {
                        return (app, title);
                    }
                    fallback_surrogate = Some((app, title));
                }
            }
        }
    }

    let fg_hwnd = GetForegroundWindow();
    if !fg_hwnd.0.is_null() {
        let (app, title, pid) = query_hwnd_app_info(fg_hwnd);
        if pid != 0 && pid != self_pid {
            if let Some(ref app_name) = app {
                if !is_surrogate_process_name(app_name) {
                    return (app, title);
                }
            }
        }
    }

    fallback_surrogate.unwrap_or((None, None))
}

unsafe fn query_hwnd_app_info(hwnd: HWND) -> (Option<String>, Option<String>, u32) {
    let mut title_buf = [0u16; 256];
    let title_len = GetWindowTextW(hwnd, &mut title_buf);
    let title = if title_len > 0 {
        Some(String::from_utf16_lossy(&title_buf[..title_len as usize]))
    } else {
        None
    };

    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 {
        return (None, title, 0);
    }

    let proc_handle = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
        Ok(h) => h,
        Err(_) => return (None, title, pid),
    };

    let mut path_buf = [0u16; 512];
    let mut size = path_buf.len() as u32;
    let app_name = if QueryFullProcessImageNameW(
        proc_handle,
        PROCESS_NAME_WIN32,
        windows::core::PWSTR(path_buf.as_mut_ptr()),
        &mut size,
    )
    .is_ok()
    {
        let full = String::from_utf16_lossy(&path_buf[..size as usize]);
        Path::new(&full)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
    } else {
        None
    };

    let _ = windows::Win32::Foundation::CloseHandle(proc_handle);
    (app_name, title, pid)
}

pub fn get_foreground_hwnd() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

pub fn write_clip_to_clipboard(item: &ClipItem, plain_only: bool, override_text: Option<&str>) -> Result<(), String> {
    // Pre-decode image & encode BMP BEFORE acquiring the global Win32 OpenClipboard lock
    let prepared_image: Option<(Vec<u8>, Vec<u8>)> = if override_text.is_none() && item.kind == ClipKind::Image {
        if let Some(ref blob_path) = item.blob_path {
            let png_bytes = std::fs::read(blob_path)
                .map_err(|e| format!("Failed to read image blob: {e}"))?;
            let img = image::load_from_memory(&png_bytes)
                .map_err(|e| format!("Decode PNG failed: {e}"))?;
            let mut bmp_buf = Cursor::new(Vec::new());
            img.write_to(&mut bmp_buf, image::ImageFormat::Bmp)
                .map_err(|e| format!("Encode BMP failed: {e}"))?;
            Some((png_bytes, bmp_buf.into_inner()))
        } else {
            None
        }
    } else {
        None
    };

    unsafe {
        let mut opened = false;
        for attempt in 0..6 {
            if OpenClipboard(HWND(std::ptr::null_mut())).is_ok() {
                opened = true;
                break;
            }
            thread::sleep(Duration::from_millis(10 * (attempt + 1)));
        }
        if !opened {
            return Err("Could not open Windows clipboard (locked by another app)".to_string());
        }

        SELF_PASTE_IN_PROGRESS.store(true, Ordering::SeqCst);

        let res = (|| -> Result<(), String> {
            EmptyClipboard().map_err(|e| format!("EmptyClipboard failed: {e}"))?;

            if let Some(text) = override_text {
                set_unicode_text_locked(text)?;
                return Ok(());
            }

            match item.kind {
                ClipKind::Image => {
                    if let Some((ref png_bytes, ref bmp)) = prepared_image {
                        let fmt_png = RegisterClipboardFormatW(w!("PNG"));
                        if fmt_png != 0 {
                            let _ = set_raw_bytes_locked(fmt_png, png_bytes);
                        }
                        if bmp.len() > 14 {
                            set_raw_bytes_locked(CF_DIB.0 as u32, &bmp[14..])?;
                        }
                    }
                }
                ClipKind::File => {
                    if let Some(ref text) = item.text_content {
                        if plain_only {
                            set_unicode_text_locked(text)?;
                        } else {
                            let paths: Vec<&str> = text
                                .lines()
                                .map(|l| l.trim())
                                .filter(|l| !l.is_empty())
                                .collect();
                            if !paths.is_empty() {
                                set_hdrop_locked(&paths)?;
                            }
                        }
                    }
                }
                _ => {
                    if let Some(ref text) = item.text_content {
                        set_unicode_text_locked(text)?;
                        if !plain_only {
                            if let Some(ref html) = item.html_content {
                                let fmt_html = RegisterClipboardFormatW(w!("HTML Format"));
                                if fmt_html != 0 {
                                    let mut bytes = html.as_bytes().to_vec();
                                    bytes.push(0);
                                    let _ = set_raw_bytes_locked(fmt_html, &bytes);
                                }
                            }
                        }
                    }
                }
            }
            Ok(())
        })();

        // Record sequence number both before AND after CloseClipboard() so any
        // format-synthesis increment during close does not trigger self-ingestion.
        let seq_before_close = GetClipboardSequenceNumber();
        SELF_PASTE_SEQ.store(seq_before_close, Ordering::SeqCst);
        let _ = CloseClipboard();
        let seq_after_close = GetClipboardSequenceNumber();
        SELF_PASTE_SEQ.store(seq_after_close, Ordering::SeqCst);
        SELF_PASTE_IN_PROGRESS.store(false, Ordering::SeqCst);

        res
    }
}

unsafe fn set_unicode_text_locked(text: &str) -> Result<(), String> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let byte_len = wide.len() * 2;
    let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, byte_len);
    set_raw_bytes_locked(CF_UNICODETEXT.0 as u32, bytes)
}

fn build_dropfiles_bytes(paths: &[&str]) -> Vec<u8> {
    let header_size = std::mem::size_of::<DROPFILES>();
    let header = DROPFILES {
        pFiles: header_size as u32,
        pt: POINT { x: 0, y: 0 },
        fNC: BOOL(0),
        fWide: BOOL(1),
    };

    let mut wide_chars: Vec<u16> = Vec::new();
    for path in paths {
        wide_chars.extend(path.encode_utf16());
        wide_chars.push(0);
    }
    wide_chars.push(0); // double-null terminator

    let mut out = Vec::with_capacity(header_size + wide_chars.len() * 2);
    let header_bytes = unsafe {
        std::slice::from_raw_parts(&header as *const DROPFILES as *const u8, header_size)
    };
    out.extend_from_slice(header_bytes);
    for u in wide_chars {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

unsafe fn set_hdrop_locked(paths: &[&str]) -> Result<(), String> {
    let bytes = build_dropfiles_bytes(paths);
    set_raw_bytes_locked(CF_HDROP.0 as u32, &bytes)
}

unsafe fn set_raw_bytes_locked(format: u32, bytes: &[u8]) -> Result<(), String> {
    if bytes.is_empty() {
        return Err("Refusing to write empty clipboard buffer".to_string());
    }
    let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes.len())
        .map_err(|e| format!("GlobalAlloc failed: {e}"))?;
    let ptr = GlobalLock(hglobal) as *mut u8;
    if ptr.is_null() {
        let err = GetLastError();
        let _ = GlobalFree(hglobal);
        return Err(format!("GlobalLock failed: {err:?}"));
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
    let _ = GlobalUnlock(hglobal);
    if let Err(e) = SetClipboardData(format, HANDLE(hglobal.0)) {
        let _ = GlobalFree(hglobal);
        return Err(format!("SetClipboardData failed: {e}"));
    }
    Ok(())
}

pub fn focus_and_send_paste(target_hwnd: isize, was_active_mode: bool) -> PasteResult {
    unsafe {
        if target_hwnd == 0 {
            return PasteResult {
                pasted: false,
                uipi_blocked: false,
                message: Some("Copied to clipboard (no previous window to paste into)".to_string()),
            };
        }

        let hwnd = HWND(target_hwnd as *mut std::ffi::c_void);
        if is_target_elevated_above_us(hwnd) {
            return PasteResult {
                pasted: false,
                uipi_blocked: true,
                message: Some(
                    "คัดลอกแล้ว — หน้าต่างปลายทางรันสิทธิ์ Administrator (UIPI) กรุณากด Ctrl+V เอง"
                        .to_string(),
                ),
            };
        }

        let fg_now = GetForegroundWindow();
        let fast_path = !was_active_mode && (fg_now.0 as isize == target_hwnd);
        crate::win32_hotkey::trace_log(format!(
            "PASTE_PRE_SEND target=0x{target_hwnd:X} fg_now=0x{:X} was_active={was_active_mode} fast_path={fast_path} {}",
            fg_now.0 as usize,
            crate::win32_overlay::focus_state_diag()
        ));

        if fast_path {
            // Non-activating fast path: target browser never lost focus/caret, so avoid SetForegroundWindow.
            thread::sleep(Duration::from_millis(8));
        } else {
            // Stage-2 active mode fallback: restore foreground to target and verify before SendInput.
            let _ = SetForegroundWindow(hwnd);
            let mut focused = false;
            for _ in 0..10 {
                if GetForegroundWindow().0 as isize == target_hwnd {
                    focused = true;
                    break;
                }
                thread::sleep(Duration::from_millis(8));
            }
            if !focused {
                return PasteResult {
                    pasted: false,
                    uipi_blocked: false,
                    message: Some(
                        "คัดลอกแล้ว — ไม่สามารถสลับโฟกัสกลับหน้าต่างปลายทางได้ กรุณากด Ctrl+V เอง"
                            .to_string(),
                    ),
                };
            }
            thread::sleep(Duration::from_millis(12));
        }

        // Only release modifier keys that are actually currently held down (avoids spurious Start Menu triggers)
        let mut inputs: Vec<INPUT> = Vec::with_capacity(10);
        for vk in [VK_LWIN, VK_RWIN, VK_LMENU, VK_RMENU, VK_LSHIFT, VK_RSHIFT] {
            if (GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000) != 0 {
                inputs.push(key_input(vk, true));
            }
        }
        inputs.push(key_input(VK_CONTROL, false));
        inputs.push(key_input(VK_V, false));
        inputs.push(key_input(VK_V, true));
        inputs.push(key_input(VK_CONTROL, true));

        let sent = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        crate::win32_hotkey::trace_log(format!(
            "PASTE_POST_SEND sent={sent}/{} {}",
            inputs.len(),
            crate::win32_overlay::focus_state_diag()
        ));
        if sent == 0 {
            return PasteResult {
                pasted: false,
                uipi_blocked: true,
                message: Some("คัดลอกแล้ว — ส่งคำสั่งวางไม่สำเร็จ กรุณากด Ctrl+V".to_string()),
            };
        }

        PasteResult {
            pasted: true,
            uipi_blocked: false,
            message: None,
        }
    }
}

fn key_input(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if key_up { KEYEVENTF_KEYUP } else { Default::default() },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

unsafe fn is_target_elevated_above_us(target: HWND) -> bool {
    let our_elevated = is_process_elevated(GetCurrentProcess()).unwrap_or(false);
    if our_elevated {
        return false;
    }

    let mut pid = 0u32;
    GetWindowThreadProcessId(target, Some(&mut pid));
    if pid == 0 {
        return false;
    }

    match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
        Ok(h) => {
            // From Medium IL, OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION) succeeds on High IL
            // processes, but OpenProcessToken(TOKEN_QUERY) fails with ERROR_ACCESS_DENIED (None).
            let elevated = is_process_elevated(h).unwrap_or(true);
            let _ = windows::Win32::Foundation::CloseHandle(h);
            elevated
        }
        Err(_) => {
            // Access denied on OpenProcess for a standard process usually indicates elevated target
            true
        }
    }
}

unsafe fn is_process_elevated(process: HANDLE) -> Option<bool> {
    let mut token = HANDLE::default();
    OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
    let mut elevation = TOKEN_ELEVATION::default();
    let mut ret_len = 0u32;
    let ok = GetTokenInformation(
        token,
        TokenElevation,
        Some(&mut elevation as *mut _ as *mut _),
        std::mem::size_of::<TOKEN_ELEVATION>() as u32,
        &mut ret_len,
    )
    .is_ok();
    let _ = windows::Win32::Foundation::CloseHandle(token);
    if ok {
        Some(elevation.TokenIsElevated != 0)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn matrix_snipping_tool_phase1_and_phase2_classify_as_image() {
        let screenclip_path = vec![
            r"C:\Users\Chanakun\AppData\Local\Packages\MicrosoftWindows.Client.Core_cw5n1h2txyewy\TempState\ScreenClip\{9A55E268-279C-4E77-A229-E56D8DDCC5D7}.png"
                .to_string(),
        ];

        // Phase 1: PNG/CF_DIB only
        assert_eq!(
            decide_capture_mode(false, true, false, false, &[]),
            CaptureMode::Image
        );
        // Phase 2: PNG/CF_DIB + ephemeral ScreenClip CF_HDROP
        assert_eq!(
            decide_capture_mode(true, true, false, false, &screenclip_path),
            CaptureMode::Image
        );
        // Edge case: ScreenClip CF_HDROP only (no PNG/DIB) -> dereference into Image blob
        assert_eq!(
            decide_capture_mode(true, false, false, false, &screenclip_path),
            CaptureMode::EphemeralImageFile
        );
    }

    #[test]
    fn matrix_explorer_real_files_stay_file_kind() {
        let real_png = vec![r"D:\Pictures\screenshot.png".to_string()];
        let multi_files = vec![
            r"D:\Docs\a.png".to_string(),
            r"D:\Docs\b.txt".to_string(),
        ];

        // Explorer Ctrl+C on a real .png file (CF_HDROP + Shell IDList Array, no PNG/DIB)
        assert_eq!(
            decide_capture_mode(true, false, true, false, &real_png),
            CaptureMode::File
        );
        // Explorer Ctrl+C on multiple files
        assert_eq!(
            decide_capture_mode(true, false, true, false, &multi_files),
            CaptureMode::File
        );
        // Explorer Ctrl+C even if a thumbnail bitmap is present alongside Shell IDList Array
        assert_eq!(
            decide_capture_mode(true, true, true, false, &real_png),
            CaptureMode::File
        );
    }

    #[test]
    fn matrix_browser_or_app_image_with_temp_hdrop_prefers_image() {
        let temp_img = vec![r"C:\Users\Chanakun\AppData\Local\Temp\clip_1234.png".to_string()];
        assert!(is_ephemeral_image_sidecar(&temp_img));
        assert_eq!(
            decide_capture_mode(true, true, false, true, &temp_img),
            CaptureMode::Image
        );
        // Non-Shell app offering image + arbitrary file path prefers image
        let app_img = vec![r"D:\Work\export.png".to_string()];
        assert_eq!(
            decide_capture_mode(true, true, false, false, &app_img),
            CaptureMode::Image
        );
    }

    #[test]
    fn dropfiles_binary_roundtrip_via_win32_drag_query_file() {
        let paths = [r"D:\AntiGravity Project\ทดสอบ.png", r"C:\Temp\file two.txt"];
        let bytes = build_dropfiles_bytes(&paths);

        // Verify DROPFILES header fields
        assert_eq!(bytes.len() > std::mem::size_of::<DROPFILES>(), true);
        let p_files = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        assert_eq!(p_files as usize, std::mem::size_of::<DROPFILES>());

        // Verify Win32 DragQueryFileW parses our DROPFILES buffer back identically (without touching system clipboard)
        unsafe {
            let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).expect("GlobalAlloc");
            let ptr = GlobalLock(hglobal) as *mut u8;
            assert!(!ptr.is_null());
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            let _ = GlobalUnlock(hglobal);

            let hdrop = HDROP(hglobal.0);
            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
            assert_eq!(count, 2);

            let mut parsed = Vec::new();
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None);
                let mut buf = vec![0u16; (len + 1) as usize];
                DragQueryFileW(hdrop, i, Some(&mut buf));
                parsed.push(
                    OsString::from_wide(&buf[..len as usize])
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            let _ = windows::Win32::Foundation::GlobalFree(hglobal);

            assert_eq!(parsed, vec![paths[0].to_string(), paths[1].to_string()]);
        }
    }

    #[test]
    fn ephemeral_image_survives_source_file_deletion_after_blob_ingestion() {
        let tmp_dir = std::env::temp_dir().join(format!("klip_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let src_png = tmp_dir.join("ephemeral_snip.png");

        // Create a real 4x4 PNG
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 122, 255, 255]));
        img.save(&src_png).expect("save temp png");

        let storage = Storage::open_in_memory(tmp_dir.join("blobs")).expect("open storage");
        let bytes = read_image_file_as_png(&src_png).expect("read png");
        let (_hash, blob_path, thumb_path, w, h) =
            storage.save_image_blob(&bytes).expect("save blob");
        assert_eq!((w, h), (4, 4));

        // Evict the ephemeral source file
        std::fs::remove_file(&src_png).expect("remove ephemeral source");
        assert!(!src_png.exists());

        // Blob and thumbnail must still exist and decode
        let blob_bytes = std::fs::read(PathBuf::from(&blob_path)).expect("read saved blob");
        let decoded = image::load_from_memory(&blob_bytes).expect("decode saved blob");
        assert_eq!((decoded.width(), decoded.height()), (4, 4));
        assert!(PathBuf::from(&thumb_path).exists());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
