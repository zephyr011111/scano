use crate::{
    Action,
    Action::*,
    Msg,
    icons::{Icon, icon},
    overlay::{Pane, Sheet},
    theme,
};
use iced::{
    Background, Border, Center, Color, Element, Fill, Padding, Point, Shadow, Size, Task,
    Vector, mouse,
    widget::{button, column, container, mouse_area, row, stack, text, tooltip},
    window,
};
use image::RgbaImage;
use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

/// Transparent outer shadow gutter wide enough that a 10px blur shadow never
/// clips sharply against the transparent Wayland/Win32 window bounds.
const SHADOW_PAD: f32 = 16.;
const BAR_GAP: f32 = 8.;
const BAR_H: f32 = 36.;
const BAR_SHADOW_PAD: f32 = 12.;
#[cfg(test)]
const BAR_SLOT: f32 = BAR_GAP + BAR_H + BAR_SHADOW_PAD;
const MIN_BAR_W: f32 = 348.;

/// PixPin-style borderless pin frame:
/// - Focused: soft configurable colored glow shadow.
/// - Unfocused: subtle natural elevation shadow (no harsh clipping or muddy corners).
/// - Hairline border is drawn *above* the rounded image inside `OverlayCanvas` so
///   anti-aliased image corners are crisply sealed with zero dark halo.
fn image_frame_style(
    focused: bool,
    shadow_rgb: (u8, u8, u8),
    corner_radius: f32,
) -> impl Fn(&iced::Theme) -> container::Style {
    let (r, g, b) = shadow_rgb;
    move |_| container::Style {
        text_color: None,
        background: None,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: corner_radius.into(),
        },
        shadow: if focused {
            Shadow {
                color: theme::rgba(r, g, b, 0.65),
                offset: Vector::new(0.0, 0.0),
                blur_radius: 10.0,
            }
        } else {
            Shadow {
                color: theme::rgba(0, 0, 0, 0.42),
                offset: Vector::new(0.0, 2.0),
                blur_radius: 10.0,
            }
        },
        snap: true,
    }
}

fn pin_icon_btn<'a>(
    id: window::Id,
    kind: Icon,
    label: &'static str,
    action: Action,
    active: bool,
    alpha: f32,
    ui_scale: f32,
) -> Element<'a, Msg> {
    let fg = theme::scale_alpha(
        if active { theme::FLOAT_ACTIVE_TEXT } else { theme::FLOAT_GLYPH },
        alpha,
    );
    let pad = Padding::from([(6.0 * ui_scale).round(), (7.0 * ui_scale).round()]);
    let btn = if matches!(action, Close) {
        button(icon(kind, 13.5 * ui_scale, fg))
            .padding(pad)
            .style(theme::btn_icon_close_capsule_alpha(alpha))
            .on_press(Msg::Do(id, action))
    } else {
        button(icon(kind, 13.5 * ui_scale, fg))
            .padding(pad)
            .style(theme::btn_icon_capsule_alpha(active, alpha))
            .on_press(Msg::Do(id, action))
    };
    theme::tip(btn, label, tooltip::Position::Top, 6.0)
}

fn capsule_sep<'a>(alpha: f32, ui_scale: f32) -> Element<'a, Msg> {
    container(text(""))
        .width(1)
        .height((14.0 * ui_scale).round())
        .style(move |_| container::Style {
            background: Some(Background::Color(theme::scale_alpha(
                theme::FLOAT_DIVIDER,
                alpha,
            ))),
            ..Default::default()
        })
        .into()
}

fn resize_window(id: window::Id, next: Size) -> Task<Msg> {
    // Relax bounds, request resize, then re-lock bounds in strict order so
    // `min <= max` always holds and the patched `iced_winit` updates the
    // viewport/surface immediately on Wayland (both shrink and grow).
    window::set_min_size(id, Some(Size::new(1., 1.)))
        .chain(window::set_max_size(id, None))
        .chain(window::resize(id, next))
        .chain(window::set_min_size(id, Some(next)))
        .chain(window::set_max_size(id, Some(next)))
}

impl Pane {
    fn scaled_phys(&self) -> (f32, f32) {
        (
            (self.size.width * self.zoom).round().max(1.),
            (self.size.height * self.zoom).round().max(1.),
        )
    }

    fn scaled(&self) -> Size {
        let sf = self.scale_factor.max(0.5);
        let (w_px, h_px) = self.scaled_phys();
        Size::new(w_px / sf, h_px / sf)
    }

    fn bar_slot(&self) -> f32 {
        let sc = self.ui_scale.clamp(0.75, 1.5);
        BAR_GAP + (BAR_H * sc).round() + BAR_SHADOW_PAD
    }

    /// Computes exact physical-pixel window dimensions and integer physical `(left, top)`
    /// origin for the screenshot frame so fractional DPIs (125%/150%/175%) stay strictly 1:1.
    fn window_metrics_phys(&self) -> (f32, f32, f32, f32) {
        let sf = self.scale_factor.max(0.5);
        let sc = self.ui_scale.clamp(0.75, 1.5);
        let (img_w_px, img_h_px) = self.scaled_phys();
        let pad_px = (SHADOW_PAD * sf).round();
        let min_bar_px = (MIN_BAR_W * sc * sf).ceil();
        let bar_slot_px = (self.bar_slot() * sf).ceil();
        let win_w_px = (img_w_px + pad_px * 2.0).max(min_bar_px + pad_px * 2.0);
        let win_h_px = img_h_px + pad_px + bar_slot_px;
        let left_px = ((win_w_px - img_w_px) * 0.5).floor();
        let top_px = pad_px;
        (win_w_px, win_h_px, left_px, top_px)
    }

    pub fn set_ui_scale(&mut self, ui_scale: f32) -> Task<Msg> {
        let next = ui_scale.clamp(0.75, 1.5);
        if (self.ui_scale - next).abs() < 0.001 {
            return Task::none();
        }
        self.ui_scale = next;
        if self.screen.is_none() {
            resize_window(self.id, self.window_size())
        } else {
            Task::none()
        }
    }

    fn window_size(&self) -> Size {
        let sf = self.scale_factor.max(0.5);
        let (win_w_px, win_h_px, _, _) = self.window_metrics_phys();
        Size::new(win_w_px / sf, win_h_px / sf)
    }

    pub fn set_hovered(&mut self, hovered: bool) -> Task<Msg> {
        if hovered && !self.hovered && !self.engine_menu_open && !self.loading {
            self.trigger_toolbar_anim(true);
        }
        self.hovered = hovered;
        Task::none()
    }

    pub fn refresh_scaled(&mut self) {
        if let Some(sheet) = &mut self.sheet {
            sheet.prepare_scaled(self.zoom);
        }
    }

    pub fn set_scale_factor(&mut self, factor: f32) -> Task<Msg> {
        let factor = factor.max(0.5);
        if (self.scale_factor - factor).abs() < 0.001 {
            return Task::none();
        }
        self.scale_factor = factor;
        if self.screen.is_none() {
            resize_window(self.id, self.window_size())
        } else {
            Task::none()
        }
    }

    pub fn open_pinned(
        region: [u32; 4],
        sheet: Option<Sheet>,
        index: usize,
        ocr: bool,
        scale_factor: f32,
        ui_scale: f32,
        origin_phys: (i32, i32),
    ) -> (Self, Task<window::Id>) {
        let mut pinned = Self::empty_pinned(region, sheet, index, ocr, scale_factor);
        pinned.ui_scale = ui_scale.clamp(0.75, 1.5);
        let [x, y, _, _] = region;
        let sf = pinned.scale_factor.max(0.5);
        let (win_w_px, win_h_px, left_px, top_px) = pinned.window_metrics_phys();
        let win = Size::new(win_w_px / sf, win_h_px / sf);
        let (id, open) = window::open(window::Settings {
            #[cfg(target_os = "linux")]
            platform_specific: window::settings::PlatformSpecific {
                application_id: "scano".into(),
                ..Default::default()
            },
            decorations: false,
            transparent: true,
            resizable: true,
            level: window::Level::AlwaysOnTop,
            icon: crate::app_window_icon(),
            size: win,
            min_size: Some(win),
            max_size: Some(win),
            position: window::Position::Specific(Point::new(
                ((origin_phys.0 + x as i32) as f32 - left_px) / sf,
                ((origin_phys.1 + y as i32) as f32 - top_px) / sf,
            )),
            ..Default::default()
        });
        pinned.id = id;
        (pinned, open)
    }

    pub fn clone_for_pin(&self, ui_scale: f32) -> (Self, Task<window::Id>) {
        Self::open_pinned(
            self.region.unwrap(),
            self.sheet.clone(),
            self.index,
            self.ocr,
            self.scale_factor,
            ui_scale,
            (0, 0),
        )
    }

    pub fn zoom(&mut self, delta: f32) -> Task<Msg> {
        let prev = self.window_size();
        let next_zoom = ((self.zoom + delta.signum() * 0.1) * 10.0).round() / 10.0;
        self.zoom = next_zoom.clamp(0.5, 3.0);
        self.refresh_scaled();
        let next = self.window_size();
        if next == prev {
            Task::none()
        } else {
            resize_window(self.id, next)
        }
    }

    /// PixPin-style pin view:
    /// - When unhovered, the screenshot floats cleanly with a 1px border (the reserved
    ///   bottom slot is completely transparent on Linux Wayland, collapsed on Windows).
    /// - Clicking/dragging any blank area of the image moves the window; dragging over
    ///   translated text selects it.
    /// - When hovered, a compact dark vector-icon capsule appears *below* the image
    ///   so it never covers a single translated word.
    pub fn pin_view<'a>(
        &'a self,
        shadow_color: &str,
        corner_radius: u8,
        profile: &'a str,
        engines: Vec<(String, bool)>,
    ) -> Element<'a, Msg> {
        let sf = self.scale_factor.max(0.5);
        let size = self.scaled();
        let (_, _, left_px, top_px) = self.window_metrics_phys();
        let shadow_rgb = theme::parse_hex_rgb(shadow_color).unwrap_or((0x1D, 0x4E, 0xD8));
        let radius = corner_radius.min(24) as f32;
        let border_color = if self.focused {
            theme::rgba(shadow_rgb.0, shadow_rgb.1, shadow_rgb.2, 0.45)
        } else {
            theme::rgba(0, 0, 0, 0.14)
        };
        let framed = container(
            self.canvas_with_frame(radius, Some(border_color))
                .width(size.width)
                .height(size.height),
        )
            .width(size.width)
            .height(size.height)
            .padding(0)
            .style(image_frame_style(self.focused, shadow_rgb, radius));
        let framed_row = container(framed).width(Fill).padding(Padding {
            top: top_px / sf,
            right: 0.0,
            bottom: 0.0,
            left: left_px / sf,
        });

        let show_bar = self.hovered || self.engine_menu_open || self.loading;
        let sc = self.ui_scale.clamp(0.75, 1.5);
        let bar_slot_h = self.bar_slot();
        let bar_slot: Element<'_, Msg> = if show_bar {
            let alpha = self.toolbar_anim.opacity.clamp(0.0, 1.0);
            let offset_y = self.toolbar_anim.offset_y * sc;
            let is_original = self.sheet.as_ref().is_some_and(Sheet::original);
            let muted = theme::scale_alpha(theme::TEXT_MUTED, alpha);
            let grip = mouse_area(
                container(icon(Icon::Grip, 13.0 * sc, muted))
                    .padding(Padding::from([(4.0 * sc).round(), (4.0 * sc).round()])),
            )
            .on_press(Msg::Do(self.id, Drag))
            .interaction(mouse::Interaction::Grab);

            let engine_label = if self.loading {
                "翻译中…".to_string()
            } else {
                let short = crate::popup::source_short_label(profile);
                if self.sheet.as_ref().is_some_and(|s| s.doc.ocr_offline) {
                    format!("离线/{short}")
                } else {
                    short.to_string()
                }
            };
            let switch_action = if engines.len() > 1 {
                ToggleEngineMenu
            } else {
                Switch
            };
            let sw_fg = theme::scale_alpha(
                if self.engine_menu_open {
                    theme::FLOAT_ACTIVE_TEXT
                } else {
                    theme::FLOAT_TEXT
                },
                alpha,
            );
            let switch_btn = theme::tip(
                button(
                    row![
                        text(engine_label).size((11.5 * sc).round()).color(sw_fg),
                        icon(Icon::ChevronDown, 10.5 * sc, sw_fg),
                    ]
                    .spacing((3.0 * sc).round())
                    .align_y(Center),
                )
                .padding(Padding::from([(4.0 * sc).round(), (7.0 * sc).round()]))
                .style(theme::btn_icon_capsule_alpha(self.engine_menu_open, alpha))
                .on_press(Msg::Do(self.id, switch_action)),
                "切换翻译源",
                tooltip::Position::Top,
                6.0,
            );

            let mut items = row![
                grip,
                pin_icon_btn(
                    self.id,
                    Icon::Eye,
                    "切换原文/译文 (Space / 右键)",
                    Compare,
                    is_original,
                    alpha,
                    sc,
                ),
                switch_btn,
                capsule_sep(alpha, sc),
                pin_icon_btn(
                    self.id,
                    Icon::Copy,
                    if is_original { "复制原文" } else { "复制译文" },
                    if is_original { CopySource } else { CopyText },
                    false,
                    alpha,
                    sc,
                ),
                pin_icon_btn(self.id, Icon::Image, "复制图片", CopyImage, false, alpha, sc),
                pin_icon_btn(self.id, Icon::Save, "另存为 PNG", Save, false, alpha, sc),
                pin_icon_btn(self.id, Icon::ExternalLink, "打开主窗口", ToPopup, false, alpha, sc),
            ]
            .spacing((2.0 * sc).round())
            .align_y(Center);

            if (self.zoom - 1.0).abs() >= 0.01 {
                let pct = format!("{}%", (self.zoom * 100.0).round() as u32);
                items = items.push(capsule_sep(alpha, sc)).push(
                    container(text(pct).size((11.0 * sc).round()).color(muted))
                        .padding(Padding::from([0.0, (4.0 * sc).round()])),
                );
            }
            items = items.push(capsule_sep(alpha, sc)).push(pin_icon_btn(
                self.id,
                Icon::Close,
                "关闭 (Esc / 双击)",
                Close,
                false,
                alpha,
                sc,
            ));

            let capsule = container(items)
                .padding(Padding::from([(4.0 * sc).round(), (8.0 * sc).round()]))
                .style(theme::floating_capsule_alpha(alpha));

            let top_pad = (BAR_GAP + offset_y).max(0.0);
            let bot_pad = (BAR_SHADOW_PAD - offset_y).max(0.0);
            container(capsule)
                .width(Fill)
                .height(bar_slot_h)
                .padding(Padding {
                    top: top_pad,
                    right: 0.0,
                    bottom: bot_pad,
                    left: 0.0,
                })
                .align_x(Center)
                .align_y(Center)
                .into()
        } else {
            container(text(""))
                .width(Fill)
                .height(bar_slot_h)
                .into()
        };

        let base = container(column![framed_row, bar_slot].width(Fill))
            .width(Fill)
            .height(Fill);

        let content: Element<'_, Msg> = if self.engine_menu_open && engines.len() > 1 {
            let id = self.id;
            let menu_box = theme::engine_menu(engines, (148.0 * sc).round(), move |idx| Msg::Do(id, SelectEngine(idx)));
            let menu_overlay = container(menu_box)
                .width(Fill)
                .height(Fill)
                .padding(Padding {
                    top: 0.0,
                    right: 0.0,
                    bottom: bar_slot_h + 6.0,
                    left: 0.0,
                })
                .align_x(Center)
                .align_y(iced::alignment::Vertical::Bottom);
            stack![base, menu_overlay].width(Fill).height(Fill).into()
        } else {
            base.into()
        };

        mouse_area(content)
            .on_enter(Msg::Do(self.id, Hover(true)))
            .on_exit(Msg::Do(self.id, Hover(false)))
            .into()
    }
}

pub fn default_save_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default();
    if home.as_os_str().is_empty() {
        return home;
    }
    let pictures = home.join("Pictures");
    if pictures.is_dir() {
        pictures.join("Scano")
    } else {
        home.join("Scano")
    }
}

pub fn save(image: &RgbaImage, custom_dir: &str) -> Result<PathBuf, String> {
    let trimmed = custom_dir.trim();
    let dir = if !trimmed.is_empty() {
        PathBuf::from(trimmed)
    } else {
        let d = default_save_dir();
        if d.as_os_str().is_empty() {
            return Err("缺少用户主目录环境变量".into());
        }
        d
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建保存目录：{e}"))?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let path = dir.join(format!("scano-{stamp}.png"));
    image.save(&path).map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scano_core::{layout::cluster_lines_to_paragraphs, model::*};
    use std::sync::Arc;

    #[test]
    fn window_size_tracks_zoom_and_hidpi() {
        let img = Arc::new(RgbaImage::new(500, 400));
        let mut pane = Pane::new(window::Id::unique(), img, false, 0);
        pane.screen = None;
        let pad_x = SHADOW_PAD * 2.0;
        let slot = SHADOW_PAD + BAR_SLOT;
        assert_eq!(pane.window_size(), Size::new(500. + pad_x, 400. + slot));

        pane.zoom = 0.6;
        assert_eq!(pane.scaled(), Size::new(300., 240.));
        assert_eq!(pane.window_size(), Size::new(300_f32.max(MIN_BAR_W) + pad_x, 240. + slot));

        let _ = pane.set_scale_factor(2.0);
        pane.zoom = 1.0;
        assert_eq!(pane.scaled(), Size::new(250., 200.));
        assert_eq!(pane.window_size(), Size::new(250_f32.max(MIN_BAR_W) + pad_x, 200. + slot));

        pane.zoom = 0.4;
        assert_eq!(pane.scaled(), Size::new(100., 80.));
        assert_eq!(pane.window_size(), Size::new(MIN_BAR_W + pad_x, 80. + slot));

        // Fractional DPI (125% / 150% / 175%) with odd source dimensions must keep exact
        // integer physical pixel origin and 1:1 physical image size.
        let odd_img = Arc::new(RgbaImage::new(501, 333));
        for sf in [1.25_f32, 1.5_f32, 1.75_f32] {
            let mut p = Pane::new(window::Id::unique(), odd_img.clone(), false, 0);
            p.screen = None;
            let _ = p.set_scale_factor(sf);
            let s = p.scaled();
            let (win_w_px, _win_h_px, left_px, top_px) = p.window_metrics_phys();
            assert!((s.width * sf - 501.0).abs() < 0.001);
            assert!((s.height * sf - 333.0).abs() < 0.001);
            assert_eq!(left_px.fract(), 0.0);
            assert_eq!(top_px.fract(), 0.0);
            assert!(left_px + 501.0 <= win_w_px);
        }
    }

    #[test]
    fn zoom_limits_and_independent_windows() {
        let img = Arc::new(RgbaImage::new(100, 50));
        let mut first = Pane::new(window::Id::unique(), img.clone(), false, 0);
        let second = Pane::new(window::Id::unique(), img, false, 0);
        for _ in 0..40 {
            let _ = first.zoom(1.);
        }
        assert_eq!(first.scaled(), Size::new(300., 150.));
        for _ in 0..40 {
            let _ = first.zoom(-1.);
        }
        assert_eq!(first.scaled(), Size::new(50., 25.));
        assert_eq!(second.zoom, 1.);
    }

    #[test]
    fn reverse_selection_and_compare() {
        let img = Arc::new(RgbaImage::new(100, 50));
        let mut pane = Pane::new(window::Id::unique(), img.clone(), false, 0);
        let bbox = RectF {
            x: 0.,
            y: 0.,
            w: 30.,
            h: 12.,
        };
        let mut paragraphs = cluster_lines_to_paragraphs(
            vec![OcrLine {
                bbox,
                text: "abc".into(),
                confidence: 1.,
            }],
            &img,
        );
        paragraphs[0].translated_text = "甲乙丙".into();
        paragraphs[0].glyph_hitboxes = (0..3)
            .map(|i| CharHitBox {
                byte_range: i * 3..i * 3 + 3,
                rect: RectF {
                    x: i as f32 * 10.,
                    w: 10.,
                    ..bbox
                },
                line_index: 0,
            })
            .collect();
        let session = TranslationOverlaySession {
            original_image: img.clone(),
            inpainted_image: img.clone(),
            rendered_image: img,
            image_width: 100,
            image_height: 50,
            dpi_scale: 1.,
            paragraphs,
            selection: None,
            view_mode: OverlayViewMode::Translated,
        };
        pane.sheet = Some(crate::overlay::Sheet::new(Box::new(
            crate::pipeline::Document::new(session, vec![None]),
        )));
        pane.region = Some([0, 0, 100, 50]);
        pane.pointer(Down(Point::new(23., 3.)));
        pane.pointer(Up(Point::new(13., 3.)));
        let sheet = pane.sheet.as_mut().unwrap();
        assert_eq!(sheet.copy(CopySelection).as_deref(), Some("乙丙"));
        pane.clear_selection();
        assert!(pane.sheet.as_ref().unwrap().copy(CopySelection).is_none());
        let sheet = pane.sheet.as_mut().unwrap();
        sheet.toggle();
        assert!(sheet.original());
        assert_eq!(sheet.copy(CopySource).as_deref(), Some("abc"));
        // Original mode also supports character-level selection and copy.
        pane.pointer(Down(Point::new(2., 3.)));
        pane.pointer(Up(Point::new(15., 3.)));
        assert_eq!(pane.sheet.as_ref().unwrap().copy(CopySelection).as_deref(), Some("ab"));
        assert_eq!(
            crate::pipeline::normalize_cjk_punctuation("[轻柔夜灯】开启(测试),好用? [1]"),
            "【轻柔夜灯】开启（测试），好用？ [1]"
        );
    }

    #[test]
    fn pin_shadow_color_and_focus_state() {
        assert_eq!(theme::parse_hex_rgb("#3B82F6"), Some((0x3B, 0x82, 0xF6)));
        assert_eq!(theme::parse_hex_rgb("22c55e"), Some((0x22, 0xC5, 0x5E)));
        assert_eq!(theme::parse_hex_rgb("bad"), None);
        assert_eq!(theme::normalize_hex_rgb("3b82f6").as_deref(), Some("#3B82F6"));

        let t = theme::pin_theme();
        let focused_style = image_frame_style(true, (0x3B, 0x82, 0xF6), 8.0)(&t);
        let unfocused_style = image_frame_style(false, (0x3B, 0x82, 0xF6), 8.0)(&t);
        assert!(focused_style.shadow.color.b > focused_style.shadow.color.r);
        assert!((unfocused_style.shadow.color.r - unfocused_style.shadow.color.b).abs() < 0.08);
    }
}
