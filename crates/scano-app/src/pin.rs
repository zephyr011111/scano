use crate::{
    Action,
    Action::*,
    Msg,
    icons::{Icon, icon},
    overlay::{Pane, Sheet},
    theme,
};
use iced::{
    Background, Border, Center, Color, Element, Fill, Padding, Point, Size, Task, mouse,
    widget::{button, column, container, mouse_area, row, text, tooltip},
    window,
};
use image::RgbaImage;
use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const BORDER_W: f32 = 2.;
const BAR_GAP: f32 = 6.;
const BAR_H: f32 = 34.;
const BAR_SLOT: f32 = BAR_GAP + BAR_H;
const MIN_BAR_W: f32 = 236.;

fn image_frame_style(hovered: bool) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(theme::SURFACE)),
        border: Border {
            color: if hovered {
                theme::TIDE_LISTENING_DEEP
            } else {
                theme::FLOAT_BORDER
            },
            width: 1.0,
            radius: 0.0.into(),
        },
        snap: true,
        ..Default::default()
    }
}

fn tip<'a>(content: impl Into<Element<'a, Msg>>, label: &'static str) -> Element<'a, Msg> {
    tooltip(
        content,
        container(text(label).size(11).color(theme::FLOAT_TEXT))
            .padding(Padding::from([3, 7]))
            .style(theme::tooltip_box),
        tooltip::Position::Top,
    )
    .gap(6)
    .into()
}

fn pin_icon_btn<'a>(
    id: window::Id,
    kind: Icon,
    label: &'static str,
    action: Action,
    active: bool,
) -> Element<'a, Msg> {
    let fg = if active { theme::INK } else { theme::FLOAT_TEXT };
    let btn = button(icon(kind, 13.5, fg))
        .padding(Padding::from([5, 6]))
        .style(theme::btn_icon_capsule(active))
        .on_press(Msg::Do(id, action));
    tip(btn, label)
}

fn capsule_sep<'a>() -> Element<'a, Msg> {
    container(text(""))
        .width(1)
        .height(12)
        .style(|_| container::Style {
            background: Some(Background::Color(theme::FLOAT_BORDER)),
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
    fn scaled(&self) -> Size {
        let sf = self.scale_factor.max(0.5);
        Size::new(
            (self.size.width * self.zoom / sf).round().max(1.),
            (self.size.height * self.zoom / sf).round().max(1.),
        )
    }

    fn frame_width(&self) -> f32 {
        self.scaled().width + BORDER_W
    }

    fn show_bar_slot(&self) -> bool {
        cfg!(not(windows)) || self.hovered
    }

    fn window_size(&self) -> Size {
        let s = self.scaled();
        let fw = (s.width + BORDER_W).ceil();
        let fh = (s.height + BORDER_W).ceil();
        if self.show_bar_slot() {
            Size::new(fw.max(MIN_BAR_W), fh + BAR_SLOT)
        } else {
            Size::new(fw, fh)
        }
    }

    pub fn set_hovered(&mut self, hovered: bool) -> Task<Msg> {
        if self.hovered == hovered {
            return Task::none();
        }
        let prev = self.window_size();
        self.hovered = hovered;
        let next = self.window_size();
        if next != prev && self.screen.is_none() {
            resize_window(self.id, next)
        } else {
            Task::none()
        }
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

    pub fn clone_for_pin(&self) -> (Self, Task<Msg>) {
        let region = self.region.unwrap();
        let mut pinned = Self::empty_pinned(
            region,
            self.sheet.clone(),
            self.index,
            self.ocr,
            self.scale_factor,
        );
        let [x, y, _, _] = region;
        let sf = pinned.scale_factor.max(0.5);
        let win = pinned.window_size();
        let (id, open) = window::open(window::Settings {
            #[cfg(target_os = "linux")]
            platform_specific: window::settings::PlatformSpecific {
                application_id: "scano".into(),
                ..Default::default()
            },
            decorations: false,
            // DX12 DxgiFromHwnd only exposes CompositeAlphaMode::Opaque; keep
            // pin opaque on Windows to avoid alpha=0 black-flash artifacts.
            transparent: cfg!(not(windows)),
            resizable: true,
            level: window::Level::AlwaysOnTop,
            size: win,
            min_size: Some(win),
            max_size: Some(win),
            position: window::Position::Specific(Point::new(
                (x as f32 / sf).round(),
                (y as f32 / sf).round(),
            )),
            ..Default::default()
        });
        pinned.id = id;
        (pinned, open.discard())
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
    pub fn pin_view(&self) -> Element<'_, Msg> {
        let size = self.scaled();
        let frame_w = self.frame_width();
        let framed = container(self.canvas().width(size.width).height(size.height))
            .width(frame_w)
            .height(size.height + BORDER_W)
            .padding(1)
            .style(image_frame_style(self.hovered));

        let bar_slot: Element<'_, Msg> = if self.hovered {
            let is_original = self.sheet.as_ref().is_some_and(Sheet::original);
            let muted = Color::from_rgba(
                theme::FLOAT_TEXT.r,
                theme::FLOAT_TEXT.g,
                theme::FLOAT_TEXT.b,
                0.72,
            );
            let grip = mouse_area(
                container(icon(Icon::Grip, 13.0, muted)).padding(Padding::from([4, 4])),
            )
            .on_press(Msg::Do(self.id, Drag))
            .interaction(mouse::Interaction::Grab);

            let mut items = row![
                grip,
                pin_icon_btn(
                    self.id,
                    Icon::Eye,
                    "对比原文 (Space)",
                    Compare,
                    is_original,
                ),
                pin_icon_btn(self.id, Icon::Copy, "复制译文", CopyText, false),
                pin_icon_btn(self.id, Icon::Image, "复制图片", CopyImage, false),
                pin_icon_btn(self.id, Icon::Save, "另存为 PNG", Save, false),
            ]
            .spacing(2)
            .align_y(Center);

            if (self.zoom - 1.0).abs() >= 0.01 {
                let pct = format!("{}%", (self.zoom * 100.0).round() as u32);
                items = items.push(capsule_sep()).push(
                    container(text(pct).size(11).color(muted)).padding(Padding::from([0, 4])),
                );
            }
            items = items.push(capsule_sep()).push(pin_icon_btn(
                self.id,
                Icon::Close,
                "关闭 (Esc / 右键)",
                Close,
                false,
            ));

            let capsule = container(items)
                .padding(Padding::from([3, 8]))
                .style(theme::floating_capsule);

            container(capsule)
                .width(Fill)
                .height(BAR_SLOT)
                .padding(Padding {
                    top: BAR_GAP,
                    right: 0.0,
                    bottom: 0.0,
                    left: 0.0,
                })
                .align_x(Center)
                .align_y(Center)
                .into()
        } else {
            container(text(""))
                .width(Fill)
                .height(if self.show_bar_slot() { BAR_SLOT } else { 0.0 })
                .into()
        };

        let content = container(
            column![framed, bar_slot]
                .width(Fill)
                .align_x(Center),
        )
        .width(Fill)
        .height(Fill)
        .align_x(Center);

        mouse_area(content)
            .on_enter(Msg::Do(self.id, Hover(true)))
            .on_exit(Msg::Do(self.id, Hover(false)))
            .into()
    }
}

pub fn save(image: &RgbaImage) -> Result<PathBuf, String> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("缺少 HOME")?);
    let pictures = home.join("Pictures");
    let dir = if pictures.is_dir() { pictures } else { home };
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
        let slot = if cfg!(windows) { 0. } else { BAR_SLOT };
        assert_eq!(pane.window_size(), Size::new(502., 402. + slot));

        pane.zoom = 0.6;
        assert_eq!(pane.scaled(), Size::new(300., 240.));
        assert_eq!(pane.window_size(), Size::new(302., 242. + slot));

        let _ = pane.set_scale_factor(2.0);
        pane.zoom = 1.0;
        assert_eq!(pane.scaled(), Size::new(250., 200.));
        assert_eq!(pane.window_size(), Size::new(252., 202. + slot));

        pane.zoom = 0.4;
        assert_eq!(pane.scaled(), Size::new(100., 80.));
        let min_w = if cfg!(windows) { 102. } else { MIN_BAR_W };
        assert_eq!(pane.window_size(), Size::new(min_w, 82. + slot));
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
            hovered_para_id: None,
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
        sheet.toggle();
        assert!(sheet.original());
        assert_eq!(sheet.copy(CopySource).as_deref(), Some("abc"));
    }
}
