#![allow(dead_code)]

use iced::{
    Background, Border, Color, Shadow, Theme, Vector,
    theme::Palette,
    widget::{button, checkbox as cb, container, pick_list as pl, rule, text_input},
};

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

// ── Neutral surfaces & borders ──────────────────────────────────────────────
pub const CANVAS: Color = rgb(0xF5, 0xF6, 0xF8);
pub const SIDEBAR: Color = rgb(0xEC, 0xEF, 0xF3);
pub const SURFACE: Color = rgb(0xFF, 0xFF, 0xFF);
pub const SURFACE_MUTED: Color = rgb(0xF9, 0xFA, 0xFB);
pub const BORDER: Color = rgb(0xE2, 0xE6, 0xED);
pub const BORDER_STRONG: Color = rgb(0xCB, 0xD5, 0xE1);

// ── Typography ──────────────────────────────────────────────────────────────
pub const TEXT_PRIMARY: Color = rgb(0x11, 0x18, 0x27);
pub const TEXT_SECONDARY: Color = rgb(0x4B, 0x55, 0x63);
pub const TEXT_MUTED: Color = rgb(0x6B, 0x72, 0x80);

// ── Semantic accents ────────────────────────────────────────────────────────
pub const ACCENT: Color = rgb(0x25, 0x63, 0xEB);
pub const ACCENT_HOVER: Color = rgb(0x1D, 0x4E, 0xD8);
pub const ACCENT_PRESSED: Color = rgb(0x1E, 0x40, 0xAF);
pub const ACCENT_SOFT: Color = rgb(0xEF, 0xF6, 0xFF);

pub const SUCCESS: Color = rgb(0x15, 0x80, 0x3D);
pub const SUCCESS_SOFT: Color = rgb(0xEC, 0xFD, 0xF5);

pub const WARN: Color = rgb(0xB4, 0x53, 0x09);
pub const WARN_SOFT: Color = rgb(0xFF, 0xFB, 0xEB);

pub const DANGER: Color = rgb(0xDC, 0x26, 0x26);
pub const DANGER_SOFT: Color = rgb(0xFE, 0xF2, 0xF2);

// ── Floating dark toolbar (overlay / pin) ───────────────────────────────────
// Use opaque colors and zero-blur shadows to avoid iced_tiny_skia dirty-rect artifacts.
pub const FLOAT_BG: Color = rgb(0x18, 0x1C, 0x24);
pub const FLOAT_BORDER: Color = rgb(0x33, 0x3A, 0x47);
pub const FLOAT_TEXT: Color = rgb(0xF8, 0xFA, 0xFC);
pub const FLOAT_HOVER: Color = rgb(0x2A, 0x31, 0x3D);

const SHADOW_SUBTLE: Shadow = Shadow {
    color: Color::TRANSPARENT,
    offset: Vector::ZERO,
    blur_radius: 0.0,
};

const SHADOW_FLOAT: Shadow = Shadow {
    color: Color::TRANSPARENT,
    offset: Vector::ZERO,
    blur_radius: 0.0,
};

pub fn app_theme() -> Theme {
    Theme::custom(
        "Scano",
        Palette {
            background: CANVAS,
            text: TEXT_PRIMARY,
            primary: ACCENT,
            success: SUCCESS,
            warning: WARN,
            danger: DANGER,
        },
    )
}

pub fn pin_theme() -> Theme {
    Theme::custom(
        "ScanoPin",
        Palette {
            background: Color::TRANSPARENT,
            text: TEXT_PRIMARY,
            primary: ACCENT,
            success: SUCCESS,
            warning: WARN,
            danger: DANGER,
        },
    )
}

pub fn overlay_theme() -> Theme {
    Theme::custom(
        "ScanoOverlay",
        Palette {
            background: FLOAT_BG,
            text: FLOAT_TEXT,
            primary: ACCENT,
            success: SUCCESS,
            warning: WARN,
            danger: DANGER,
        },
    )
}

// ── Container styles ────────────────────────────────────────────────────────
pub fn canvas(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT_PRIMARY),
        background: Some(Background::Color(CANVAS)),
        ..Default::default()
    }
}

pub fn sidebar(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT_PRIMARY),
        background: Some(Background::Color(SIDEBAR)),
        ..Default::default()
    }
}

pub fn card(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT_PRIMARY),
        background: Some(Background::Color(SURFACE)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 10.0.into(),
        },
        shadow: SHADOW_SUBTLE,
        snap: true,
    }
}

pub fn card_muted(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT_PRIMARY),
        background: Some(Background::Color(SURFACE_MUTED)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

pub fn floating_bar(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(FLOAT_TEXT),
        background: Some(Background::Color(FLOAT_BG)),
        border: Border {
            color: FLOAT_BORDER,
            width: 1.0,
            radius: 10.0.into(),
        },
        shadow: SHADOW_FLOAT,
        snap: true,
    }
}

pub fn badge_accent(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(ACCENT),
        background: Some(Background::Color(ACCENT_SOFT)),
        border: Border {
            color: rgba(37, 99, 235, 0.22),
            width: 1.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}

pub fn badge_success(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(SUCCESS),
        background: Some(Background::Color(SUCCESS_SOFT)),
        border: Border {
            color: rgba(21, 128, 61, 0.22),
            width: 1.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}

pub fn badge_warn(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(WARN),
        background: Some(Background::Color(WARN_SOFT)),
        border: Border {
            color: rgba(180, 83, 9, 0.24),
            width: 1.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}

pub fn badge_neutral(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT_SECONDARY),
        background: Some(Background::Color(SIDEBAR)),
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
        text_color: Some(TEXT_SECONDARY),
        background: Some(Background::Color(SURFACE)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 8.0.into(),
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

// ── Button styles ───────────────────────────────────────────────────────────
pub fn btn_primary(_: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Active => (ACCENT, Color::WHITE),
        button::Status::Hovered => (ACCENT_HOVER, Color::WHITE),
        button::Status::Pressed => (ACCENT_PRESSED, Color::WHITE),
        button::Status::Disabled => (rgba(37, 99, 235, 0.45), rgba(255, 255, 255, 0.85)),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 7.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn btn_secondary(_: &Theme, status: button::Status) -> button::Style {
    let (bg, border_color, text_color) = match status {
        button::Status::Active => (SURFACE, BORDER, TEXT_PRIMARY),
        button::Status::Hovered => (SURFACE_MUTED, BORDER_STRONG, TEXT_PRIMARY),
        button::Status::Pressed => (SIDEBAR, BORDER_STRONG, TEXT_PRIMARY),
        button::Status::Disabled => (SURFACE_MUTED, BORDER, TEXT_MUTED),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 7.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn btn_ghost(_: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Active => (None, TEXT_SECONDARY),
        button::Status::Hovered => (Some(Background::Color(SIDEBAR)), TEXT_PRIMARY),
        button::Status::Pressed => (Some(Background::Color(BORDER)), TEXT_PRIMARY),
        button::Status::Disabled => (None, TEXT_MUTED),
    };
    button::Style {
        background: bg,
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 6.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn btn_danger(_: &Theme, status: button::Status) -> button::Style {
    let (bg, border_color, text_color) = match status {
        button::Status::Active => (DANGER_SOFT, rgba(220, 38, 38, 0.25), DANGER),
        button::Status::Hovered => (rgb(0xFE, 0xE2, 0xE2), rgba(220, 38, 38, 0.40), DANGER),
        button::Status::Pressed => (DANGER, DANGER, Color::WHITE),
        button::Status::Disabled => (SURFACE_MUTED, BORDER, TEXT_MUTED),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 7.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn btn_nav(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        if active {
            let bg = match status {
                button::Status::Pressed => SURFACE_MUTED,
                _ => SURFACE,
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: ACCENT,
                border: Border {
                    color: BORDER,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                shadow: SHADOW_SUBTLE,
                snap: true,
            }
        } else {
            let (bg, text_color) = match status {
                button::Status::Active => (None, TEXT_SECONDARY),
                button::Status::Hovered => (Some(Background::Color(rgb(0xE2, 0xE7, 0xEE))), TEXT_PRIMARY),
                button::Status::Pressed => (Some(Background::Color(rgb(0xD8, 0xDF, 0xE8))), TEXT_PRIMARY),
                button::Status::Disabled => (None, TEXT_MUTED),
            };
            button::Style {
                background: bg,
                text_color,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 8.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        }
    }
}

pub fn btn_toolbar(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (bg, text_color) = if active {
            match status {
                button::Status::Hovered => (Some(Background::Color(ACCENT_HOVER)), Color::WHITE),
                button::Status::Pressed => (Some(Background::Color(ACCENT_PRESSED)), Color::WHITE),
                button::Status::Disabled => (Some(Background::Color(rgba(37, 99, 235, 0.45))), rgba(255, 255, 255, 0.7)),
                button::Status::Active => (Some(Background::Color(ACCENT)), Color::WHITE),
            }
        } else {
            match status {
                button::Status::Active => (None, FLOAT_TEXT),
                button::Status::Hovered => (Some(Background::Color(FLOAT_HOVER)), Color::WHITE),
                button::Status::Pressed => (Some(Background::Color(rgba(255, 255, 255, 0.20))), Color::WHITE),
                button::Status::Disabled => (None, rgba(248, 250, 252, 0.45)),
            }
        };
        button::Style {
            background: bg,
            text_color,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn btn_toolbar_accent(_: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Active => (ACCENT, Color::WHITE),
        button::Status::Hovered => (ACCENT_HOVER, Color::WHITE),
        button::Status::Pressed => (ACCENT_PRESSED, Color::WHITE),
        button::Status::Disabled => (rgba(37, 99, 235, 0.45), rgba(255, 255, 255, 0.75)),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 6.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

// ── Input / PickList / Checkbox styles ──────────────────────────────────────
pub fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let (bg, border_color, border_width) = match status {
        text_input::Status::Active => (SURFACE, BORDER, 1.0),
        text_input::Status::Hovered => (SURFACE, BORDER_STRONG, 1.0),
        text_input::Status::Focused { .. } => (SURFACE, ACCENT, 1.5),
        text_input::Status::Disabled => (SURFACE_MUTED, BORDER, 1.0),
    };
    text_input::Style {
        background: Background::Color(bg),
        border: Border {
            color: border_color,
            width: border_width,
            radius: 7.0.into(),
        },
        icon: TEXT_MUTED,
        placeholder: TEXT_MUTED,
        value: TEXT_PRIMARY,
        selection: rgba(37, 99, 235, 0.22),
    }
}

pub fn pick_list(_: &Theme, status: pl::Status) -> pl::Style {
    let (border_color, border_width) = match status {
        pl::Status::Active => (BORDER, 1.0),
        pl::Status::Hovered => (BORDER_STRONG, 1.0),
        pl::Status::Opened { .. } => (ACCENT, 1.5),
    };
    pl::Style {
        text_color: TEXT_PRIMARY,
        placeholder_color: TEXT_MUTED,
        handle_color: TEXT_SECONDARY,
        background: Background::Color(SURFACE),
        border: Border {
            color: border_color,
            width: border_width,
            radius: 7.0.into(),
        },
    }
}

pub fn checkbox(_: &Theme, status: cb::Status) -> cb::Style {
    let (bg, border_color, icon_color, text_color) = match status {
        cb::Status::Active { is_checked } => {
            if is_checked {
                (ACCENT, ACCENT, Color::WHITE, TEXT_PRIMARY)
            } else {
                (SURFACE, BORDER_STRONG, Color::WHITE, TEXT_PRIMARY)
            }
        }
        cb::Status::Hovered { is_checked } => {
            if is_checked {
                (ACCENT_HOVER, ACCENT_HOVER, Color::WHITE, TEXT_PRIMARY)
            } else {
                (SURFACE_MUTED, ACCENT, Color::WHITE, TEXT_PRIMARY)
            }
        }
        cb::Status::Disabled { is_checked } => {
            if is_checked {
                (rgba(37, 99, 235, 0.45), rgba(37, 99, 235, 0.45), Color::WHITE, TEXT_MUTED)
            } else {
                (SURFACE_MUTED, BORDER, TEXT_MUTED, TEXT_MUTED)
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
