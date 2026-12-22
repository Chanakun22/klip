use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::ClipKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Th,
    En,
}

impl Lang {
    pub fn strings(self) -> &'static Strings {
        match self {
            Lang::Th => &TH,
            Lang::En => &EN,
        }
    }
}

/// RFC 4647 BCP 47 Lookup over an ordered preferred-language list.
/// Progressive subtag truncation (e.g. `th-TH` -> `th`, `en-GB` -> `en`).
/// Falls back to `Lang::En` when no supported language matches.
pub fn resolve_locale_from_tags<S: AsRef<str>>(tags: &[S]) -> Lang {
    for raw in tags {
        let normalized = raw.as_ref().trim().replace('_', "-").to_ascii_lowercase();
        let mut slice = normalized.as_str();
        while !slice.is_empty() {
            match slice {
                "th" => return Lang::Th,
                "en" => return Lang::En,
                _ => {}
            }
            match slice.rsplit_once('-') {
                Some((parent, _)) => slice = parent,
                None => break,
            }
        }
    }
    Lang::En
}

/// Reads the ordered Windows Display Language list via `GetUserPreferredUILanguages(MUI_LANGUAGE_NAME)`.
#[cfg(windows)]
pub fn system_preferred_ui_language_tags() -> Vec<String> {
    use windows::core::PWSTR;
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};

    unsafe {
        let mut num_langs: u32 = 0;
        let mut buf_len: u32 = 0;
        if GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut num_langs,
            PWSTR::null(),
            &mut buf_len,
        )
        .is_err()
            || buf_len == 0
        {
            return Vec::new();
        }
        let mut buf = vec![0u16; buf_len as usize];
        if GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut num_langs,
            PWSTR(buf.as_mut_ptr()),
            &mut buf_len,
        )
        .is_err()
        {
            return Vec::new();
        }
        // Multi-string buffer: null-delimited UTF-16 strings ending with double-null
        buf.split(|&u| u == 0)
            .take_while(|slice| !slice.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }
}

#[cfg(not(windows))]
pub fn system_preferred_ui_language_tags() -> Vec<String> {
    std::env::var("LC_ALL")
        .or_else(|_| std::env::var("LANG"))
        .map(|v| vec![v.split('.').next().unwrap_or("").to_string()])
        .unwrap_or_default()
}

pub fn detect_system_language() -> Lang {
    let tags = system_preferred_ui_language_tags();
    resolve_locale_from_tags(&tags)
}

pub fn resolve_lang(setting: &str) -> Lang {
    match setting {
        "th" => Lang::Th,
        "en" => Lang::En,
        _ => detect_system_language(),
    }
}

/// Exhaustive compile-time UI message catalog.
pub struct Strings {
    // Search & filter bar
    pub search_placeholder: &'static str,
    pub filter_all: &'static str,
    pub filter_pinned: &'static str,
    pub filter_text: &'static str,
    pub filter_image: &'static str,
    pub filter_more: &'static str,
    pub filter_type_all: &'static str,
    pub chip_keep_open: &'static str,
    pub chip_paused: &'static str,
    pub kind_code: &'static str,
    pub kind_link: &'static str,
    pub kind_color: &'static str,
    pub kind_file: &'static str,

    // Paused & status banners
    pub paused_banner: &'static str,
    pub resume_capture_btn: &'static str,
    pub undo_deleted: &'static str,
    pub undo_btn: &'static str,

    // List states
    pub load_error_title: &'static str,
    pub empty_pinned_title: &'static str,
    pub empty_pinned_desc: &'static str,
    pub empty_search_title: &'static str,
    pub empty_search_desc: &'static str,
    pub empty_clear_search_btn: &'static str,
    pub empty_history_title: &'static str,
    pub empty_history_desc: &'static str,

    // Footer
    pub footer_paused: &'static str,
    pub footer_shortcuts: &'static str,
    pub footer_shift_plain: &'static str,
    pub footer_ctrl_quick: &'static str,

    // Context menu
    pub menu_quicklook: &'static str,
    pub menu_paste_now: &'static str,
    pub menu_paste_plain: &'static str,
    pub menu_copy_only: &'static str,
    pub menu_format_json: &'static str,
    pub menu_strip_utm: &'static str,
    pub menu_pin: &'static str,
    pub menu_unpin: &'static str,
    pub menu_unmark_pasted: &'static str,
    pub menu_settings: &'static str,
    pub menu_delete: &'static str,
    pub menu_hint_default: &'static str,
    pub menu_hint_quicklook: &'static str,
    pub menu_hint_paste_rich: &'static str,
    pub menu_hint_paste_plain_default: &'static str,
    pub menu_hint_paste_image: &'static str,
    pub menu_hint_paste_plain: &'static str,
    pub menu_hint_copy_only: &'static str,
    pub menu_hint_format_json: &'static str,
    pub menu_hint_strip_utm: &'static str,
    pub menu_hint_pin: &'static str,
    pub menu_hint_unpin: &'static str,
    pub menu_hint_unmark_pasted: &'static str,
    pub menu_hint_delete: &'static str,

    // QuickLook
    pub quicklook_loading_image: &'static str,
    pub quicklook_paste_now: &'static str,
    pub quicklook_plain: &'static str,
    pub quicklook_copy: &'static str,
    pub quicklook_json: &'static str,
    pub quicklook_strip_utm: &'static str,
    pub quicklook_nav_hint: &'static str,

    // Settings
    pub settings_back: &'static str,
    pub settings_title: &'static str,
    pub settings_cancel: &'static str,
    pub settings_save: &'static str,
    pub settings_group_general: &'static str,
    pub settings_group_appearance: &'static str,
    pub settings_group_privacy: &'static str,
    pub settings_group_data: &'static str,
    pub settings_tab_general: &'static str,
    pub settings_tab_appearance: &'static str,
    pub settings_tab_privacy: &'static str,
    pub settings_tab_data: &'static str,

    pub setting_pause_title: &'static str,
    pub setting_pause_hint: &'static str,
    pub setting_autostart_title: &'static str,
    pub setting_autostart_hint: &'static str,
    pub setting_win_v_title: &'static str,
    pub setting_win_v_hint: &'static str,
    pub setting_plain_default_title: &'static str,
    pub setting_plain_default_hint: &'static str,
    pub setting_keep_open_after_paste_title: &'static str,
    pub setting_keep_open_after_paste_hint: &'static str,

    pub setting_language_title: &'static str,
    pub setting_language_hint: &'static str,
    pub setting_font_size_title: &'static str,
    pub setting_font_size_hint: &'static str,
    pub setting_theme_title: &'static str,
    pub setting_theme_hint: &'static str,
    pub setting_pos_mode_title: &'static str,
    pub setting_pos_mode_hint: &'static str,
    pub setting_anchor_title: &'static str,
    pub setting_anchor_hint: &'static str,
    pub setting_reset_pos_title: &'static str,
    pub setting_reset_pos_hint: &'static str,
    pub setting_reset_pos_btn: &'static str,
    pub setting_taskbar_title: &'static str,
    pub setting_taskbar_hint: &'static str,

    pub setting_retention_title: &'static str,
    pub setting_retention_hint: &'static str,
    pub setting_max_history_title: &'static str,
    pub setting_max_history_hint: &'static str,
    pub setting_excluded_title: &'static str,
    pub setting_excluded_hint: &'static str,
    pub setting_excluded_empty: &'static str,
    pub setting_excluded_placeholder: &'static str,
    pub setting_excluded_add: &'static str,

    pub setting_clear_title: &'static str,
    pub setting_clear_hint: &'static str,
    pub setting_clear_btn: &'static str,
    pub setting_clear_confirm: &'static str,
    pub stats_loading: &'static str,

    // Picker options
    pub lang_system: &'static str,
    pub lang_thai: &'static str,
    pub lang_english: &'static str,

    pub font_small: &'static str,
    pub font_medium: &'static str,
    pub font_large: &'static str,

    pub theme_system: &'static str,
    pub theme_light: &'static str,
    pub theme_dark: &'static str,

    pub pos_fixed: &'static str,
    pub pos_free: &'static str,
    pub pos_cursor: &'static str,
    pub tip_keep_open: &'static str,
    pub tip_unpin_window: &'static str,
    pub tip_pause: &'static str,
    pub tip_resume: &'static str,
    pub tip_close: &'static str,
    pub tip_settings: &'static str,
    pub tip_pin_item: &'static str,
    pub tip_unpin_item: &'static str,
    pub tip_more_actions: &'static str,

    pub anchor_bottom_right: &'static str,
    pub anchor_top_right: &'static str,
    pub anchor_bottom_left: &'static str,
    pub anchor_top_left: &'static str,
    pub anchor_center: &'static str,

    pub retention_24h: &'static str,
    pub retention_7d: &'static str,
    pub retention_30d: &'static str,
    pub retention_never: &'static str,

    // Toasts
    pub toast_copied: &'static str,
    pub toast_copy_failed: &'static str,
    pub toast_item_not_found: &'static str,
    pub toast_pinned: &'static str,
    pub toast_unpinned: &'static str,
    pub toast_pin_failed: &'static str,
    pub toast_delete_failed: &'static str,
    pub toast_restored: &'static str,
    pub toast_restore_failed: &'static str,
    pub toast_paused: &'static str,
    pub toast_resumed: &'static str,
    pub toast_reset_pos: &'static str,
    pub toast_clear_failed: &'static str,
    pub toast_settings_saved: &'static str,
    pub toast_uipi_blocked: &'static str,
    pub toast_paste_failed: &'static str,
    pub badge_pasted: &'static str,
    pub badge_next: &'static str,
    pub session_reset_btn: &'static str,

    // System Tray
    pub tray_open: &'static str,
    pub tray_settings: &'static str,
    pub tray_pause: &'static str,
    pub tray_resume: &'static str,
    pub tray_quit: &'static str,

    // In-app Updater
    pub update_downloading: &'static str,
    pub update_check_btn: &'static str,
    pub update_checking: &'static str,
    pub update_up_to_date: &'static str,
    pub update_failed_prefix: &'static str,
}

pub const TH: Strings = Strings {
    search_placeholder: "ค้นหาคลิปบอร์ด... (Ctrl+F)",
    filter_all: "ทั้งหมด",
    filter_pinned: "ปักหมุด",
    filter_text: "ข้อความ",
    filter_image: "รูปภาพ",
    filter_more: "อื่นๆ",
    filter_type_all: "ทุกประเภท",
    chip_keep_open: "เปิดค้าง",
    chip_paused: "พักจับ",
    kind_code: "โค้ด",
    kind_link: "ลิงก์",
    kind_color: "สี",
    kind_file: "ไฟล์",

    paused_banner: "พักการบันทึกคลิปบอร์ดชั่วคราว",
    resume_capture_btn: "เปิดจับต่อ",
    undo_deleted: "ลบรายการแล้ว",
    undo_btn: "เลิกทำ (Ctrl+Z)",

    load_error_title: "โหลดข้อมูลไม่สำเร็จ",
    empty_pinned_title: "ยังไม่มีรายการที่ปักหมุด",
    empty_pinned_desc: "เลื่อนเมาส์ไปที่รายการ แล้วกดไอคอนหมุดเพื่อเก็บไว้ใช้บ่อย",
    empty_search_title: "ไม่พบรายการที่ตรงกัน",
    empty_search_desc: "ลองเปลี่ยนคำค้นหาหรือสลับตัวกรอง",
    empty_clear_search_btn: "ล้างคำค้นหา",
    empty_history_title: "ยังไม่มีประวัติคลิปบอร์ด",
    empty_history_desc: "กด Ctrl+C จากแอปใดก็ได้ รายการจะปรากฏที่นี่ทันที",

    footer_paused: "กำลังพักบันทึก",
    footer_shortcuts: "คลิกซ้าย วาง · คลิกขวา เพิ่มเติม · Space ดูเต็ม",
    footer_shift_plain: "ข้อความล้วน · คลิกหรือ Enter วางแบบตัดฟอร์แมต",
    footer_ctrl_quick: "กด 1–9 วางทันที · Ctrl+F ค้นหา · Ctrl+P ปักหมุด",

    menu_quicklook: "ดูตัวอย่างเต็ม",
    menu_paste_now: "วางทันที",
    menu_paste_plain: "วางแบบข้อความล้วน",
    menu_copy_only: "คัดลอกลงคลิปบอร์ดเท่านั้น",
    menu_format_json: "จัดรูปแบบ JSON แล้ววาง",
    menu_strip_utm: "ล้างพารามิเตอร์ UTM แล้ววาง",
    menu_pin: "ปักหมุดรายการนี้",
    menu_unpin: "ถอดหมุดรายการนี้",
    menu_unmark_pasted: "ทำเครื่องหมายว่ายังไม่ได้วาง",
    menu_settings: "ตั้งค่า Klip",
    menu_delete: "ลบรายการนี้",
    menu_hint_default: "ชี้ที่คำสั่งเพื่อดูคำอธิบาย · Esc ปิด",
    menu_hint_quicklook: "เปิดดูเนื้อหาทั้งหมดก่อนตัดสินใจวาง",
    menu_hint_paste_rich: "คงฟอร์แมตเดิมแล้วกด Ctrl+V วางลงแอปเดิมทันที",
    menu_hint_paste_plain_default: "ตัดฟอร์แมตและกด Ctrl+V วางทันที (ตามตั้งค่า)",
    menu_hint_paste_image: "คัดลอกรูปแล้วกด Ctrl+V วางลงแอปเดิมทันที",
    menu_hint_paste_plain: "ตัดสี ฟอนต์ และ HTML ออก เหลือเฉพาะข้อความ",
    menu_hint_copy_only: "โหลดกลับเข้าคลิปบอร์ด ไม่กดวางให้อัตโนมัติ",
    menu_hint_format_json: "จัดย่อหน้า JSON ให้อ่านง่ายแล้ววางทันที",
    menu_hint_strip_utm: "ลบค่าติดตาม (?utm_*) ออกจากลิงก์แล้ววางทันที",
    menu_hint_pin: "ตรึงไว้ด้านบนและไม่ถูกลบอัตโนมัติตามเวลา",
    menu_hint_unpin: "ปลดการตรึง กลับเข้าคิวประวัติตามปกติ",
    menu_hint_unmark_pasted: "ล้างเครื่องหมายวางแล้วของรายการนี้",
    menu_hint_delete: "ลบออกจากประวัติ (กด Ctrl+Z เพื่อเลิกทำได้)",

    quicklook_loading_image: "กำลังโหลดรูปภาพ...",
    quicklook_paste_now: "วางทันที",
    quicklook_plain: "Plain",
    quicklook_copy: "คัดลอก",
    quicklook_json: "JSON",
    quicklook_strip_utm: "ล้าง UTM",
    quicklook_nav_hint: "↑↓ เปลี่ยนรายการ · Space หรือ Esc ปิด",

    settings_back: "← กลับ",
    settings_title: "ตั้งค่า Klip",
    settings_cancel: "ยกเลิก",
    settings_save: "บันทึกการตั้งค่า",
    settings_group_general: "ทั่วไป",
    settings_group_appearance: "หน้าตาและหน้าต่าง",
    settings_group_privacy: "ประวัติและความเป็นส่วนตัว",
    settings_group_data: "การจัดการข้อมูล",
    settings_tab_general: "ทั่วไป",
    settings_tab_appearance: "หน้าตา",
    settings_tab_privacy: "ส่วนตัว",
    settings_tab_data: "ข้อมูล",

    setting_pause_title: "พักการบันทึกคลิปบอร์ดชั่วคราว",
    setting_pause_hint: "หยุดเก็บรายการใหม่ชั่วคราวโดยไม่ปิดแอป",
    setting_autostart_title: "เปิดอัตโนมัติเมื่อเข้า Windows",
    setting_autostart_hint: "เริ่มทำงานแบบเงียบใน System Tray",
    setting_win_v_title: "แทนที่คีย์ลัด Win+V ของ Windows",
    setting_win_v_hint: "มี Alt+V เป็นคีย์สำรอง",
    setting_plain_default_title: "วางแบบข้อความล้วนเป็นค่าเริ่มต้น",
    setting_plain_default_hint: "ตัดฟอร์แมตและสีพื้นหลังออกอัตโนมัติ",
    setting_keep_open_after_paste_title: "เปิดค้างไว้หลังวางข้อความ",
    setting_keep_open_after_paste_hint: "ไม่พับหน้าต่าง Klip อัตโนมัติหลังวาง (กด Esc หรือคลิกนอกกรอบเพื่อปิด)",

    setting_language_title: "ภาษา",
    setting_language_hint: "ค่าเริ่มต้นตามภาษาของระบบ Windows",
    setting_font_size_title: "ขนาดตัวอักษร",
    setting_font_size_hint: "ปรับขนาดข้อความและความสูงรายการ",
    setting_theme_title: "ธีมหน้าตา",
    setting_theme_hint: "ปรับตามระบบ Windows หรือกำหนดเอง",
    setting_pos_mode_title: "ตำแหน่งหน้าต่าง",
    setting_pos_mode_hint: "ล็อกมุมจอหรือเคลื่อนย้ายอิสระ",
    setting_anchor_title: "มุมที่ล็อกหน้าต่าง",
    setting_anchor_hint: "ตำแหน่งที่ Klip จะเปิดขึ้นบนจอที่เคอร์เซอร์อยู่",
    setting_reset_pos_title: "รีเซ็ตตำแหน่งหน้าต่าง",
    setting_reset_pos_hint: "ดึงหน้าต่างกลับตำแหน่งมาตรฐาน",
    setting_reset_pos_btn: "รีเซ็ตตำแหน่ง",
    setting_taskbar_title: "แสดงไอคอนบน Taskbar & Task Manager",
    setting_taskbar_hint: "ย้าย Klip ขึ้นหมวด Apps ใน Task Manager",

    setting_retention_title: "ระยะเวลาเก็บประวัติอัตโนมัติ",
    setting_retention_hint: "รายการปักหมุดจะไม่ถูกลบ",
    setting_max_history_title: "จำนวนประวัติสูงสุด",
    setting_max_history_hint: "ไม่รวมรายการที่ปักหมุด",
    setting_excluded_title: "แอปที่ยกเว้นการบันทึก",
    setting_excluded_hint: "พิมพ์ชื่อไฟล์ .exe แล้วกด Enter หรือคั่นด้วยจุลภาค",
    setting_excluded_empty: "ยังไม่มีแอปที่ยกเว้น",
    setting_excluded_placeholder: "เช่น KeePass.exe",
    setting_excluded_add: "เพิ่ม",

    setting_clear_title: "ล้างประวัติที่ไม่ได้ปักหมุด",
    setting_clear_hint: "ไม่สามารถเลิกทำได้ รายการที่ปักหมุดจะยังคงอยู่",
    setting_clear_btn: "ล้างทั้งหมด",
    setting_clear_confirm: "กดอีกครั้งเพื่อยืนยัน",
    stats_loading: "กำลังอ่านข้อมูล...",

    lang_system: "ตามระบบ Windows",
    lang_thai: "ไทย",
    lang_english: "English",

    font_small: "เล็ก",
    font_medium: "ปกติ",
    font_large: "ใหญ่",

    theme_system: "ตามระบบ Windows",
    theme_light: "สว่าง (Daylight)",
    theme_dark: "มืด (Carbon)",

    pos_fixed: "ล็อกตำแหน่ง (Fixed)",
    pos_free: "เคลื่อนย้ายอิสระ (Free)",
    pos_cursor: "ใกล้เมาส์ (Cursor)",
    tip_keep_open: "ปักหมุดเปิดหน้าต่างค้าง",
    tip_unpin_window: "ยกเลิกปักหมุดหน้าต่าง",
    tip_pause: "พักการจับคลิปบอร์ด",
    tip_resume: "เปิดการจับคลิปบอร์ดต่อ",
    tip_close: "ปิด (Esc)",
    tip_settings: "ตั้งค่า (Ctrl+,)",
    tip_pin_item: "ปักหมุด (Ctrl+P)",
    tip_unpin_item: "ถอดหมุด (Ctrl+P)",
    tip_more_actions: "ตัวเลือกเพิ่มเติม",

    anchor_bottom_right: "มุมขวาล่าง",
    anchor_top_right: "มุมขวาบน",
    anchor_bottom_left: "มุมซ้ายล่าง",
    anchor_top_left: "มุมซ้ายบน",
    anchor_center: "กลางจอ",

    retention_24h: "24 ชั่วโมง",
    retention_7d: "7 วัน",
    retention_30d: "30 วัน",
    retention_never: "ไม่หมดอายุ",

    toast_copied: "คัดลอกลงคลิปบอร์ดแล้ว",
    toast_copy_failed: "คัดลอกไม่สำเร็จ",
    toast_item_not_found: "ไม่พบรายการ",
    toast_pinned: "ปักหมุดแล้ว",
    toast_unpinned: "ถอดหมุดแล้ว",
    toast_pin_failed: "ปักหมุดไม่สำเร็จ",
    toast_delete_failed: "ลบไม่สำเร็จ",
    toast_restored: "คืนค่ารายการแล้ว",
    toast_restore_failed: "คืนค่าไม่สำเร็จ",
    toast_paused: "พักการจับคลิปบอร์ดแล้ว",
    toast_resumed: "เปิดการจับคลิปบอร์ดแล้ว",
    toast_reset_pos: "รีเซ็ตตำแหน่งหน้าต่างแล้ว",
    toast_clear_failed: "ล้างประวัติไม่สำเร็จ",
    toast_settings_saved: "บันทึกการตั้งค่าแล้ว",
    toast_uipi_blocked: "แอปสิทธิ์แอดมินบล็อกการวาง — ยังไม่ขยับลำดับ",
    toast_paste_failed: "วางไม่สำเร็จ — คัดลอกลงคลิปบอร์ดแล้ว กรุณากด Ctrl+V เอง",
    badge_pasted: "วางแล้ว",
    badge_next: "ถัดไป",
    session_reset_btn: "ล้างสถานะ",

    tray_open: "เปิด Klip (Win+V / Alt+V)",
    tray_settings: "ตั้งค่า...",
    tray_pause: "พักการจับคลิปบอร์ดชั่วคราว",
    tray_resume: "เปิดการจับคลิปบอร์ดต่อ",
    tray_quit: "ออกจาก Klip",

    update_downloading: "กำลังอัปเดต...",
    update_check_btn: "เช็กอัปเดต",
    update_checking: "กำลังเช็ก...",
    update_up_to_date: "เป็นเวอร์ชันล่าสุดแล้ว",
    update_failed_prefix: "อัปเดตไม่สำเร็จ",
};

pub const EN: Strings = Strings {
    search_placeholder: "Search clipboard... (Ctrl+F)",
    filter_all: "All",
    filter_pinned: "Pinned",
    filter_text: "Text",
    filter_image: "Images",
    filter_more: "More",
    filter_type_all: "All types",
    chip_keep_open: "Keep open",
    chip_paused: "Paused",
    kind_code: "Code",
    kind_link: "Links",
    kind_color: "Colors",
    kind_file: "Files",

    paused_banner: "Clipboard capture paused",
    resume_capture_btn: "Resume",
    undo_deleted: "Item deleted",
    undo_btn: "Undo (Ctrl+Z)",

    load_error_title: "Failed to load history",
    empty_pinned_title: "No pinned items yet",
    empty_pinned_desc: "Hover an item and click the pin icon to keep it handy",
    empty_search_title: "No matching items",
    empty_search_desc: "Try a different query or switch filters",
    empty_clear_search_btn: "Clear search",
    empty_history_title: "Clipboard history is empty",
    empty_history_desc: "Press Ctrl+C in any app and items will appear here",

    footer_paused: "Capture paused",
    footer_shortcuts: "Click Paste · Right-click Menu · Space Preview",
    footer_shift_plain: "Plain Text · Click or Enter to paste without formatting",
    footer_ctrl_quick: "Press 1–9 to paste · Ctrl+F Search · Ctrl+P Pin",

    menu_quicklook: "Quick Look",
    menu_paste_now: "Paste Now",
    menu_paste_plain: "Paste as Plain Text",
    menu_copy_only: "Copy to Clipboard Only",
    menu_format_json: "Format JSON & Paste",
    menu_strip_utm: "Strip UTM Params & Paste",
    menu_pin: "Pin This Item",
    menu_unpin: "Unpin This Item",
    menu_unmark_pasted: "Mark as unpasted",
    menu_settings: "Klip Settings",
    menu_delete: "Delete Item",
    menu_hint_default: "Hover an action for details · Esc to close",
    menu_hint_quicklook: "Inspect full content before pasting",
    menu_hint_paste_rich: "Preserve formatting and send Ctrl+V immediately",
    menu_hint_paste_plain_default: "Strip formatting and paste immediately (default)",
    menu_hint_paste_image: "Copy image and send Ctrl+V immediately",
    menu_hint_paste_plain: "Strip colors, fonts, and HTML to plain text",
    menu_hint_copy_only: "Load back to clipboard without auto-pasting",
    menu_hint_format_json: "Pretty-print JSON and paste immediately",
    menu_hint_strip_utm: "Remove tracking params (?utm_*) and paste",
    menu_hint_pin: "Keep at top and exclude from auto-expiry",
    menu_hint_unpin: "Unpin and return to normal history queue",
    menu_hint_unmark_pasted: "Clear pasted checkmark for this item",
    menu_hint_delete: "Remove from history (press Ctrl+Z to undo)",

    quicklook_loading_image: "Loading image...",
    quicklook_paste_now: "Paste",
    quicklook_plain: "Plain",
    quicklook_copy: "Copy",
    quicklook_json: "JSON",
    quicklook_strip_utm: "Clean UTM",
    quicklook_nav_hint: "↑↓ Switch item · Space or Esc to close",

    settings_back: "← Back",
    settings_title: "Klip Settings",
    settings_cancel: "Cancel",
    settings_save: "Save Settings",
    settings_group_general: "General",
    settings_group_appearance: "Appearance & Window",
    settings_group_privacy: "History & Privacy",
    settings_group_data: "Data Management",
    settings_tab_general: "General",
    settings_tab_appearance: "Display",
    settings_tab_privacy: "Privacy",
    settings_tab_data: "Data",

    setting_pause_title: "Pause clipboard capture",
    setting_pause_hint: "Temporarily stop recording without closing Klip",
    setting_autostart_title: "Launch at Windows startup",
    setting_autostart_hint: "Start silently in the System Tray",
    setting_win_v_title: "Replace Windows Win+V shortcut",
    setting_win_v_hint: "Alt+V remains available as a fallback",
    setting_plain_default_title: "Paste as plain text by default",
    setting_plain_default_hint: "Automatically strip formatting and colors",
    setting_keep_open_after_paste_title: "Keep window open after paste",
    setting_keep_open_after_paste_hint: "Do not auto-hide Klip after pasting (press Esc or click outside to close)",

    setting_language_title: "Language",
    setting_language_hint: "Follows Windows display language by default",
    setting_font_size_title: "Font size",
    setting_font_size_hint: "Scales UI text and list row height",
    setting_theme_title: "Theme",
    setting_theme_hint: "Follow Windows theme or choose manually",
    setting_pos_mode_title: "Window placement",
    setting_pos_mode_hint: "Pin to screen corner or move freely",
    setting_anchor_title: "Pinned corner",
    setting_anchor_hint: "Where Klip opens on the active monitor",
    setting_reset_pos_title: "Reset window position",
    setting_reset_pos_hint: "Restore window to default position",
    setting_reset_pos_btn: "Reset Position",
    setting_taskbar_title: "Show on Taskbar & Task Manager",
    setting_taskbar_hint: "Promote Klip into Apps in Task Manager",

    setting_retention_title: "Auto-expire history",
    setting_retention_hint: "Pinned items are never deleted",
    setting_max_history_title: "Max history items",
    setting_max_history_hint: "Excludes pinned items",
    setting_excluded_title: "Excluded apps",
    setting_excluded_hint: "Type .exe filename and press Enter or comma",
    setting_excluded_empty: "No excluded apps",
    setting_excluded_placeholder: "e.g. KeePass.exe",
    setting_excluded_add: "Add",

    setting_clear_title: "Clear unpinned history",
    setting_clear_hint: "Cannot be undone. Pinned items will stay.",
    setting_clear_btn: "Clear All",
    setting_clear_confirm: "Click again to confirm",
    stats_loading: "Loading stats...",

    lang_system: "System Default",
    lang_thai: "ไทย",
    lang_english: "English",

    font_small: "Small",
    font_medium: "Medium",
    font_large: "Large",

    theme_system: "System Default",
    theme_light: "Light (Daylight)",
    theme_dark: "Dark (Carbon)",

    pos_fixed: "Fixed Corner",
    pos_free: "Free Move",
    pos_cursor: "Near Cursor",
    tip_keep_open: "Pin window open",
    tip_unpin_window: "Unpin window",
    tip_pause: "Pause capture",
    tip_resume: "Resume capture",
    tip_close: "Close (Esc)",
    tip_settings: "Settings (Ctrl+,)",
    tip_pin_item: "Pin (Ctrl+P)",
    tip_unpin_item: "Unpin (Ctrl+P)",
    tip_more_actions: "More actions",

    anchor_bottom_right: "Bottom Right",
    anchor_top_right: "Top Right",
    anchor_bottom_left: "Bottom Left",
    anchor_top_left: "Top Left",
    anchor_center: "Center",

    retention_24h: "24 hours",
    retention_7d: "7 days",
    retention_30d: "30 days",
    retention_never: "Never",

    toast_copied: "Copied to clipboard",
    toast_copy_failed: "Copy failed",
    toast_item_not_found: "Item not found",
    toast_pinned: "Pinned",
    toast_unpinned: "Unpinned",
    toast_pin_failed: "Pin failed",
    toast_delete_failed: "Delete failed",
    toast_restored: "Item restored",
    toast_restore_failed: "Restore failed",
    toast_paused: "Clipboard capture paused",
    toast_resumed: "Clipboard capture resumed",
    toast_reset_pos: "Window position reset",
    toast_clear_failed: "Clear history failed",
    toast_settings_saved: "Settings saved",
    toast_uipi_blocked: "Paste blocked by admin app — item kept in queue",
    toast_paste_failed: "Auto-paste failed — copied to clipboard, press Ctrl+V",
    badge_pasted: "Pasted",
    badge_next: "Next",
    session_reset_btn: "Reset",

    tray_open: "Open Klip (Win+V / Alt+V)",
    tray_settings: "Settings...",
    tray_pause: "Pause Clipboard Capture",
    tray_resume: "Resume Clipboard Capture",
    tray_quit: "Quit Klip",

    update_downloading: "Updating...",
    update_check_btn: "Check updates",
    update_checking: "Checking...",
    update_up_to_date: "You're up to date",
    update_failed_prefix: "Update failed",
};

pub fn context_menu_paste_hint(
    lang: Lang,
    kind: ClipKind,
    paste_as_plain_default: bool,
) -> &'static str {
    let s = lang.strings();
    if kind == ClipKind::Image {
        s.menu_hint_paste_image
    } else if paste_as_plain_default {
        s.menu_hint_paste_plain_default
    } else {
        s.menu_hint_paste_rich
    }
}

pub fn format_clip_count(lang: Lang, count: usize, search_ms: f64) -> String {
    match lang {
        Lang::Th => format!("{count} รายการ · {search_ms:.1}ms"),
        Lang::En => {
            let noun = if count == 1 { "item" } else { "items" };
            format!("{count} {noun} · {search_ms:.1}ms")
        }
    }
}

pub fn format_cleared_toast(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Th => format!("ล้างประวัติแล้ว {n} รายการ"),
        Lang::En => {
            let noun = if n == 1 { "item" } else { "items" };
            format!("Cleared {n} {noun}")
        }
    }
}

pub fn format_image_title(lang: Lang, w: u32, h: u32) -> String {
    match lang {
        Lang::Th => format!("รูปภาพ {w} × {h}"),
        Lang::En => format!("Image {w} × {h}"),
    }
}

pub fn format_stats_summary(
    lang: Lang,
    total: usize,
    pinned: usize,
    blob_str: &str,
    ram_mb: Option<f64>,
) -> String {
    match (lang, ram_mb) {
        (Lang::Th, Some(mb)) => {
            format!("{total} รายการ (ปักหมุด {pinned}) · รูป {blob_str} · RAM {mb:.1} MB")
        }
        (Lang::Th, None) => format!("{total} รายการ (ปักหมุด {pinned}) · รูป {blob_str}"),
        (Lang::En, Some(mb)) => {
            let noun = if total == 1 { "item" } else { "items" };
            format!("{total} {noun} ({pinned} pinned) · Images {blob_str} · RAM {mb:.1} MB")
        }
        (Lang::En, None) => {
            let noun = if total == 1 { "item" } else { "items" };
            format!("{total} {noun} ({pinned} pinned) · Images {blob_str}")
        }
    }
}

pub fn format_pasted_session(lang: Lang, count: usize) -> String {
    match lang {
        Lang::Th => format!("วางแล้ว {count} รายการ"),
        Lang::En => format!("{count} pasted"),
    }
}

pub fn format_relative_time(lang: Lang, ts_ms: i64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let diff_s = ((now - ts_ms).max(0)) / 1000;
    match lang {
        Lang::Th => {
            if diff_s < 10 {
                "เมื่อสักครู่".to_string()
            } else if diff_s < 60 {
                format!("{diff_s} วินาที")
            } else if diff_s < 3600 {
                format!("{} นาที", diff_s / 60)
            } else if diff_s < 86400 {
                format!("{} ชม.", diff_s / 3600)
            } else {
                format!("{} วัน", diff_s / 86400)
            }
        }
        Lang::En => {
            if diff_s < 10 {
                "just now".to_string()
            } else if diff_s < 60 {
                format!("{diff_s}s ago")
            } else if diff_s < 3600 {
                format!("{}m ago", diff_s / 60)
            } else if diff_s < 86400 {
                format!("{}h ago", diff_s / 3600)
            } else {
                format!("{}d ago", diff_s / 86400)
            }
        }
    }
}
