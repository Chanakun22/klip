use crate::model::ClipKind;
use iced::widget::{button, container, pick_list, scrollable, text_input, toggler};
use iced::{Background, Border, Color, Shadow, Theme};
use windows::core::w;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
};

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub shell_bg: Color,
    pub sheet_bg: Color,
    pub section_bg: Color,
    pub input_bg: Color,
    pub card_bg: Color,
    pub card_border: Color,
    pub pill_bg: Color,
    pub elevated: Color,
    pub hover: Color,
    pub selected: Color,
    pub selected_border: Color,
    pub active_pill: Color,
    pub active_pill_bg: Color,
    pub border_hairline: Color,
    pub border_outer: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_soft: Color,
    pub accent_text: Color,
    pub danger: Color,
    pub danger_soft: Color,
    pub amber: Color,
    pub amber_soft: Color,
    pub success: Color,
    pub success_soft: Color,
    pub code_bg: Color,
    pub scrim: Color,
}

impl Palette {
    pub fn light() -> Self {
        Self {
            dark: false,
            shell_bg: Color::from_rgba8(245, 247, 251, 0.99),
            sheet_bg: Color::from_rgba8(255, 255, 255, 0.99),
            section_bg: Color::from_rgba8(255, 255, 255, 0.92),
            input_bg: Color::from_rgba8(234, 238, 245, 0.98),
            card_bg: Color::from_rgba8(248, 250, 254, 0.96),
            card_border: Color::from_rgba8(15, 23, 42, 0.065),
            pill_bg: Color::from_rgba8(15, 23, 42, 0.045),
            elevated: Color::from_rgba8(15, 23, 42, 0.05),
            hover: Color::from_rgba8(29, 100, 216, 0.075),
            selected: Color::from_rgba8(29, 100, 216, 0.085),
            selected_border: Color::from_rgba8(29, 100, 216, 0.90),
            active_pill: Color::from_rgba8(15, 23, 42, 0.10),
            active_pill_bg: Color::from_rgba8(255, 255, 255, 0.98),
            border_hairline: Color::from_rgba8(15, 23, 42, 0.085),
            border_outer: Color::from_rgba8(15, 23, 42, 0.17),
            text_primary: Color::from_rgb8(18, 24, 38),
            text_secondary: Color::from_rgba8(18, 24, 38, 0.76),
            text_muted: Color::from_rgba8(18, 24, 38, 0.64),
            accent: Color::from_rgb8(29, 100, 216),
            accent_hover: Color::from_rgb8(23, 82, 188),
            accent_soft: Color::from_rgba8(29, 100, 216, 0.16),
            accent_text: Color::from_rgb8(23, 82, 188),
            danger: Color::from_rgb8(210, 24, 36),
            danger_soft: Color::from_rgba8(210, 24, 36, 0.11),
            amber: Color::from_rgb8(180, 92, 0),
            amber_soft: Color::from_rgba8(245, 158, 11, 0.14),
            success: Color::from_rgb8(17, 105, 50),
            success_soft: Color::from_rgba8(22, 163, 74, 0.13),
            code_bg: Color::from_rgba8(15, 23, 42, 0.05),
            scrim: Color::from_rgba8(15, 23, 42, 0.34),
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            shell_bg: Color::from_rgba8(23, 27, 35, 0.98),
            sheet_bg: Color::from_rgba8(31, 37, 48, 0.99),
            section_bg: Color::from_rgba8(255, 255, 255, 0.04),
            input_bg: Color::from_rgba8(16, 19, 25, 0.98),
            card_bg: Color::from_rgba8(255, 255, 255, 0.052),
            card_border: Color::from_rgba8(255, 255, 255, 0.075),
            pill_bg: Color::from_rgba8(255, 255, 255, 0.055),
            elevated: Color::from_rgba8(255, 255, 255, 0.065),
            hover: Color::from_rgba8(255, 255, 255, 0.095),
            selected: Color::from_rgba8(59, 130, 246, 0.14),
            selected_border: Color::from_rgba8(96, 165, 250, 0.88),
            active_pill: Color::from_rgba8(255, 255, 255, 0.14),
            active_pill_bg: Color::from_rgba8(255, 255, 255, 0.15),
            border_hairline: Color::from_rgba8(255, 255, 255, 0.085),
            border_outer: Color::from_rgba8(255, 255, 255, 0.18),
            text_primary: Color::from_rgb8(244, 247, 252),
            text_secondary: Color::from_rgba8(244, 247, 252, 0.83),
            text_muted: Color::from_rgba8(244, 247, 252, 0.72),
            accent: Color::from_rgb8(29, 100, 216),
            accent_hover: Color::from_rgb8(42, 118, 236),
            accent_soft: Color::from_rgba8(59, 130, 246, 0.24),
            accent_text: Color::from_rgb8(130, 188, 255),
            danger: Color::from_rgb8(255, 102, 94),
            danger_soft: Color::from_rgba8(255, 82, 74, 0.16),
            amber: Color::from_rgb8(251, 191, 36),
            amber_soft: Color::from_rgba8(251, 191, 36, 0.15),
            success: Color::from_rgb8(74, 222, 128),
            success_soft: Color::from_rgba8(34, 197, 94, 0.16),
            code_bg: Color::from_rgba8(0, 0, 0, 0.34),
            scrim: Color::from_rgba8(0, 0, 0, 0.56),
        }
    }

    pub fn for_theme(theme: &str) -> Self {
        if resolve_is_dark(theme) {
            Self::dark()
        } else {
            Self::light()
        }
    }
}

pub fn is_windows_dark_mode() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey, 0, KEY_QUERY_VALUE, &mut hkey).is_err() {
            return true;
        }
        let mut val: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        let ok = RegQueryValueExW(
            hkey,
            w!("AppsUseLightTheme"),
            None,
            None,
            Some((&mut val as *mut u32).cast()),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if ok {
            val == 0
        } else {
            true
        }
    }
}

pub fn resolve_is_dark(theme: &str) -> bool {
    match theme {
        "light" => false,
        "dark" => true,
        _ => is_windows_dark_mode(),
    }
}

pub fn shell_style(p: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(p.shell_bg)),
        border: Border {
            color: p.border_outer,
            width: 1.0,
            radius: 12.0.into(),
        },
        text_color: Some(p.text_primary),
        shadow: Shadow::default(),
    }
}

pub fn sheet_style(p: Palette) -> impl Fn(&Theme) -> container::Style {
    // IMPORTANT: Keep `shadow: Shadow::default()` (alpha = 0).
    // In iced_tiny_skia 0.13.0 (`engine.rs:145`), `draw_quad` paints blurred shadows via
    // `pixels.draw_pixmap(..., None)` WITHOUT `clip_mask`, causing partial-damage frames
    // (hover, scrollbar drag, cursor blink) to stack translucent black over the whole sheet
    // until the entire modal turns solid black.
    move |_| container::Style {
        background: Some(Background::Color(p.sheet_bg)),
        border: Border {
            color: p.border_outer,
            width: 1.0,
            radius: 11.0.into(),
        },
        text_color: Some(p.text_primary),
        shadow: Shadow::default(),
    }
}

pub fn search_box_style(p: Palette, focused: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(p.input_bg)),
        border: Border {
            color: if focused {
                p.selected_border
            } else {
                p.border_hairline
            },
            width: 1.0,
            radius: 10.0.into(),
        },
        text_color: Some(p.text_primary),
        shadow: Shadow::default(),
    }
}

pub fn clip_card_style(
    p: Palette,
    selected: bool,
    committed: bool,
) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let (bg, border_color, border_width) = if committed {
            (p.success_soft, p.success, 1.0)
        } else if selected {
            (p.selected, p.selected_border, 1.0)
        } else {
            (Color::TRANSPARENT, Color::TRANSPARENT, 0.0)
        };
        container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                color: border_color,
                width: border_width,
                radius: 8.0.into(),
            },
            text_color: Some(p.text_primary),
            shadow: Shadow::default(),
        }
    }
}

pub fn search_input_style(p: Palette) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, _| text_input::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border::default(),
        icon: p.text_muted,
        placeholder: p.text_muted,
        value: p.text_primary,
        selection: p.accent_soft,
    }
}

pub fn field_input_style(p: Palette) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| {
        let border_col = match status {
            text_input::Status::Focused => p.accent,
            _ => p.border_hairline,
        };
        text_input::Style {
            background: Background::Color(p.elevated),
            border: Border {
                color: border_col,
                width: 1.0,
                radius: 7.0.into(),
            },
            icon: p.text_muted,
            placeholder: p.text_muted,
            value: p.text_primary,
            selection: p.accent_soft,
        }
    }
}

pub fn icon_btn_style(
    p: Palette,
    active: bool,
    danger: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        if matches!(status, button::Status::Disabled) {
            return button::Style {
                background: Some(Background::Color(Color::TRANSPARENT)),
                text_color: p.text_muted,
                border: Border {
                    radius: 7.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            };
        }
        let bg = if danger && matches!(status, button::Status::Hovered | button::Status::Pressed) {
            p.danger_soft
        } else if active {
            p.accent_soft
        } else if matches!(status, button::Status::Hovered) {
            p.hover
        } else if matches!(status, button::Status::Pressed) {
            p.active_pill
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active { p.accent_text } else { p.text_secondary },
            border: Border {
                radius: 7.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    }
}

pub fn segmented_track_style(p: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(p.elevated)),
        border: Border {
            color: p.border_hairline,
            width: 1.0,
            radius: 9.0.into(),
        },
        text_color: Some(p.text_primary),
        shadow: Shadow::default(),
    }
}

pub fn grouped_section_style(p: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(p.section_bg)),
        border: Border {
            color: p.border_hairline,
            width: 1.0,
            radius: 10.0.into(),
        },
        text_color: Some(p.text_primary),
        shadow: Shadow::default(),
    }
}

pub fn token_pill_style(p: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(p.elevated)),
        border: Border {
            color: p.border_hairline,
            width: 1.0,
            radius: 6.0.into(),
        },
        text_color: Some(p.text_primary),
        shadow: Shadow::default(),
    }
}

pub fn token_remove_btn_style(p: Palette) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if hovered {
                p.danger_soft
            } else {
                Color::TRANSPARENT
            })),
            text_color: if hovered { p.danger } else { p.text_muted },
            border: Border {
                radius: 4.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    }
}

pub fn status_bar_style(p: Palette, is_undo: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(if is_undo {
            p.sheet_bg
        } else {
            p.elevated
        })),
        border: Border {
            color: if is_undo {
                p.border_outer
            } else {
                p.border_hairline
            },
            width: if is_undo { 1.0 } else { 0.0 },
            radius: 8.0.into(),
        },
        text_color: Some(p.text_primary),
        shadow: Shadow::default(),
    }
}

pub fn filter_tab_style(
    p: Palette,
    selected: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if selected {
            if matches!(status, button::Status::Hovered) {
                p.accent_hover
            } else {
                p.accent
            }
        } else if matches!(status, button::Status::Hovered) {
            p.hover
        } else {
            p.pill_bg
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if selected {
                Color::WHITE
            } else {
                p.text_secondary
            },
            border: Border {
                color: if selected {
                    Color::TRANSPARENT
                } else {
                    p.border_hairline
                },
                width: if selected { 0.0 } else { 1.0 },
                radius: 8.0.into(),
            },
            shadow: Shadow::default(),
        }
    }
}

pub fn pause_pill_btn_style(
    p: Palette,
    paused: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if paused {
            p.amber_soft
        } else if matches!(status, button::Status::Pressed) {
            p.active_pill
        } else if matches!(status, button::Status::Hovered) {
            p.hover
        } else {
            p.pill_bg
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if paused { p.amber } else { p.text_secondary },
            border: Border {
                color: if paused { p.amber } else { p.border_hairline },
                width: 1.0,
                radius: 8.0.into(),
            },
            shadow: Shadow::default(),
        }
    }
}

pub fn dock_bar_style(p: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(p.sheet_bg)),
        border: Border::default(),
        text_color: Some(p.text_primary),
        shadow: Shadow::default(),
    }
}

pub fn keycap_badge_style(p: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(p.pill_bg)),
        border: Border {
            color: p.border_hairline,
            width: 1.0,
            radius: 5.0.into(),
        },
        text_color: Some(p.text_muted),
        shadow: Shadow::default(),
    }
}

pub fn tooltip_style(p: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(p.sheet_bg)),
        border: Border {
            color: p.border_outer,
            width: 1.0,
            radius: 6.0.into(),
        },
        text_color: Some(p.text_primary),
        shadow: Shadow::default(),
    }
}

pub fn nav_tab_btn_style(
    p: Palette,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match status {
            button::Status::Pressed => p.active_pill,
            button::Status::Hovered => {
                if active {
                    p.active_pill_bg
                } else {
                    p.hover
                }
            }
            _ => {
                if active {
                    p.active_pill_bg
                } else {
                    Color::TRANSPARENT
                }
            }
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active {
                p.accent_text
            } else {
                p.text_secondary
            },
            border: Border {
                radius: 6.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    }
}

pub fn kind_tile_colors(p: Palette, kind: ClipKind) -> (Color, Color) {
    if p.dark {
        match kind {
            ClipKind::Code => (
                Color::from_rgba8(167, 139, 250, 0.16),
                Color::from_rgb8(196, 181, 253),
            ),
            ClipKind::Link => (
                Color::from_rgba8(59, 130, 246, 0.18),
                Color::from_rgb8(125, 185, 255),
            ),
            ClipKind::File => (
                Color::from_rgba8(251, 191, 36, 0.16),
                Color::from_rgb8(252, 211, 77),
            ),
            ClipKind::Image => (
                Color::from_rgba8(52, 211, 153, 0.16),
                Color::from_rgb8(110, 231, 183),
            ),
            _ => (
                Color::from_rgba8(59, 130, 246, 0.18),
                Color::from_rgb8(125, 185, 255),
            ),
        }
    } else {
        match kind {
            ClipKind::Code => (
                Color::from_rgba8(124, 58, 237, 0.11),
                Color::from_rgb8(109, 40, 217),
            ),
            ClipKind::Link => (
                Color::from_rgba8(29, 100, 216, 0.11),
                Color::from_rgb8(29, 100, 216),
            ),
            ClipKind::File => (
                Color::from_rgba8(217, 119, 6, 0.12),
                Color::from_rgb8(180, 83, 9),
            ),
            ClipKind::Image => (
                Color::from_rgba8(5, 150, 105, 0.11),
                Color::from_rgb8(4, 120, 87),
            ),
            _ => (
                Color::from_rgba8(29, 100, 216, 0.11),
                Color::from_rgb8(29, 100, 216),
            ),
        }
    }
}

pub fn menu_item_style(
    p: Palette,
    danger: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let (bg, fg) = if danger {
            if hovered {
                (p.danger_soft, p.danger)
            } else {
                (Color::TRANSPARENT, p.danger)
            }
        } else if hovered {
            (p.selected, p.text_primary)
        } else {
            (Color::TRANSPARENT, p.text_primary)
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                radius: 6.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    }
}

pub fn secondary_filter_pick_style(
    p: Palette,
    active: bool,
) -> impl Fn(&Theme, pick_list::Status) -> pick_list::Style {
    move |_, status| pick_list::Style {
        text_color: if active {
            Color::WHITE
        } else {
            p.text_secondary
        },
        placeholder_color: p.text_secondary,
        handle_color: if active { Color::WHITE } else { p.text_muted },
        background: Background::Color(if active {
            if matches!(status, pick_list::Status::Hovered) {
                p.accent_hover
            } else {
                p.accent
            }
        } else if matches!(status, pick_list::Status::Hovered) {
            p.hover
        } else {
            p.pill_bg
        }),
        border: Border {
            color: if active {
                Color::TRANSPARENT
            } else {
                p.border_hairline
            },
            width: if active { 0.0 } else { 1.0 },
            radius: 14.0.into(),
        },
    }
}

pub fn action_btn_style(
    p: Palette,
    primary: bool,
    danger: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        if matches!(status, button::Status::Disabled) {
            return button::Style {
                background: Some(Background::Color(p.pill_bg)),
                text_color: p.text_muted,
                border: Border {
                    color: p.border_hairline,
                    width: 1.0,
                    radius: 7.0.into(),
                },
                shadow: Shadow::default(),
            };
        }
        let (bg, fg, border_col) = if primary {
            let b = match status {
                button::Status::Hovered => p.accent_hover,
                button::Status::Pressed => p.accent,
                _ => p.accent,
            };
            (b, Color::WHITE, Color::TRANSPARENT)
        } else if danger {
            let (b, fg_col) = match status {
                button::Status::Pressed => (p.danger, Color::WHITE),
                button::Status::Hovered => (p.danger_soft, p.danger),
                _ => (Color::TRANSPARENT, p.danger),
            };
            (b, fg_col, p.danger)
        } else {
            let b = match status {
                button::Status::Pressed => p.active_pill,
                button::Status::Hovered => p.hover,
                _ => p.elevated,
            };
            (b, p.text_primary, p.border_hairline)
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_col,
                width: if primary { 0.0 } else { 1.0 },
                radius: 7.0.into(),
            },
            shadow: Shadow::default(),
        }
    }
}

pub fn apple_toggler_style(p: Palette) -> impl Fn(&Theme, toggler::Status) -> toggler::Style {
    move |_, status| {
        let is_on = matches!(
            status,
            toggler::Status::Active { is_toggled: true }
                | toggler::Status::Hovered { is_toggled: true }
        );
        toggler::Style {
            background: if is_on { p.accent } else { p.active_pill },
            background_border_width: 0.0,
            background_border_color: Color::TRANSPARENT,
            foreground: Color::WHITE,
            foreground_border_width: 0.0,
            foreground_border_color: Color::TRANSPARENT,
        }
    }
}

pub fn pick_list_style(p: Palette) -> impl Fn(&Theme, pick_list::Status) -> pick_list::Style {
    move |_, status| pick_list::Style {
        text_color: p.text_primary,
        placeholder_color: p.text_muted,
        handle_color: p.text_secondary,
        background: Background::Color(if matches!(status, pick_list::Status::Hovered) {
            p.hover
        } else {
            p.elevated
        }),
        border: Border {
            color: p.border_hairline,
            width: 1.0,
            radius: 7.0.into(),
        },
    }
}

pub fn pick_menu_style(p: Palette) -> impl Fn(&Theme) -> iced::overlay::menu::Style {
    move |_| iced::overlay::menu::Style {
        background: Background::Color(p.sheet_bg),
        border: Border {
            color: p.border_outer,
            width: 1.0,
            radius: 8.0.into(),
        },
        text_color: p.text_primary,
        selected_text_color: Color::WHITE,
        selected_background: Background::Color(p.accent),
    }
}

pub fn thin_scrollbar_style(
    p: Palette,
) -> impl Fn(&Theme, scrollable::Status) -> scrollable::Style {
    move |_, status| {
        let scroller_color = match status {
            scrollable::Status::Hovered { .. } | scrollable::Status::Dragged { .. } => {
                p.text_secondary
            }
            _ => Color {
                a: if p.dark { 0.24 } else { 0.22 },
                ..p.text_primary
            },
        };
        let rail = scrollable::Rail {
            background: None,
            border: Border::default(),
            scroller: scrollable::Scroller {
                color: scroller_color,
                border: Border {
                    radius: 3.0.into(),
                    ..Default::default()
                },
            },
        };
        scrollable::Style {
            container: container::Style::default(),
            vertical_rail: rail,
            horizontal_rail: rail,
            gap: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn composite_over(fg: Color, bg: Color) -> Color {
        let a = fg.a.clamp(0.0, 1.0);
        Color {
            r: fg.r * a + bg.r * (1.0 - a),
            g: fg.g * a + bg.g * (1.0 - a),
            b: fg.b * a + bg.b * (1.0 - a),
            a: 1.0,
        }
    }

    fn channel_lum(c: f32) -> f32 {
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    fn relative_luminance(c: Color) -> f32 {
        0.2126 * channel_lum(c.r) + 0.7152 * channel_lum(c.g) + 0.0722 * channel_lum(c.b)
    }

    fn contrast_ratio(fg: Color, bg: Color) -> f32 {
        let solid_fg = composite_over(fg, bg);
        let l1 = relative_luminance(solid_fg);
        let l2 = relative_luminance(bg);
        let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    fn apca_luminance(c: Color) -> f32 {
        0.2126729 * c.r.powf(2.4) + 0.7151522 * c.g.powf(2.4) + 0.0721750 * c.b.powf(2.4)
    }

    fn apca_lc_abs(fg: Color, bg: Color) -> f32 {
        let solid_fg = composite_over(fg, bg);
        let mut txt_y = apca_luminance(solid_fg);
        let mut bg_y = apca_luminance(bg);
        let blk_thrs = 0.022;
        let blk_clmp = 1.414;
        if txt_y <= blk_thrs {
            txt_y += (blk_thrs - txt_y).powf(blk_clmp);
        }
        if bg_y <= blk_thrs {
            bg_y += (blk_thrs - bg_y).powf(blk_clmp);
        }
        if (bg_y - txt_y).abs() < 0.0005 {
            return 0.0;
        }
        if bg_y > txt_y {
            let sapc = (bg_y.powf(0.56) - txt_y.powf(0.57)) * 1.14;
            if sapc < 0.1 {
                0.0
            } else {
                (sapc - 0.027) * 100.0
            }
        } else {
            let sapc = (bg_y.powf(0.65) - txt_y.powf(0.62)) * 1.14;
            if sapc > -0.1 {
                0.0
            } else {
                ((sapc + 0.027) * 100.0).abs()
            }
        }
    }

    #[test]
    fn dark_and_light_palettes_meet_wcag_aa_text_contrast() {
        for (name, p) in [("dark", Palette::dark()), ("light", Palette::light())] {
            let base = Color { a: 1.0, ..p.shell_bg };
            let card_surface = composite_over(p.card_bg, base);
            let selected_bg = composite_over(p.selected, base);
            let committed_bg = composite_over(p.success_soft, base);

            let primary_base = contrast_ratio(p.text_primary, base);
            let primary_card = contrast_ratio(p.text_primary, card_surface);
            let secondary_base = contrast_ratio(p.text_secondary, base);
            let muted_base = contrast_ratio(p.text_muted, base);
            let muted_card = contrast_ratio(p.text_muted, card_surface);
            let muted_sel = contrast_ratio(p.text_muted, selected_bg);
            let accent_base = contrast_ratio(p.accent_text, base);
            let white_on_accent = contrast_ratio(Color::WHITE, p.accent);
            let sel_border_ratio = contrast_ratio(p.selected_border, base);
            let danger_base = contrast_ratio(p.danger, base);
            let amber_base = contrast_ratio(p.amber, base);
            let primary_committed = contrast_ratio(p.text_primary, committed_bg);
            let muted_committed = contrast_ratio(p.text_muted, committed_bg);
            let success_border_ratio = contrast_ratio(p.success, base);

            assert!(
                primary_base >= 7.0,
                "{name}: text_primary contrast {primary_base:.2} < 7.0"
            );
            assert!(
                primary_card >= 7.0,
                "{name}: text_primary on card_bg contrast {primary_card:.2} < 7.0"
            );
            assert!(
                secondary_base >= 4.5,
                "{name}: text_secondary contrast {secondary_base:.2} < 4.5"
            );
            assert!(
                muted_base >= 4.5,
                "{name}: text_muted on shell_bg contrast {muted_base:.2} < 4.5"
            );
            assert!(
                muted_card >= 4.5,
                "{name}: text_muted on card_bg contrast {muted_card:.2} < 4.5"
            );
            assert!(
                muted_sel >= 4.5,
                "{name}: text_muted on selected contrast {muted_sel:.2} < 4.5"
            );
            assert!(
                accent_base >= 4.5,
                "{name}: accent_text contrast {accent_base:.2} < 4.5"
            );
            assert!(
                white_on_accent >= 4.5,
                "{name}: white on solid accent pill contrast {white_on_accent:.2} < 4.5"
            );
            assert!(
                sel_border_ratio >= 3.0,
                "{name}: selected_border WCAG 1.4.11 non-text contrast {sel_border_ratio:.2} < 3.0"
            );
            assert!(
                danger_base >= 4.5,
                "{name}: danger contrast {danger_base:.2} < 4.5"
            );
            assert!(
                amber_base >= 3.0,
                "{name}: amber icon contrast {amber_base:.2} < 3.0"
            );
            assert!(
                primary_committed >= 7.0,
                "{name}: text_primary on success_soft contrast {primary_committed:.2} < 7.0"
            );
            assert!(
                muted_committed >= 4.5,
                "{name}: text_muted on success_soft contrast {muted_committed:.2} < 4.5"
            );
            assert!(
                success_border_ratio >= 3.0,
                "{name}: success border WCAG 1.4.11 non-text contrast {success_border_ratio:.2} < 3.0"
            );
            let muted_apca = apca_lc_abs(p.text_muted, base);
            assert!(
                muted_apca >= 60.0,
                "{name}: text_muted APCA |Lc| {muted_apca:.1} < 60.0"
            );
        }
    }

    #[test]
    fn no_non_zero_shadows_for_tiny_skia_damage_safety() {
        for (name, p, theme) in [
            ("dark", Palette::dark(), Theme::Dark),
            ("light", Palette::light(), Theme::Light),
        ] {
            assert_eq!(
                shell_style(p)(&theme).shadow.color.a,
                0.0,
                "{name}: shell_style must not set non-zero shadow"
            );
            assert_eq!(
                sheet_style(p)(&theme).shadow.color.a,
                0.0,
                "{name}: sheet_style must not set non-zero shadow (iced_tiny_skia unclipped damage bug)"
            );
            assert_eq!(
                search_box_style(p, false)(&theme).shadow.color.a,
                0.0,
                "{name}: search_box_style(false) must not set non-zero shadow"
            );
            assert_eq!(
                search_box_style(p, true)(&theme).shadow.color.a,
                0.0,
                "{name}: search_box_style(true) must not set non-zero shadow"
            );
            assert_ne!(
                search_box_style(p, false)(&theme).border.color,
                search_box_style(p, true)(&theme).border.color,
                "{name}: focused search_box_style must expose a distinct focus-visible border"
            );
            assert_eq!(
                grouped_section_style(p)(&theme).shadow.color.a,
                0.0,
                "{name}: grouped_section_style must not set non-zero shadow"
            );
            assert_eq!(
                token_pill_style(p)(&theme).shadow.color.a,
                0.0,
                "{name}: token_pill_style must not set non-zero shadow"
            );
            for (selected, committed) in [(false, false), (true, false), (false, true), (true, true)] {
                assert_eq!(
                    clip_card_style(p, selected, committed)(&theme).shadow.color.a,
                    0.0,
                    "{name}: clip_card_style({selected}, {committed}) must not set non-zero shadow"
                );
            }
            for status in [
                button::Status::Active,
                button::Status::Hovered,
                button::Status::Pressed,
                button::Status::Disabled,
            ] {
                assert_eq!(
                    filter_tab_style(p, true)(&theme, status).shadow.color.a,
                    0.0,
                    "{name}: filter_tab_style must not set non-zero shadow"
                );
                assert_eq!(
                    action_btn_style(p, true, false)(&theme, status).shadow.color.a,
                    0.0,
                    "{name}: action_btn_style(primary) must not set non-zero shadow"
                );
                assert_eq!(
                    action_btn_style(p, false, true)(&theme, status).shadow.color.a,
                    0.0,
                    "{name}: action_btn_style(danger) must not set non-zero shadow"
                );
                assert_eq!(
                    action_btn_style(p, false, false)(&theme, status).shadow.color.a,
                    0.0,
                    "{name}: action_btn_style(neutral) must not set non-zero shadow"
                );
                assert_eq!(
                    icon_btn_style(p, false, false)(&theme, status).shadow.color.a,
                    0.0,
                    "{name}: icon_btn_style must not set non-zero shadow"
                );
                assert_eq!(
                    token_remove_btn_style(p)(&theme, status).shadow.color.a,
                    0.0,
                    "{name}: token_remove_btn_style must not set non-zero shadow"
                );
                assert_eq!(
                    pause_pill_btn_style(p, false)(&theme, status).shadow.color.a,
                    0.0,
                    "{name}: pause_pill_btn_style must not set non-zero shadow"
                );
            }
            assert_eq!(
                dock_bar_style(p)(&theme).shadow.color.a,
                0.0,
                "{name}: dock_bar_style must not set non-zero shadow"
            );
            assert_eq!(
                keycap_badge_style(p)(&theme).shadow.color.a,
                0.0,
                "{name}: keycap_badge_style must not set non-zero shadow"
            );
            assert_eq!(
                tooltip_style(p)(&theme).shadow.color.a,
                0.0,
                "{name}: tooltip_style must not set non-zero shadow"
            );
        }
    }
}
