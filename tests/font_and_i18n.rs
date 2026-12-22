use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Weight};
use klip_lib::i18n::{
    format_cleared_toast, format_clip_count, format_image_title, resolve_lang,
    resolve_locale_from_tags, system_preferred_ui_language_tags, Lang,
};
use klip_lib::model::AppSettings;
use klip_lib::ui::{
    truncate_single_line, FontSizeChoice, TypeScale, ROW_TITLE_MAX_PX, UI_FONT_BOLD_BYTES,
    UI_FONT_FAMILY, UI_FONT_REGULAR_BYTES,
};

fn create_klip_font_system() -> FontSystem {
    let mut font_system = FontSystem::new();
    font_system
        .db_mut()
        .load_font_data(UI_FONT_REGULAR_BYTES.to_vec());
    font_system
        .db_mut()
        .load_font_data(UI_FONT_BOLD_BYTES.to_vec());
    font_system
}

fn measure_text_width(
    font_system: &mut FontSystem,
    text: &str,
    size: f32,
    line_height: f32,
    weight: Weight,
) -> (f32, Vec<String>, usize) {
    let mut buffer = Buffer::new(font_system, Metrics::new(size, size * line_height));
    buffer.set_size(font_system, Some(600.0), Some(100.0));
    let attrs = Attrs::new()
        .family(Family::Name(UI_FONT_FAMILY))
        .weight(weight);
    buffer.set_text(font_system, text, attrs, Shaping::Advanced);
    buffer.shape_until_scroll(font_system, false);

    let mut max_w = 0.0_f32;
    let mut families = Vec::new();
    let mut notdef = 0usize;
    for run in buffer.layout_runs() {
        max_w = max_w.max(run.line_w);
        for g in run.glyphs.iter() {
            if g.glyph_id == 0 {
                notdef += 1;
            }
            if let Some(face) = font_system.db().face(g.font_id) {
                if let Some((fam, _)) = face.families.first() {
                    if !families.contains(fam) {
                        families.push(fam.clone());
                    }
                }
            }
        }
    }
    (max_w, families, notdef)
}

#[test]
fn thai_bold_and_normal_resolve_to_consistent_non_angsana_fallback() {
    let mut font_system = create_klip_font_system();
    for label in ["ทั้งหมด", "ปักหมุด", "ข้อความ", "รูปภาพ", "อื่นๆ", "ปี้", "น้ำแข็ง", "ผู้หญิง"] {
        let (w_norm, fam_norm, notdef_norm) =
            measure_text_width(&mut font_system, label, 12.8, 1.32, Weight::NORMAL);
        let (w_bold, fam_bold, notdef_bold) =
            measure_text_width(&mut font_system, label, 12.8, 1.32, Weight::BOLD);

        assert_eq!(notdef_norm, 0, "notdef in Normal for {label}");
        assert_eq!(notdef_bold, 0, "notdef in Bold for {label}");
        assert_eq!(
            fam_norm,
            vec![UI_FONT_FAMILY.to_string()],
            "Normal Thai should resolve directly to embedded {UI_FONT_FAMILY} for {label}"
        );
        assert_eq!(
            fam_bold,
            vec![UI_FONT_FAMILY.to_string()],
            "Bold Thai should resolve directly to embedded {UI_FONT_FAMILY} for {label}"
        );
        assert!(
            w_bold >= w_norm,
            "Selected (Bold) tab '{label}' ({w_bold:.2}px) must not shrink below Normal ({w_norm:.2}px)"
        );
    }
}

#[test]
fn filter_bar_fits_inside_384px_window_across_all_locales_and_font_sizes() {
    let mut font_system = create_klip_font_system();
    // 384px window - 24px outer horizontal padding = 360px for standalone pill chips
    const AVAILABLE_TRACK_PX: f32 = 360.0;

    for lang in [Lang::Th, Lang::En] {
        let s = lang.strings();
        let primary = [s.filter_all, s.filter_pinned, s.filter_text, s.filter_image];
        for choice in FontSizeChoice::ALL {
            let ts = TypeScale::from_choice(*choice);
            let mut total_w = 0.0_f32;
            // Worst-case: all primary pill chips measured at Bold width + 18px button padding ([5, 9])
            for label in primary {
                let (w, _, notdef) =
                    measure_text_width(&mut font_system, label, ts.label, ts.line_height, Weight::BOLD);
                assert_eq!(notdef, 0);
                total_w += w + 18.0;
            }
            // Secondary pick_list placeholder + padding ([5, 9]) + dropdown chevron (~18px)
            let (more_w, _, notdef) = measure_text_width(
                &mut font_system,
                s.filter_more,
                ts.label,
                ts.line_height,
                Weight::NORMAL,
            );
            assert_eq!(notdef, 0);
            total_w += more_w + 18.0 + 18.0;
            // 4 gaps * 5px spacing
            total_w += 20.0;

            assert!(
                total_w <= AVAILABLE_TRACK_PX,
                "Filter bar overflow for {lang:?} / {choice:?}: {total_w:.1}px > {AVAILABLE_TRACK_PX:.1}px"
            );
        }
    }
}

#[test]
fn expandable_icon_filter_dock_fits_inside_384px_for_all_8_categories() {
    let mut font_system = create_klip_font_system();
    // 384px window - 24px outer horizontal padding = 360px
    const AVAILABLE_TRACK_PX: f32 = 360.0;
    // 7 inactive icon buttons (28px each) + 7 gaps (4px each) = 224px
    const INACTIVE_AND_GAPS_PX: f32 = 7.0 * 28.0 + 7.0 * 4.0;

    for lang in [Lang::Th, Lang::En] {
        let s = lang.strings();
        let labels = [
            s.filter_all,
            s.filter_pinned,
            s.filter_text,
            s.filter_image,
            s.kind_code,
            s.kind_link,
            s.kind_color,
            s.kind_file,
        ];
        for choice in FontSizeChoice::ALL {
            let ts = TypeScale::from_choice(*choice);
            for label in labels {
                let (text_w, _, notdef) = measure_text_width(
                    &mut font_system,
                    label,
                    ts.caption,
                    ts.line_height,
                    Weight::BOLD,
                );
                assert_eq!(notdef, 0, "notdef glyph in filter dock label '{label}'");
                // Active pill = 18px horizontal padding + 13px icon + 5px spacing + text_w
                let active_pill_w = 18.0 + 13.0 + 5.0 + text_w;
                let total_w = INACTIVE_AND_GAPS_PX + active_pill_w;
                assert!(
                    total_w <= AVAILABLE_TRACK_PX,
                    "Expandable icon dock overflow for {lang:?}/{choice:?} '{label}': {total_w:.1}px > {AVAILABLE_TRACK_PX:.1}px"
                );
            }
        }
    }
}

#[test]
fn rfc4647_locale_lookup_and_system_language_resolution() {
    assert_eq!(resolve_locale_from_tags(&["th-TH", "en-US"]), Lang::Th);
    assert_eq!(resolve_locale_from_tags(&["en-US", "th-TH"]), Lang::En);
    assert_eq!(resolve_locale_from_tags(&["th"]), Lang::Th);
    assert_eq!(resolve_locale_from_tags(&["th_TH"]), Lang::Th);
    assert_eq!(resolve_locale_from_tags(&["en-GB"]), Lang::En);
    assert_eq!(resolve_locale_from_tags(&["ja-JP", "th-TH"]), Lang::Th);
    assert_eq!(resolve_locale_from_tags(&["ja-JP", "fr-FR"]), Lang::En);
    assert_eq!(resolve_locale_from_tags::<&str>(&[]), Lang::En);

    assert_eq!(resolve_lang("th"), Lang::Th);
    assert_eq!(resolve_lang("en"), Lang::En);
    // Smoke-check Win32 GetUserPreferredUILanguages wrapper
    let tags = system_preferred_ui_language_tags();
    assert!(!tags.is_empty(), "Expected Windows to report at least one preferred UI language");
}

#[test]
fn pluralization_and_legacy_settings_compatibility() {
    assert_eq!(format_clip_count(Lang::En, 1, 0.4), "1 item · 0.4ms");
    assert_eq!(format_clip_count(Lang::En, 3, 1.2), "3 items · 1.2ms");
    assert_eq!(format_clip_count(Lang::Th, 3, 1.2), "3 รายการ · 1.2ms");

    assert_eq!(format_cleared_toast(Lang::En, 1), "Cleared 1 item");
    assert_eq!(format_cleared_toast(Lang::En, 4), "Cleared 4 items");
    assert_eq!(format_cleared_toast(Lang::Th, 4), "ล้างประวัติแล้ว 4 รายการ");

    assert_eq!(format_image_title(Lang::Th, 800, 600), "รูปภาพ 800 × 600");
    assert_eq!(format_image_title(Lang::En, 800, 600), "Image 800 × 600");

    // Legacy v2.0 settings.json without fontSize or language must deserialize with defaults
    let legacy_json = r#"{
        "interceptWinV": true,
        "fallbackHotkey": "Alt+V",
        "maxHistoryItems": 5000,
        "paused": false,
        "excludedApps": ["KeePass.exe"],
        "theme": "system",
        "pasteAsPlainDefault": false
    }"#;
    let parsed: AppSettings = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(parsed.font_size, "medium");
    assert_eq!(parsed.language, "system");
}

#[test]
fn single_line_clip_titles_fit_inside_row_budget_with_cosmic_text_shaping() {
    let mut font_system = create_klip_font_system();
    let samples = [
        (
            "| ถ้าได้ promt จาก sharpen แล้วให้ลงมือทำเลย และถ้ามีตัวเลือกให้ทำ ให้เอาตัวเลือกที่แนะนำ",
            false,
        ),
        (
            "Instant Win+V Overlay (Zero Focus Steal): Uses a native WS_EX_NOACTIVATE window",
            false,
        ),
        ("https://github.com/Chanakun22/klip/actions/workflows/release.yml", false),
        ("WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW", false),
        ("ก็พี่ผู้หญิงที่นั่งอยู่ตรงนั้นกำลังพิมพ์ข้อความภาษาไทยยาวมากๆๆๆ", false),
        ("const config = { mode: 'strict', retries: 3, timeoutMs: 5000 };", true),
    ];

    for choice in FontSizeChoice::ALL {
        let ts = TypeScale::from_choice(*choice);
        for (raw, mono) in samples {
            let size = if mono { ts.code } else { ts.body };
            let truncated = truncate_single_line(raw, ROW_TITLE_MAX_PX, size, mono);
            let mut buffer = Buffer::new(&mut font_system, Metrics::new(size, size * ts.line_height));
            buffer.set_size(&mut font_system, Some(800.0), Some(100.0));
            let family = if mono {
                Family::Name("Cascadia Mono")
            } else {
                Family::Name(UI_FONT_FAMILY)
            };
            buffer.set_text(
                &mut font_system,
                &truncated,
                Attrs::new().family(family).weight(Weight::NORMAL),
                Shaping::Advanced,
            );
            buffer.shape_until_scroll(&mut font_system, false);

            let shaped_w = buffer
                .layout_runs()
                .map(|r| r.line_w)
                .fold(0.0_f32, f32::max);
            assert!(
                shaped_w <= ROW_TITLE_MAX_PX + 2.0,
                "Overflow for {choice:?} (mono={mono}): '{truncated}' shaped={shaped_w:.1}px > {ROW_TITLE_MAX_PX:.1}px"
            );
        }
    }
}
