//! Unified design tokens and widget styles strictly following `DESIGN.md` (**Ivory Tide**).
//!
//! Warm ivory paper (`#FAF8F3`), transitional serif content (`Noto Serif CJK SC` / `Georgia`),
//! soft vertical state tide rising from the bottom edge (powder blue / terracotta blush / sand),
//! and a single translucent-white floating capsule holding one solid ink (`#1F1E1B`) circle.

#![allow(dead_code)]

use iced::{
    Background, Border, Color, Element, Fill, Font, Gradient, Radians, Shadow, Theme, Vector,
    border, font, gradient,
    overlay::menu,
    theme::Palette,
    widget::{
        button, checkbox as cb, container, pick_list as pl, rule,
        scrollable::{self as sc, Direction, Rail, Scrollbar, Scroller},
        text_input,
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

// ── Ivory Tide Canvas & Paper (Light) ───────────────────────────────────────
pub const PAPER: Color = rgb(0xFA, 0xF8, 0xF3); // The only background
pub const CANVAS: Color = PAPER;
pub const SIDEBAR: Color = PAPER;
pub const SURFACE: Color = PAPER;
pub const SURFACE_MUTED: Color = rgb(0xF4, 0xF1, 0xEA); // Subtle recessed warm paper for code/paths
pub const BORDER: Color = rgb(0xE9, 0xE5, 0xDC); // Hairline
pub const BORDER_STRONG: Color = rgb(0xD6, 0xD0, 0xC4);

// ── Typography Ink Steps ────────────────────────────────────────────────────
pub const INK: Color = rgb(0x1F, 0x1E, 0x1B); // Warm near-black, never #000000
pub const TRANSLATION_TEXT: Color = rgb(0x38, 0x36, 0x32); // High-contrast translation body
pub const REPLY: Color = rgb(0x6B, 0x67, 0x5F); // Secondary replies & muted text
pub const SECONDARY: Color = rgb(0x8A, 0x86, 0x7E); // Captions, meta, inactive filters
pub const TERTIARY: Color = rgb(0xB3, 0xAE, 0xA5); // Counts, placeholders
pub const GLYPH: Color = rgb(0x76, 0x72, 0x6A); // Bare top-bar line icons

pub const TEXT_PRIMARY: Color = INK;
pub const TEXT_SECONDARY: Color = REPLY;
pub const TEXT_MUTED: Color = SECONDARY;

// ── Primary & Semantic (emphasis by ink, never loud color) ──────────────────
pub const ACCENT: Color = INK;
pub const ACCENT_HOVER: Color = rgb(0x34, 0x32, 0x2D);
pub const ACCENT_PRESSED: Color = rgb(0x47, 0x44, 0x3E);
pub const ACCENT_SOFT: Color = rgb(0xEF, 0xEC, 0xE4);
pub const SELECTION_BLUE: Color = rgba(0x3B, 0x82, 0xF6, 0.30);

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

pub const SUCCESS: Color = REPLY;
pub const SUCCESS_SOFT: Color = rgb(0xEE, 0xF3, 0xEC);

pub const WARN: Color = REPLY;
pub const WARN_SOFT: Color = rgb(0xF5, 0xF0, 0xE2);

pub const DANGER: Color = INK; // DESIGN.md: "Error: a plain serif sentence in Ink. No red."
pub const DANGER_SOFT: Color = rgb(0xF4, 0xEC, 0xE8);

// ── Tide State Colours (ONLY for the tide gradient and 3px data echoes) ─────
pub const TIDE_LISTENING: Color = rgb(0xBF, 0xD3, 0xEA);
pub const TIDE_LISTENING_DEEP: Color = rgb(0x9D, 0xB9, 0xDC);
pub const TIDE_SPEAKING: Color = rgb(0xE9, 0xA4, 0x8E);
pub const TIDE_SPEAKING_DEEP: Color = rgb(0xDE, 0x8C, 0x73);
pub const TIDE_IDLE: Color = rgb(0xE6, 0xD7, 0xB8);
pub const TIDE_IDLE_DEEP: Color = rgb(0xD9, 0xC5, 0x9C);

// ── Floating Capsule (translucent white shell + pure white circles) ─────────
pub const CAPSULE_SHELL_BG: Color = rgba(255, 255, 255, 0.46);
pub const CAPSULE_SHELL_STROKE: Color = rgba(255, 255, 255, 0.76);
pub const CAPSULE_BTN: Color = rgb(0xFF, 0xFF, 0xFF);
pub const CAPSULE_BTN_HOVER: Color = rgb(0xF7, 0xF5, 0xF0);

// ── Floating Dark Capsule (overlay / pin on arbitrary wallpapers) ───────────
pub const FLOAT_BG: Color = INK;
pub const FLOAT_BORDER: Color = rgb(0x35, 0x33, 0x2E);
pub const FLOAT_TEXT: Color = PAPER;
pub const FLOAT_HOVER: Color = rgb(0x2F, 0x2D, 0x28);

// ── Shadows ─────────────────────────────────────────────────────────────────
pub const SHADOW_NONE: Shadow = Shadow {
    color: Color::TRANSPARENT,
    offset: Vector::ZERO,
    blur_radius: 0.0,
};

pub const SHADOW_CIRCLE: Shadow = Shadow {
    color: rgba(0, 0, 0, 0.07),
    offset: Vector::new(0.0, 1.0),
    blur_radius: 3.0,
};

pub const SHADOW_CAPSULE: Shadow = Shadow {
    color: rgba(58, 66, 80, 0.12),
    offset: Vector::new(0.0, 8.0),
    blur_radius: 18.0,
};

// ── Typography Helpers & Tokens ─────────────────────────────────────────────
/// Desktop typographic scale tokens (unified system sans-serif across all windows).
pub const BRAND_COMPACT_SIZE: f32 = 17.0;
pub const BRAND_LARGE_SIZE: f32 = 24.0;
pub const PAGE_TITLE_SIZE: f32 = 26.0;
pub const HISTORY_ITEM_SIZE: f32 = 16.5;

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

/// Emphasized system UI font for headings (>= 16px).
/// On Windows, `Microsoft YaHei UI` ships Regular (400) and Bold (700) without a
/// dedicated Semibold (600) face; avoid using this on small (<= 14px) CJK labels.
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
        "IvoryTide",
        Palette {
            background: PAPER,
            text: INK,
            primary: INK,
            success: SUCCESS,
            warning: WARN,
            danger: DANGER,
        },
    )
}

pub fn pin_theme() -> Theme {
    Theme::custom(
        "IvoryTidePin",
        Palette {
            background: Color::TRANSPARENT,
            text: INK,
            primary: INK,
            success: SUCCESS,
            warning: WARN,
            danger: DANGER,
        },
    )
}

pub fn overlay_theme() -> Theme {
    Theme::custom(
        "IvoryTideOverlay",
        Palette {
            background: FLOAT_BG,
            text: FLOAT_TEXT,
            primary: INK,
            success: SUCCESS,
            warning: WARN,
            danger: DANGER,
        },
    )
}

// ── Tide State Gradient & Sliver ────────────────────────────────────────────
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tide {
    Listening,
    Speaking,
    Idle,
}

impl Tide {
    pub const fn pair(self) -> (Color, Color) {
        match self {
            Self::Listening => (TIDE_LISTENING, TIDE_LISTENING_DEEP),
            Self::Speaking => (TIDE_SPEAKING, TIDE_SPEAKING_DEEP),
            Self::Idle => (TIDE_IDLE, TIDE_IDLE_DEEP),
        }
    }
}

/// Whether frameless app windows should draw their own rounded border (and shadow on Win10)
/// inside a transparent surface instead of relying on Windows 11 DWM rounded frames.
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

/// Whether the current OS needs outer transparent padding for a software drop shadow
/// (Windows 10 and Linux Wayland where frameless CSD windows have no compositor shadow).
pub fn uses_win10_shadow_pad() -> bool {
    uses_custom_window_chrome()
}

/// Soft vertical gradient rising from the bottom edge into transparent ivory paper,
/// matching the frameless window's bottom rounded corners.
pub fn tide_layer(tide: Tide) -> impl Fn(&Theme) -> container::Style {
    let (crest, deep) = tide.pair();
    let mid = Color { a: 0.72, ..crest };
    let soft = Color { a: 0.28, ..crest };
    let bottom_r = if uses_win10_shadow_pad() {
        11.0
    } else if uses_custom_window_chrome() {
        13.0
    } else {
        0.0
    };
    move |_| container::Style {
        background: Some(Background::Gradient(Gradient::Linear(
            gradient::Linear::new(Radians(0.0))
                .add_stop(0.0, deep)
                .add_stop(0.32, mid)
                .add_stop(0.66, soft)
                .add_stop(1.0, Color::TRANSPARENT),
        ))),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: border::Radius {
                top_left: 0.0,
                top_right: 0.0,
                bottom_right: bottom_r,
                bottom_left: bottom_r,
            },
        },
        ..Default::default()
    }
}

/// Signature 3px full-round vertical sliver marking a list row or secondary engine.
pub fn tide_sliver(tide: Tide) -> impl Fn(&Theme) -> container::Style {
    let (crest, deep) = tide.pair();
    move |_| container::Style {
        background: Some(Background::Gradient(Gradient::Linear(
            gradient::Linear::new(Radians(std::f32::consts::PI))
                .add_stop(0.0, crest)
                .add_stop(1.0, deep),
        ))),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}

// ── Container Styles ────────────────────────────────────────────────────────
/// Frameless rounded ivory window shell with a crisp 1px warm hairline border
/// (and a soft drop shadow on Windows 10 where DWM does not draw rounded shadows).
pub fn window_frame(_: &Theme) -> container::Style {
    let custom = uses_custom_window_chrome();
    let win10 = uses_win10_shadow_pad();
    container::Style {
        text_color: Some(INK),
        background: Some(Background::Color(PAPER)),
        border: Border {
            color: if custom {
                BORDER_STRONG
            } else {
                Color::TRANSPARENT
            },
            width: if custom { 1.0 } else { 0.0 },
            radius: if win10 {
                12.0.into()
            } else if custom {
                14.0.into()
            } else {
                0.0.into()
            },
        },
        shadow: if win10 {
            Shadow {
                color: rgba(18, 16, 14, 0.30),
                offset: Vector::new(0.0, 2.0),
                blur_radius: 10.0,
            }
        } else {
            SHADOW_NONE
        },
        snap: true,
    }
}

/// Wraps a frameless window root with the platform-appropriate chrome shell:
/// - Win11: flush opaque frame (DWM provides native rounded corners, border & shadow).
/// - Win10 / Linux Wayland: 16px transparent outer gutter + rounded ivory card with 1px border & soft shadow.
pub fn wrap_window_frame<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    let inner = container(content)
        .width(Fill)
        .height(Fill)
        .padding(if uses_custom_window_chrome() { 1 } else { 0 })
        .style(window_frame);

    if uses_win10_shadow_pad() {
        container(inner).width(Fill).height(Fill).padding(16).into()
    } else {
        inner.into()
    }
}

pub fn canvas(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(INK),
        background: Some(Background::Color(PAPER)),
        ..Default::default()
    }
}

pub fn sidebar(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(INK),
        background: None,
        ..Default::default()
    }
}

/// Flat paper section (Ivory Tide: no boxed cards; separation is via whitespace and hairlines).
pub fn card(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(INK),
        background: None,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 0.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

pub fn card_muted(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(INK),
        background: Some(Background::Color(SURFACE_MUTED)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

pub fn capsule_shell(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(INK),
        background: Some(Background::Color(CAPSULE_SHELL_BG)),
        border: Border {
            color: CAPSULE_SHELL_STROKE,
            width: 1.0,
            radius: 999.0.into(),
        },
        shadow: SHADOW_CAPSULE,
        snap: true,
    }
}

pub fn compact_pill(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(INK),
        background: Some(Background::Color(CAPSULE_BTN)),
        border: Border {
            color: rgba(255, 255, 255, 0.9),
            width: 1.0,
            radius: 999.0.into(),
        },
        shadow: SHADOW_CAPSULE,
        snap: true,
    }
}

pub fn floating_bar(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(FLOAT_TEXT),
        background: Some(Background::Color(FLOAT_BG)),
        border: Border {
            color: FLOAT_BORDER,
            width: 1.0,
            radius: 12.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

pub fn floating_capsule(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(FLOAT_TEXT),
        background: Some(Background::Color(FLOAT_BG)),
        border: Border {
            color: FLOAT_BORDER,
            width: 1.0,
            radius: 999.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

pub fn tooltip_box(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(FLOAT_TEXT),
        background: Some(Background::Color(FLOAT_BG)),
        border: Border {
            color: FLOAT_BORDER,
            width: 1.0,
            radius: 6.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

pub fn badge_accent(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(INK),
        background: Some(Background::Color(ACCENT_SOFT)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}

pub fn badge_success(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(REPLY),
        background: Some(Background::Color(SUCCESS_SOFT)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}

pub fn badge_warn(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(REPLY),
        background: Some(Background::Color(WARN_SOFT)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}

pub fn badge_neutral(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(SECONDARY),
        background: Some(Background::Color(SURFACE_MUTED)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}

pub fn status_banner(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(REPLY),
        background: Some(Background::Color(SURFACE_MUTED)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 999.0.into(),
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

/// Vertical 1px hairline that softly dissolves into the bottom tide glow.
pub fn v_divider_fade(_: &Theme) -> container::Style {
    let top = rgba(31, 30, 27, 0.11);
    let mid = rgba(31, 30, 27, 0.08);
    container::Style {
        background: Some(Background::Gradient(Gradient::Linear(
            gradient::Linear::new(Radians(std::f32::consts::PI))
                .add_stop(0.0, top)
                .add_stop(0.62, mid)
                .add_stop(0.88, Color::TRANSPARENT)
                .add_stop(1.0, Color::TRANSPARENT),
        ))),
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
pub fn btn_capsule_circle(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Active => CAPSULE_BTN,
        button::Status::Hovered => CAPSULE_BTN_HOVER,
        button::Status::Pressed => rgba(255, 255, 255, 0.72),
        button::Status::Disabled => rgba(255, 255, 255, 0.55),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: INK,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        shadow: SHADOW_CIRCLE,
        snap: true,
    }
}

pub fn btn_ink_circle(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Active => INK,
        button::Status::Hovered => ACCENT_HOVER,
        button::Status::Pressed => rgba(31, 30, 27, 0.65),
        button::Status::Disabled => rgba(31, 30, 27, 0.40),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: PAPER,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        shadow: SHADOW_CIRCLE,
        snap: true,
    }
}

pub fn btn_primary(_: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Active => (INK, PAPER),
        button::Status::Hovered => (ACCENT_HOVER, PAPER),
        button::Status::Pressed => (ACCENT_PRESSED, PAPER),
        button::Status::Disabled => (rgba(31, 30, 27, 0.35), rgba(250, 248, 243, 0.85)),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

pub fn btn_secondary(_: &Theme, status: button::Status) -> button::Style {
    let (bg, border_color, text_color) = match status {
        button::Status::Active => (PAPER, BORDER_STRONG, INK),
        button::Status::Hovered => (SURFACE_MUTED, INK, INK),
        button::Status::Pressed => (ACCENT_SOFT, INK, INK),
        button::Status::Disabled => (PAPER, BORDER, TERTIARY),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 999.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

pub fn btn_soft_accent(_: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Active => (ACCENT_SOFT, INK),
        button::Status::Hovered => (rgb(0xE6, 0xE1, 0xD6), INK),
        button::Status::Pressed => (rgb(0xDC, 0xD6, 0xC8), INK),
        button::Status::Disabled => (SURFACE_MUTED, TERTIARY),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

/// Subtle rectangular-rounded row button (8px radius) for multi-line list rows.
pub fn btn_row(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Active => None,
        button::Status::Hovered => Some(Background::Color(rgba(31, 30, 27, 0.04))),
        button::Status::Pressed => Some(Background::Color(rgba(31, 30, 27, 0.08))),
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
        button::Status::Hovered => (Some(Background::Color(rgba(31, 30, 27, 0.05))), INK),
        button::Status::Pressed => (Some(Background::Color(rgba(31, 30, 27, 0.10))), INK),
        button::Status::Disabled => (None, TERTIARY),
    };
    button::Style {
        background: bg,
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        shadow: SHADOW_NONE,
        snap: true,
    }
}

pub fn btn_danger(_: &Theme, status: button::Status) -> button::Style {
    let (bg, border_color, text_color) = match status {
        button::Status::Active => (DANGER_SOFT, BORDER_STRONG, INK),
        button::Status::Hovered => (rgb(0xEB, 0xDF, 0xD8), INK, INK),
        button::Status::Pressed => (INK, INK, PAPER),
        button::Status::Disabled => (SURFACE_MUTED, BORDER, TERTIARY),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 999.0.into(),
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
                text_color: INK,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 8.0.into(),
                },
                shadow: SHADOW_NONE,
                snap: true,
            }
        } else {
            let (bg, text_color) = match status {
                button::Status::Active => (None, SECONDARY),
                button::Status::Hovered => (Some(Background::Color(rgba(31, 30, 27, 0.04))), INK),
                button::Status::Pressed => (Some(Background::Color(rgba(31, 30, 27, 0.08))), INK),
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
    }
}

pub fn btn_icon_capsule(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (bg, text_color) = if active {
            match status {
                button::Status::Hovered => (Some(Background::Color(PAPER)), INK),
                button::Status::Pressed => (Some(Background::Color(BORDER)), INK),
                _ => (Some(Background::Color(PAPER)), INK),
            }
        } else {
            match status {
                button::Status::Hovered => (Some(Background::Color(FLOAT_HOVER)), Color::WHITE),
                button::Status::Pressed => {
                    (Some(Background::Color(rgba(255, 255, 255, 0.20))), Color::WHITE)
                }
                _ => (None, FLOAT_TEXT),
            }
        };
        button::Style {
            background: bg,
            text_color,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 999.0.into(),
            },
            shadow: SHADOW_NONE,
            snap: true,
        }
    }
}

pub fn btn_toolbar(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    btn_icon_capsule(active)
}

pub fn btn_toolbar_accent(_: &Theme, status: button::Status) -> button::Style {
    btn_primary(&app_theme(), status)
}

// ── Input / PickList / Checkbox / Scrollable Styles ─────────────────────────
pub fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let (bg, border_color, border_width) = match status {
        text_input::Status::Active => (PAPER, BORDER_STRONG, 1.0),
        text_input::Status::Hovered => (PAPER, SECONDARY, 1.0),
        text_input::Status::Focused { .. } => (PAPER, INK, 1.5),
        text_input::Status::Disabled => (SURFACE_MUTED, BORDER, 1.0),
    };
    text_input::Style {
        background: Background::Color(bg),
        border: Border {
            color: border_color,
            width: border_width,
            radius: 8.0.into(),
        },
        icon: GLYPH,
        placeholder: TERTIARY,
        value: INK,
        selection: rgba(157, 185, 220, 0.42),
    }
}

pub fn pick_list(_: &Theme, status: pl::Status) -> pl::Style {
    let (border_color, border_width) = match status {
        pl::Status::Active => (BORDER_STRONG, 1.0),
        pl::Status::Hovered => (SECONDARY, 1.0),
        pl::Status::Opened { .. } => (INK, 1.5),
    };
    pl::Style {
        text_color: INK,
        placeholder_color: TERTIARY,
        handle_color: GLYPH,
        background: Background::Color(PAPER),
        border: Border {
            color: border_color,
            width: border_width,
            radius: 8.0.into(),
        },
    }
}

/// Ivory Tide dropdown menu style for `pick_list`.
pub fn menu(_: &Theme) -> menu::Style {
    menu::Style {
        background: Background::Color(PAPER),
        border: Border {
            color: BORDER_STRONG,
            width: 1.0,
            radius: 10.0.into(),
        },
        text_color: INK,
        selected_text_color: INK,
        selected_background: Background::Color(ACCENT_SOFT),
        shadow: SHADOW_CAPSULE,
    }
}

/// Borderless plain-word pick list for Ivory Tide's top bar.
pub fn pick_list_plain(_: &Theme, status: pl::Status) -> pl::Style {
    let text_color = match status {
        pl::Status::Active => SECONDARY,
        pl::Status::Hovered | pl::Status::Opened { .. } => INK,
    };
    pl::Style {
        text_color,
        placeholder_color: TERTIARY,
        handle_color: GLYPH,
        background: Background::Color(Color::TRANSPARENT),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 6.0.into(),
        },
    }
}

pub fn checkbox(_: &Theme, status: cb::Status) -> cb::Style {
    let (bg, border_color, icon_color, text_color) = match status {
        cb::Status::Active { is_checked } => {
            if is_checked {
                (INK, INK, PAPER, INK)
            } else {
                (PAPER, BORDER_STRONG, PAPER, INK)
            }
        }
        cb::Status::Hovered { is_checked } => {
            if is_checked {
                (ACCENT_HOVER, ACCENT_HOVER, PAPER, INK)
            } else {
                (SURFACE_MUTED, INK, PAPER, INK)
            }
        }
        cb::Status::Disabled { is_checked } => {
            if is_checked {
                (rgba(31, 30, 27, 0.35), rgba(31, 30, 27, 0.35), PAPER, TERTIARY)
            } else {
                (SURFACE_MUTED, BORDER, TERTIARY, TERTIARY)
            }
        }
    };
    cb::Style {
        background: Background::Color(bg),
        icon_color,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 5.0.into(),
        },
        text_color: Some(text_color),
    }
}

/// Slim 4px overlay-feel vertical scrollbar direction (no chunky gray track).
pub fn slim_scrollbar_dir() -> Direction {
    Direction::Vertical(Scrollbar::new().width(6).scroller_width(4).margin(2))
}

/// Slim 4px overlay-feel horizontal scrollbar direction for multi-column overflow.
pub fn slim_h_scrollbar_dir() -> Direction {
    Direction::Horizontal(Scrollbar::new().width(6).scroller_width(4).margin(2))
}

/// Invisible-track slim scrollbar matching Ivory Tide's warm hairline aesthetic.
pub fn scrollable(_: &Theme, status: sc::Status) -> sc::Style {
    let v_alpha = match status {
        sc::Status::Active { .. } => 0.0,
        sc::Status::Hovered {
            is_vertical_scrollbar_hovered: true,
            ..
        } => 0.58,
        sc::Status::Hovered { .. } => 0.28,
        sc::Status::Dragged {
            is_vertical_scrollbar_dragged: true,
            ..
        } => 0.72,
        sc::Status::Dragged { .. } => 0.28,
    };
    let h_alpha = match status {
        sc::Status::Active { .. } => 0.0,
        sc::Status::Hovered {
            is_horizontal_scrollbar_hovered: true,
            ..
        } => 0.58,
        sc::Status::Hovered { .. } => 0.28,
        sc::Status::Dragged {
            is_horizontal_scrollbar_dragged: true,
            ..
        } => 0.72,
        sc::Status::Dragged { .. } => 0.28,
    };
    let mk_rail = |alpha: f32| Rail {
        background: None,
        border: Border::default(),
        scroller: Scroller {
            background: Background::Color(rgba(138, 134, 126, alpha)),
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
            background: Background::Color(CAPSULE_BTN),
            border: Border {
                color: BORDER,
                width: 1.0,
                radius: 999.0.into(),
            },
            shadow: SHADOW_CIRCLE,
            icon: INK,
        },
    }
}
