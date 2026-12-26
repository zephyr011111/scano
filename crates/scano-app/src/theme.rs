//! Unified design tokens, widget styles, and shared Miuix Light UI primitives.
//!
//! Cool light-grey canvas (`#F7F7F7`), borderless pure-white `16px` rounded
//! cards (`#FFFFFF`), slate-blue group headings (`#8C93B0`), HyperOS Blue
//! primary accent (`#3482FF`), borderless grey controls (`#F0F0F0`), capsule
//! switches, inset segmented controls, and dark translucent floating overlays.

use iced::{
    Alignment, Background, Border, Center, Color, Element, Fill, Font, Length, Padding, Shadow,
    Theme, Vector, font,
    overlay::menu,
    theme::Palette,
    widget::{
        button, column, container, mouse_area, pick_list as pl, row, rule,
        scrollable::{self as sc, Direction, Rail, Scrollbar, Scroller},
        text, text_editor, text_input, tooltip,
    },
};
use std::sync::OnceLock;

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

// ── Miuix Light Canvas & Surfaces ───────────────────────────────────────────
pub const SURFACE: Color = rgb(0xF7, 0xF7, 0xF7); // Window root & settings sidebar
pub const CARD_BG: Color = rgb(0xFF, 0xFF, 0xFF); // Grouped cards & workspace sheets
pub const CONTROL_BG: Color = rgb(0xF0, 0xF0, 0xF0); // Frameless inputs / secondary buttons / segment well
pub const CONTROL_HOVER: Color = rgb(0xE6, 0xE6, 0xE6);
pub const CONTROL_PRESSED: Color = rgb(0xDC, 0xDC, 0xDC);
pub const SURFACE_MUTED: Color = rgb(0xF5, 0xF6, 0xF8); // Subtle recessed path/code fill
pub const SWITCH_TRACK_OFF: Color = rgb(0xDC, 0xDF, 0xE6);
pub const BORDER: Color = rgb(0xEF, 0xEF, 0xEF); // Inner card row hairline
pub const BORDER_STRONG: Color = rgb(0xE0, 0xE0, 0xE0); // Subtle popup/menu outline

// ── Typography Ink Steps ────────────────────────────────────────────────────
pub const INK: Color = rgb(0x14, 0x14, 0x14);
pub const TRANSLATION_TEXT: Color = rgb(0x1F, 0x1F, 0x1F);
pub const REPLY: Color = rgb(0x66, 0x66, 0x66);
pub const SECONDARY: Color = rgb(0x8F, 0x8F, 0x8F);
pub const GROUP_TITLE: Color = rgb(0x8C, 0x93, 0xB0); // Signature Miuix SmallTitle slate-blue
pub const TERTIARY: Color = rgb(0xB2, 0xB2, 0xB2);
pub const GLYPH: Color = rgb(0x59, 0x59, 0x59);

pub const TEXT_PRIMARY: Color = INK;
pub const TEXT_SECONDARY: Color = REPLY;
pub const TEXT_MUTED: Color = SECONDARY;

// ── Primary & Semantic (HyperOS Blue) ───────────────────────────────────────
pub const PRIMARY: Color = rgb(0x34, 0x82, 0xFF);
pub const ACCENT: Color = PRIMARY;
pub const ACCENT_HOVER: Color = rgb(0x25, 0x73, 0xF0);
pub const ACCENT_PRESSED: Color = rgb(0x1B, 0x63, 0xD8);
pub const ACCENT_DISABLED: Color = rgb(0xC2, 0xD9, 0xFF);
pub const ACCENT_SOFT: Color = rgb(0xEA, 0xF2, 0xFF);
pub const ACCENT_SOFT_HOVER: Color = rgb(0xDC, 0xE9, 0xFF);
pub const ACCENT_SOFT_PRESSED: Color = rgb(0xCB, 0xE0, 0xFF);
pub const SELECTION_BLUE: Color = rgba(0x34, 0x82, 0xFF, 0.24);

pub fn parse_hex_rgb(spec: &str) -> Option<(u8, u8, u8)> {
    let hex = spec.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some((r, g, b))
}

pub fn normalize_hex_rgb(spec: &str) -> Option<String> {
    let (r, g, b) = parse_hex_rgb(spec)?;
    Some(format!("#{r:02X}{g:02X}{b:02X}"))
}

pub const SUCCESS: Color = rgb(0x16, 0xA3, 0x4A);
pub const SUCCESS_SOFT: Color = rgb(0xEA, 0xF8, 0xEF);

pub const WARN: Color = rgb(0xD9, 0x77, 0x06);
pub const WARN_SOFT: Color = rgb(0xFE, 0xF4, 0xE6);

pub const DANGER: Color = rgb(0xE9, 0x46, 0x34);
pub const DANGER_SOFT: Color = rgb(0xFD, 0xF2, 0xF0);
pub const DANGER_SOFT_HOVER: Color = rgb(0xFA, 0xDC, 0xD8);

// ── Floating Miuix Light Toolbar (overlay / pin on arbitrary wallpapers) ────
pub const FLOAT_BG: Color = rgba(255, 255, 255, 0.97);
pub const FLOAT_BORDER: Color = rgba(15, 23, 42, 0.09);
pub const FLOAT_DIVIDER: Color = rgb(0xE5, 0xE7, 0xEB);
pub const FLOAT_TEXT: Color = rgb(0x1F, 0x23, 0x29);
pub const FLOAT_GLYPH: Color = rgb(0x4E, 0x59, 0x69);
pub const FLOAT_ACTIVE_TEXT: Color = PRIMARY;
pub const FLOAT_HOVER: Color = rgb(0xF0, 0xF2, 0xF5);
pub const TOOLTIP_BG: Color = rgba(30, 32, 38, 0.92);
pub const TOOLTIP_TEXT: Color = rgb(0xF7, 0xF8, 0xFA);

// ── Shadows ─────────────────────────────────────────────────────────────────
pub const SHADOW_NONE: Shadow = Shadow {
    color: Color::TRANSPARENT,
    offset: Vector::ZERO,
    blur_radius: 0.0,
};

pub const SHADOW_CIRCLE: Shadow = Shadow {
    color: rgba(0, 0, 0, 0.08),
    offset: Vector::new(0.0, 1.0),
    blur_radius: 3.0,
};

pub const SHADOW_FLOAT: Shadow = Shadow {
    color: rgba(15, 23, 42, 0.14),
    offset: Vector::new(0.0, 3.0),
    blur_radius: 10.0,
};

pub const SHADOW_POPUP: Shadow = Shadow {
    color: rgba(15, 23, 42, 0.12),
    offset: Vector::new(0.0, 8.0),
    blur_radius: 24.0,
};

// ── Typography Helpers & Tokens ─────────────────────────────────────────────
/// Desktop typographic scale tokens (unified system sans-serif across all windows).
pub const BRAND_COMPACT_SIZE: f32 = 15.5;
pub const BRAND_LARGE_SIZE: f32 = 22.0;
pub const PAGE_TITLE_SIZE: f32 = 22.0;
pub const HISTORY_ITEM_SIZE: f32 = 14.5;

static UI_FAMILY: OnceLock<Option<&'static str>> = OnceLock::new();

fn resolve_ui_family() -> Option<&'static str> {
    *UI_FAMILY.get_or_init(|| {
        #[cfg(target_os = "linux")]
        if let Ok(out) = std::process::Command::new("fc-match")
            .args(["-f", "%{family[0]}", "sans-serif:lang=zh-cn"])
            .output()
            && out.status.success()
        {
            let name = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if !name.is_empty() {
                return Some(Box::leak(name.into_boxed_str()));
            }
        }
        #[cfg(windows)]
        {
            return Some("Microsoft YaHei UI");
        }
        #[cfg(not(windows))]
        None
    })
}

/// System default UI sans-serif font (Regular 400).
pub fn ui_font() -> Font {
    match resolve_ui_family() {
        Some(name) => Font::with_name(name),
        None => Font {
            family: font::Family::SansSerif,
            ..Font::DEFAULT
        },
    }
}

/// Emphasized system UI font for headings (>= 14px / group titles).
/// On Windows, `Microsoft YaHei UI` ships Regular (400) and Bold (700) without a
/// dedicated Semibold (600) face; avoid using this on small (<= 13px) CJK labels.
pub fn ui_semibold() -> Font {
    Font {
        weight: if cfg!(windows) {
            font::Weight::Bold
        } else {
            font::Weight::Semibold
        },
        ..ui_font()
    }
}

// ── App Themes ──────────────────────────────────────────────────────────────
pub fn app_theme() -> Theme {
    Theme::custom(
        "MiuixLight",
        Palette {
            background: SURFACE,
            text: INK,
            primary: PRIMARY,
            success: SUCCESS,
            warning: WARN,
            danger: DANGER,
        },
    )
}

pub fn pin_theme() -> Theme {
    Theme::custom(
        "MiuixLightPin",
        Palette {
            background: Color::TRANSPARENT,
            text: INK,
            primary: PRIMARY,
            success: SUCCESS,
            warning: WARN,
            danger: DANGER,
        },
    )
}

pub fn overlay_theme() -> Theme {
    Theme::custom(
        "MiuixLightOverlay",
        Palette {
            background: FLOAT_BG,
            text: FLOAT_TEXT,
            primary: PRIMARY,
            success: SUCCESS,
            warning: WARN,
            danger: DANGER,
        },
    )
}

/// Whether frameless app windows draw their own rounded border + software drop shadow
/// inside a transparent surface (Windows 10 and Linux Wayland; Win11 uses native DWM).
pub fn uses_custom_window_chrome() -> bool {
    #[cfg(windows)]
    {
        !scano_win::is_windows_11()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

// ── Container Styles ────────────────────────────────────────────────────────
/// Frameless rounded Miuix window shell with subtle outline and soft elevation
/// when using custom window chrome (Win10 / Linux Wayland) and not maximized.
pub fn window_frame(maximized: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let custom = uses_custom_window_chrome() && !maximized;
        container::Style {
            text_color: Some(INK),
            background: Some(Background::Color(SURFACE)),
            border: Border {
                color: if custom {
                    rgba(0, 0, 0, 0.09)
                } else {
                    Color::TRANSPARENT
                },
                width: if custom { 1.0 } else { 0.0 },
                radius: if custom { 14.0.into() } else { 0.0.into() },
            },
            shadow: if custom {
                Shadow {
                    color: rgba(15, 23, 42, 0.18),
                    offset: Vector::new(0.0, 3.0),
                    blur_radius: 12.0,
                }
            } else {
                SHADOW_NONE
            },
            snap: true,
        }
    }
}

/// Wraps a frameless window root with the platform-appropriate chrome shell:
/// - Win11 / maximized: flush opaque frame (no gutter, no radius).
/// - Win10 / Linux Wayland (normal state): 16px transparent outer gutter + rounded `#F7F7F7` window with soft shadow.
pub fn wrap_window_frame<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    maximized: bool,
) -> Element<'a, M> {
    let custom = uses_custom_window_chrome() && !maximized;
    let inner = container(content)
        .width(Fill)
        .height(Fill)
        .padding(if custom { 1 } else { 0 })
        .style(window_frame(maximized));

    if custom {
        container(inner).width(Fill).height(Fill).padding(16).into()
    } else {
        inner.into()
    }
}

pub fn sidebar(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(INK),
        background: None,
        ..Default::default()
    }
}

/// Standard Miuix borderless pure-white 16px rounded grouped card.
pub fn card(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(INK),
        background: Some(Background::Color(CARD_BG)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 16.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

/// Pure-white 16px rounded workspace card used by the translator dual-pane & OCR editor.
pub fn workspace_card(_: &Theme) -> container::Style {
    card(&app_theme())
}

/// Borderless recessed fill for code commands and read-only paths.
pub fn card_muted(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(INK),
        background: Some(Background::Color(SURFACE_MUTED)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

pub fn scale_alpha(c: Color, alpha: f32) -> Color {
    let a = alpha.clamp(0.0, 1.0);
    Color { a: c.a * a, ..c }
}

pub fn floating_bar_alpha(alpha: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let a = alpha.clamp(0.0, 1.0);
        container::Style {
            text_color: Some(scale_alpha(FLOAT_TEXT, a)),
            background: Some(Background::Color(scale_alpha(FLOAT_BG, a))),
            border: Border {
                color: scale_alpha(FLOAT_BORDER, a),
                width: 1.0,
                radius: 12.0.into(),
            },
            shadow: Shadow {
                color: scale_alpha(SHADOW_FLOAT.color, a),
                ..SHADOW_FLOAT
            },
            snap: true,
        }
    }
}

pub fn floating_bar(theme: &Theme) -> container::Style {
    floating_bar_alpha(1.0)(theme)
}

pub fn floating_capsule_alpha(alpha: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let a = alpha.clamp(0.0, 1.0);
        container::Style {
            text_color: Some(scale_alpha(FLOAT_TEXT, a)),
            background: Some(Background::Color(scale_alpha(FLOAT_BG, a))),
            border: Border {
                color: scale_alpha(FLOAT_BORDER, a),
                width: 1.0,
                radius: 12.0.into(),
            },
            shadow: Shadow {
                color: scale_alpha(SHADOW_FLOAT.color, a),
                ..SHADOW_FLOAT
            },
            snap: true,
        }
    }
}

#[allow(dead_code)]
pub fn floating_capsule(theme: &Theme) -> container::Style {
    floating_capsule_alpha(1.0)(theme)
}

pub fn tooltip_box(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TOOLTIP_TEXT),
        background: Some(Background::Color(TOOLTIP_BG)),
        border: Border {
            color: rgba(255, 255, 255, 0.10),
            width: 1.0,
            radius: 8.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

pub fn badge_accent(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(PRIMARY),
        background: Some(Background::Color(ACCENT_SOFT)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

pub fn badge_success(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(SUCCESS),
        background: Some(Background::Color(SUCCESS_SOFT)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

pub fn badge_warn(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(WARN),
        background: Some(Background::Color(WARN_SOFT)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

pub fn badge_neutral(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(REPLY),
        background: Some(Background::Color(CONTROL_BG)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

pub fn status_banner(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(PRIMARY),
        background: Some(Background::Color(ACCENT_SOFT)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

pub fn status_banner_warn(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(WARN),
        background: Some(Background::Color(WARN_SOFT)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

pub fn divider(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BORDER)),
        ..Default::default()
    }
}

pub fn rule_divider(_: &Theme) -> rule::Style {
    rule::Style {
        color: BORDER,
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

// ── Button Styles ───────────────────────────────────────────────────────────
pub fn btn_primary(_: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Active => (PRIMARY, Color::WHITE),
        button::Status::Hovered => (ACCENT_HOVER, Color::WHITE),
        button::Status::Pressed => (ACCENT_PRESSED, Color::WHITE),
        button::Status::Disabled => (ACCENT_DISABLED, Color::WHITE),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

pub fn btn_primary_soft(_: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Active => (ACCENT_SOFT, PRIMARY),
        button::Status::Hovered => (ACCENT_SOFT_HOVER, ACCENT_HOVER),
        button::Status::Pressed => (ACCENT_SOFT_PRESSED, ACCENT_PRESSED),
        button::Status::Disabled => (CONTROL_BG, TERTIARY),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

/// Borderless Miuix secondary button (`#F0F0F0` solid fill, `10px` radius).
pub fn btn_secondary(_: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Active => (CONTROL_BG, rgb(0x26, 0x26, 0x26)),
        button::Status::Hovered => (CONTROL_HOVER, INK),
        button::Status::Pressed => (CONTROL_PRESSED, INK),
        button::Status::Disabled => (SURFACE_MUTED, TERTIARY),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

/// Subtle list-row button (`8px` radius).
pub fn btn_row(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Active => None,
        button::Status::Hovered => Some(Background::Color(rgba(0, 0, 0, 0.035))),
        button::Status::Pressed => Some(Background::Color(rgba(0, 0, 0, 0.065))),
        button::Status::Disabled => None,
    };
    button::Style {
        background: bg,
        text_color: INK,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 8.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

pub fn btn_ghost(_: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Active => (None, REPLY),
        button::Status::Hovered => (Some(Background::Color(rgba(0, 0, 0, 0.05))), INK),
        button::Status::Pressed => (Some(Background::Color(rgba(0, 0, 0, 0.09))), INK),
        button::Status::Disabled => (None, TERTIARY),
    };
    button::Style {
        background: bg,
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 8.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

/// Uniform rounded-square ghost icon button style for integrated titlebars & toolbars.
pub fn btn_icon_ghost(_: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Active => (None, GLYPH),
        button::Status::Hovered => (Some(Background::Color(rgba(0, 0, 0, 0.06))), INK),
        button::Status::Pressed => (Some(Background::Color(rgba(0, 0, 0, 0.10))), INK),
        button::Status::Disabled => (None, TERTIARY),
    };
    button::Style {
        background: bg,
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 8.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

pub fn btn_danger(_: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Active => (DANGER_SOFT, DANGER),
        button::Status::Hovered => (DANGER_SOFT_HOVER, DANGER),
        button::Status::Pressed => (DANGER, Color::WHITE),
        button::Status::Disabled => (SURFACE_MUTED, TERTIARY),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

pub fn btn_nav(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        if active {
            button::Style {
                background: Some(Background::Color(ACCENT_SOFT)),
                text_color: PRIMARY,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 10.0.into(),
                },
                shadow: SHADOW_NONE,
                snap: true,
            }
        } else {
            let (bg, text_color) = match status {
                button::Status::Active => (None, rgb(0x52, 0x52, 0x52)),
                button::Status::Hovered => (Some(Background::Color(rgba(0, 0, 0, 0.04))), INK),
                button::Status::Pressed => (Some(Background::Color(rgba(0, 0, 0, 0.08))), INK),
                button::Status::Disabled => (None, TERTIARY),
            };
            button::Style {
                background: bg,
                text_color,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 10.0.into(),
                },
                shadow: SHADOW_NONE,
                snap: true,
            }
        }
    }
}

/// Active/idle button style for Miuix Light floating overlay and pin toolbars.
/// Active uses soft HyperOS Blue (`#EAF2FF`) fill with crisp `#3482FF` foreground.
pub fn btn_icon_capsule_alpha(active: bool, alpha: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let a = alpha.clamp(0.0, 1.0);
        let (bg, text_color) = if active {
            match status {
                button::Status::Hovered => (Some(ACCENT_SOFT_HOVER), ACCENT_HOVER),
                button::Status::Pressed => (Some(ACCENT_SOFT_PRESSED), ACCENT_PRESSED),
                _ => (Some(ACCENT_SOFT), FLOAT_ACTIVE_TEXT),
            }
        } else {
            match status {
                button::Status::Hovered => (Some(FLOAT_HOVER), INK),
                button::Status::Pressed => (Some(CONTROL_HOVER), INK),
                _ => (None, FLOAT_TEXT),
            }
        };
        button::Style {
            background: bg.map(|c| Background::Color(scale_alpha(c, a))),
            text_color: scale_alpha(text_color, a),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 8.0.into(),
            },
            shadow: SHADOW_NONE,
            snap: true,
        }
    }
}

pub fn btn_icon_capsule(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    btn_icon_capsule_alpha(active, 1.0)
}

/// Close button style for Miuix Light floating overlay and pin toolbars.
/// Highlights soft red on hover for unambiguous destructive/dismiss feedback.
pub fn btn_icon_close_capsule_alpha(alpha: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let a = alpha.clamp(0.0, 1.0);
        let (bg, text_color) = match status {
            button::Status::Hovered => (Some(DANGER_SOFT), DANGER),
            button::Status::Pressed => (Some(DANGER_SOFT_HOVER), DANGER),
            _ => (None, FLOAT_GLYPH),
        };
        button::Style {
            background: bg.map(|c| Background::Color(scale_alpha(c, a))),
            text_color: scale_alpha(text_color, a),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 8.0.into(),
            },
            shadow: SHADOW_NONE,
            snap: true,
        }
    }
}

#[allow(dead_code)]
pub fn btn_icon_close_capsule(theme: &Theme, status: button::Status) -> button::Style {
    btn_icon_close_capsule_alpha(1.0)(theme, status)
}

// ── Input / PickList / Scrollable Styles ────────────────────────────────────
pub fn editor_style(_: &Theme, _: text_editor::Status) -> text_editor::Style {
    text_editor::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 0.0.into(),
        },
        placeholder: TERTIARY,
        value: INK,
        selection: SELECTION_BLUE,
    }
}

/// Frameless grey-fill Miuix input (constant `1.5px` border prevents text jump on focus).
pub fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let (bg, border_color) = match status {
        text_input::Status::Active => (CONTROL_BG, CONTROL_BG),
        text_input::Status::Hovered => (rgb(0xEA, 0xEA, 0xEA), rgb(0xEA, 0xEA, 0xEA)),
        text_input::Status::Focused { .. } => (CARD_BG, PRIMARY),
        text_input::Status::Disabled => (SURFACE_MUTED, SURFACE_MUTED),
    };
    text_input::Style {
        background: Background::Color(bg),
        border: Border {
            color: border_color,
            width: 1.5,
            radius: 10.0.into(),
        },
        icon: GLYPH,
        placeholder: TERTIARY,
        value: INK,
        selection: SELECTION_BLUE,
    }
}

/// White-card search input for pages sitting on `#F7F7F7` canvas (e.g. history search).
pub fn input_on_canvas(_: &Theme, status: text_input::Status) -> text_input::Style {
    let (bg, border_color) = match status {
        text_input::Status::Active => (CARD_BG, CARD_BG),
        text_input::Status::Hovered => (CARD_BG, BORDER_STRONG),
        text_input::Status::Focused { .. } => (CARD_BG, PRIMARY),
        text_input::Status::Disabled => (SURFACE_MUTED, SURFACE_MUTED),
    };
    text_input::Style {
        background: Background::Color(bg),
        border: Border {
            color: border_color,
            width: 1.5,
            radius: 12.0.into(),
        },
        icon: GLYPH,
        placeholder: TERTIARY,
        value: INK,
        selection: SELECTION_BLUE,
    }
}

pub fn pick_list(_: &Theme, status: pl::Status) -> pl::Style {
    let (bg, border_color) = match status {
        pl::Status::Active => (CONTROL_BG, CONTROL_BG),
        pl::Status::Hovered => (rgb(0xEA, 0xEA, 0xEA), rgb(0xEA, 0xEA, 0xEA)),
        pl::Status::Opened { .. } => (CARD_BG, PRIMARY),
    };
    pl::Style {
        text_color: INK,
        placeholder_color: TERTIARY,
        handle_color: GLYPH,
        background: Background::Color(bg),
        border: Border {
            color: border_color,
            width: 1.5,
            radius: 10.0.into(),
        },
    }
}

/// Miuix Light dropdown menu style for `pick_list`.
pub fn menu(_: &Theme) -> menu::Style {
    menu::Style {
        background: Background::Color(CARD_BG),
        border: Border {
            color: rgb(0xE5, 0xE7, 0xEB),
            width: 1.0,
            radius: 12.0.into(),
        },
        text_color: INK,
        selected_text_color: PRIMARY,
        selected_background: Background::Color(ACCENT_SOFT),
        shadow: SHADOW_POPUP,
    }
}

/// Slim 4px overlay-feel vertical scrollbar direction (no chunky gray track).
pub fn slim_scrollbar_dir() -> Direction {
    Direction::Vertical(Scrollbar::new().width(6).scroller_width(4).margin(2))
}

/// Invisible-track slim scrollbar in neutral cool grey.
pub fn scrollable(_: &Theme, status: sc::Status) -> sc::Style {
    let v_alpha = match status {
        sc::Status::Active { .. } => 0.0,
        sc::Status::Hovered {
            is_vertical_scrollbar_hovered: true,
            ..
        } => 0.52,
        sc::Status::Hovered { .. } => 0.24,
        sc::Status::Dragged {
            is_vertical_scrollbar_dragged: true,
            ..
        } => 0.68,
        sc::Status::Dragged { .. } => 0.24,
    };
    let h_alpha = match status {
        sc::Status::Active { .. } => 0.0,
        sc::Status::Hovered {
            is_horizontal_scrollbar_hovered: true,
            ..
        } => 0.52,
        sc::Status::Hovered { .. } => 0.24,
        sc::Status::Dragged {
            is_horizontal_scrollbar_dragged: true,
            ..
        } => 0.68,
        sc::Status::Dragged { .. } => 0.24,
    };
    let mk_rail = |alpha: f32| Rail {
        background: None,
        border: Border::default(),
        scroller: Scroller {
            background: Background::Color(rgba(120, 126, 140, alpha)),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 999.0.into(),
            },
        },
    };
    sc::Style {
        container: container::Style::default(),
        vertical_rail: mk_rail(v_alpha),
        horizontal_rail: mk_rail(h_alpha),
        gap: None,
        auto_scroll: sc::AutoScroll {
            background: Background::Color(CARD_BG),
            border: Border {
                color: BORDER_STRONG,
                width: 1.0,
                radius: 999.0.into(),
            },
            shadow: SHADOW_CIRCLE,
            icon: INK,
        },
    }
}

// ── Shared Miuix UI Primitives ──────────────────────────────────────────────

/// Signature Miuix `SmallTitle` group heading placed outside above a white card.
pub fn small_title<'a, M: 'a>(label: &'a str) -> Element<'a, M> {
    container(
        text(label)
            .size(13)
            .font(ui_semibold())
            .color(GROUP_TITLE),
    )
    .padding(Padding {
        top: 0.0,
        right: 8.0,
        bottom: 0.0,
        left: 12.0,
    })
    .into()
}

/// Standard Miuix borderless pure-white grouped settings card (`16px` radius).
pub fn group_card<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(content)
        .width(Fill)
        .padding(Padding::from([4, 16]))
        .style(card)
        .into()
}

/// Inner `1px` `#EFEFEF` horizontal hairline used strictly inside white cards.
pub fn card_divider<'a, M: 'a>() -> Element<'a, M> {
    rule::horizontal(1).style(rule_divider).into()
}

/// Standard Miuix preference row: left title (+ optional summary), right trailing control.
pub fn pref_row<'a, M: 'a>(
    title: impl Into<String>,
    summary: Option<String>,
    trailing: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    let mut left = column![text(title.into()).size(14).color(INK)].spacing(3);
    if let Some(s) = summary {
        left = left.push(text(s).size(12).color(REPLY));
    }
    container(
        row![left.width(Fill), trailing.into()]
            .spacing(16)
            .align_y(Center)
            .width(Fill),
    )
    .width(Fill)
    .padding(Padding::from([11, 0]))
    .into()
}

/// Capsule toggle switch modeled after Miuix `Switch` (`44×24px`).
pub fn miuix_switch<'a, M: Clone + 'a>(
    checked: bool,
    on_toggle: impl Fn(bool) -> M + 'a,
) -> Element<'a, M> {
    let thumb = container(text(""))
        .width(Length::Fixed(18.0))
        .height(Length::Fixed(18.0))
        .style(|_| container::Style {
            background: Some(Background::Color(Color::WHITE)),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 999.0.into(),
            },
            shadow: SHADOW_CIRCLE,
            snap: true,
            ..Default::default()
        });
    let track = container(thumb)
        .width(Length::Fixed(44.0))
        .height(Length::Fixed(24.0))
        .padding(3)
        .align_x(if checked {
            Alignment::End
        } else {
            Alignment::Start
        })
        .align_y(Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(if checked {
                PRIMARY
            } else {
                SWITCH_TRACK_OFF
            })),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 999.0.into(),
            },
            snap: true,
            ..Default::default()
        });
    mouse_area(track)
        .on_press(on_toggle(!checked))
        .interaction(iced::mouse::Interaction::Pointer)
        .into()
}

/// Inset Miuix segmented control (`#F0F0F0` well, pure-white elevated active segment).
pub fn segmented_control<'a, V: Copy + PartialEq + 'a, M: Clone + 'a>(
    options: &[(&'a str, V)],
    active: V,
    on_select: impl Fn(V) -> M + 'a,
) -> Element<'a, M> {
    let mut r = row![].spacing(2).align_y(Center);
    for &(label, val) in options {
        let selected = val == active;
        r = r.push(
            button(
                text(label).size(12.5).color(if selected {
                    INK
                } else {
                    REPLY
                }),
            )
            .padding(Padding::from([5, 12]))
            .style(move |_, status| {
                if selected {
                    button::Style {
                        background: Some(Background::Color(CARD_BG)),
                        text_color: INK,
                        border: Border {
                            color: Color::TRANSPARENT,
                            width: 0.0,
                            radius: 8.0.into(),
                        },
                        shadow: SHADOW_CIRCLE,
                        snap: true,
                    }
                } else {
                    let (bg, fg) = match status {
                        button::Status::Hovered => (Some(Background::Color(rgba(0, 0, 0, 0.04))), INK),
                        button::Status::Pressed => (Some(Background::Color(rgba(0, 0, 0, 0.08))), INK),
                        _ => (None, REPLY),
                    };
                    button::Style {
                        background: bg,
                        text_color: fg,
                        border: Border {
                            color: Color::TRANSPARENT,
                            width: 0.0,
                            radius: 8.0.into(),
                        },
                        shadow: SHADOW_NONE,
                        snap: true,
                    }
                }
            })
            .on_press(on_select(val)),
        );
    }
    container(r)
        .padding(3)
        .style(|_| container::Style {
            background: Some(Background::Color(CONTROL_BG)),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 10.0.into(),
            },
            snap: true,
            ..Default::default()
        })
        .into()
}

pub fn tip<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    label: impl Into<String>,
    position: tooltip::Position,
    gap: f32,
) -> Element<'a, M> {
    tooltip(
        content,
        container(text(label.into()).size(11).color(TOOLTIP_TEXT))
            .padding(Padding::from([4, 8]))
            .style(tooltip_box),
        position,
    )
    .gap(gap)
    .into()
}

pub fn drag_strip<'a, M: Clone + 'a>(
    on_drag: M,
    on_max: M,
    on_menu: M,
) -> Element<'a, M> {
    mouse_area(container(text("")).width(Fill).height(Fill))
        .on_press(on_drag)
        .on_double_click(on_max)
        .on_right_press(on_menu)
        .into()
}

/// Shared floating engine dropdown menu used by both fullscreen overlay and pinned windows.
pub fn engine_menu<'a, M: Clone + 'a>(
    engines: impl IntoIterator<Item = (String, bool)>,
    width: f32,
    on_select: impl Fn(usize) -> M,
) -> Element<'a, M> {
    let mut menu_col = column![].spacing(2);
    for (idx, (label, active)) in engines.into_iter().enumerate() {
        let fg = if active { FLOAT_ACTIVE_TEXT } else { FLOAT_TEXT };
        menu_col = menu_col.push(
            button(text(label).size(12).color(fg))
                .width(Fill)
                .padding(Padding::from([5, 10]))
                .style(btn_icon_capsule(active))
                .on_press(on_select(idx)),
        );
    }
    container(menu_col)
        .width(Length::Fixed(width))
        .padding(5)
        .style(floating_bar)
        .into()
}

fn collapse_and_clip(input: &str, max_chars: usize) -> String {
    let flat: String = input.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > max_chars {
        format!("{}…", flat.chars().take(max_chars).collect::<String>())
    } else {
        flat
    }
}

/// Clean Miuix history entry list wrapped in a borderless white `16px` rounded card.
/// The per-entry delete button only appears on the currently hovered row.
pub fn history_list<'a, M: Clone + 'a>(
    entries: &[&scano_core::history::HistoryEntry],
    max_src: usize,
    max_dst: usize,
    hovered_id: Option<u64>,
    on_click: Option<impl Fn(String) -> M>,
    on_delete: impl Fn(u64) -> M,
    on_hover: impl Fn(Option<u64>) -> M,
) -> Element<'a, M> {
    use crate::icons::{Icon, icon};
    let last_idx = entries.len().saturating_sub(1);
    let mut list = column![].width(Fill);
    for (i, h) in entries.iter().enumerate() {
        let mut text_col = column![
            text(collapse_and_clip(&h.source_text, max_src))
                .size(HISTORY_ITEM_SIZE)
                .color(INK),
        ]
        .spacing(4)
        .width(Fill);
        if let Some(r) = h.results.first() {
            text_col = text_col.push(
                text(format!(
                    "{} · {}",
                    r.provider_name,
                    collapse_and_clip(&r.translated_text, max_dst)
                ))
                .size(12.5)
                .color(REPLY),
            );
        }
        let main_part: Element<'a, M> = if let Some(ref handler) = on_click {
            button(text_col)
                .width(Fill)
                .padding(Padding::from([12, 8]))
                .style(btn_row)
                .on_press(handler(h.source_text.clone()))
                .into()
        } else {
            container(text_col)
                .width(Fill)
                .padding(Padding::from([12, 4]))
                .into()
        };
        let trailing: Element<'a, M> = if hovered_id == Some(h.id) {
            tip(
                button(
                    container(icon(Icon::Trash, 14.0, GLYPH))
                        .width(28)
                        .height(28)
                        .center_x(28)
                        .center_y(28),
                )
                .width(28)
                .height(28)
                .padding(0)
                .style(btn_icon_close_capsule_alpha(1.0))
                .on_press(on_delete(h.id)),
                "删除",
                tooltip::Position::Top,
                4.0,
            )
        } else {
            container(text("")).width(28).height(28).into()
        };
        let entry_row = mouse_area(
            row![main_part, trailing]
                .spacing(6)
                .align_y(Center)
                .width(Fill),
        )
        .on_enter(on_hover(Some(h.id)))
        .on_exit(on_hover(None));
        list = list.push(entry_row);
        if i < last_idx {
            list = list.push(card_divider());
        }
    }
    group_card(list)
}
