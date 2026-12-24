//! Unified design tokens, widget styles, and shared UI primitives (**Ivory Tide**).
//!
//! Warm ivory paper (`#FAF8F3`), unified system sans-serif typography,
//! soft state slivers (powder blue / terracotta blush / sand), and translucent-white
//! floating capsules holding one solid ink (`#1F1E1B`) circle.

use iced::{
    Background, Border, Center, Color, Element, Fill, Font, Gradient, Length, Padding, Radians,
    Shadow, Theme, Vector, font, gradient,
    overlay::menu,
    theme::Palette,
    widget::{
        button, checkbox as cb, column, container, mouse_area, pick_list as pl, row, rule,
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

// ── Ivory Tide Canvas & Paper (Light) ───────────────────────────────────────
pub const PAPER: Color = rgb(0xFA, 0xF8, 0xF3); // The only background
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
/// and soft drop shadow when using custom window chrome (Win10 / Linux Wayland).
pub fn window_frame(_: &Theme) -> container::Style {
    let custom = uses_custom_window_chrome();
    container::Style {
        text_color: Some(INK),
        background: Some(Background::Color(PAPER)),
        border: Border {
            color: if custom { BORDER_STRONG } else { Color::TRANSPARENT },
            width: if custom { 1.0 } else { 0.0 },
            radius: if custom { 12.0.into() } else { 0.0.into() },
        },
        shadow: if custom {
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
    let custom = uses_custom_window_chrome();
    let inner = container(content)
        .width(Fill)
        .height(Fill)
        .padding(if custom { 1 } else { 0 })
        .style(window_frame);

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

// ── Input / PickList / Checkbox / Scrollable Styles ─────────────────────────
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
        selection: rgba(157, 185, 220, 0.42),
    }
}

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

// ── Shared UI Primitives ────────────────────────────────────────────────────

pub fn tip<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    label: impl Into<String>,
    position: tooltip::Position,
    gap: f32,
) -> Element<'a, M> {
    tooltip(
        content,
        container(text(label.into()).size(11).color(FLOAT_TEXT))
            .padding(Padding::from([3, 7]))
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
        let fg = if active { INK } else { FLOAT_TEXT };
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

/// Shared Ivory Tide history entry list used by both Popup history view and Settings history tab.
pub fn history_list<'a, M: Clone + 'a>(
    entries: &[&scano_core::history::HistoryEntry],
    max_src: usize,
    max_dst: usize,
    on_click: Option<impl Fn(String) -> M>,
) -> Element<'a, M> {
    let slivers = [Tide::Listening, Tide::Speaking, Tide::Idle];
    let mut list = column![].width(Fill);
    for (i, h) in entries.iter().enumerate() {
        let sliver = container(text(""))
            .width(3)
            .height(34)
            .style(tide_sliver(slivers[i % 3]));
        let mut text_col = column![
            text(collapse_and_clip(&h.source_text, max_src))
                .size(HISTORY_ITEM_SIZE)
                .color(INK),
        ]
        .spacing(4)
        .width(Fill);
        if let Some(r) = h.results.first() {
            text_col = text_col.push(
                text(format!("{} · {}", r.provider_name, collapse_and_clip(&r.translated_text, max_dst)))
                    .size(13)
                    .color(SECONDARY),
            );
        }
        let inner = row![sliver, text_col].spacing(14).align_y(Center).width(Fill);
        let item: Element<'a, M> = if let Some(ref handler) = on_click {
            button(inner)
                .width(Fill)
                .padding(Padding::from([14, 10]))
                .style(btn_row)
                .on_press(handler(h.source_text.clone()))
                .into()
        } else {
            container(inner)
                .width(Fill)
                .padding(Padding::from([14, 2]))
                .into()
        };
        list = list
            .push(item)
            .push(container(text("")).width(Fill).height(1).style(divider));
    }
    list.into()
}
