use crate::{Action, Action::*, Msg, overlay::{Pane, Sheet}, theme};
use iced::{
    Background, Border, Center, Color, Element, Fill, Padding, Point, Size, Task, mouse,
    widget::{button, column, container, mouse_area, row, text},
    window,
};
use image::RgbaImage;
use std::{path::PathBuf, time::{SystemTime, UNIX_EPOCH}};

const BAR: f32 = 40.;
const BORDER_W: f32 = 2.;

fn bar_sep<'a>() -> Element<'a, Msg> {
    container(text(""))
        .width(1)
        .height(14)
        .style(|_| container::Style {
            background: Some(Background::Color(theme::FLOAT_BORDER)),
            ..Default::default()
        })
        .into()
}

fn image_frame_style(_: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(theme::SURFACE)),
        border: Border {
            color: theme::BORDER_STRONG,
            width: 1.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    }
}

impl Pane {
    fn scaled(&self) -> Size {
        Size::new(self.size.width * self.zoom, self.size.height * self.zoom)
    }
    fn window_size(&self) -> Size {
        let s = self.scaled();
        Size::new(
            (s.width + BORDER_W).max(460.).ceil(),
            s.height.ceil() + BAR + BORDER_W,
        )
    }
    pub fn pin(&mut self) -> Task<Msg> {
        let [x, y, w, h] = self.region.unwrap();
        self.screen = None;
        self.dimmed = None;
        self.size = Size::new(w as _, h as _);
        self.region = Some([0, 0, w, h]);
        let (id, open) =
            window::open(window::Settings {
                    decorations: false,
                    resizable: false,
                    level: window::Level::AlwaysOnTop,
                    size: self.window_size(),
                    position: window::Position::Specific(Point::new(x as _,
                            (y as f32 - BAR).max(0.))),
                    ..Default::default()
                });
        self.id = id;
        open.discard()
    }
    pub fn zoom(&mut self, delta: f32) -> Task<Msg> {
        self.zoom = (self.zoom + delta.signum() * 0.1).clamp(0.5, 3.);
        window::resize(self.id, self.window_size())
    }
    pub fn pin_view(&self) -> Element<'_, Msg> {
        let is_original = self.sheet.as_ref().is_some_and(Sheet::original);
        let tb = |label: &'static str, action: Action, active: bool| {
            button(text(label).size(12))
                .padding(Padding::from([5, 8]))
                .style(theme::btn_toolbar(active))
                .on_press(Msg::Do(self.id, action))
        };
        let muted_float = Color::from_rgba(
            theme::FLOAT_TEXT.r,
            theme::FLOAT_TEXT.g,
            theme::FLOAT_TEXT.b,
            0.72,
        );
        let grip = mouse_area(
            container(text("⠿").size(13).color(muted_float))
                .padding(Padding::from([0, 6]))
                .width(Fill)
                .height(Fill)
                .align_y(Center),
        )
        .on_press(Msg::Do(self.id, Drag))
        .interaction(mouse::Interaction::Grab);

        let zoom_pct = format!("{}%", (self.zoom * 100.0).round() as u32);
        let bar = container(
            row![
                grip,
                tb("对比原文", Compare, is_original),
                tb("复制译文", CopyText, false),
                tb("复制图片", CopyImage, false),
                tb("另存", Save, false),
                bar_sep(),
                text(zoom_pct).size(12).color(muted_float),
                bar_sep(),
                tb("关闭", Close, false),
            ]
            .spacing(4)
            .height(Fill)
            .align_y(Center),
        )
        .width(Fill)
        .height(BAR)
        .padding(Padding::from([4, 6]))
        .style(theme::floating_bar);

        let size = self.scaled();
        let framed = container(
            container(self.canvas().width(size.width).height(size.height))
                .padding(1)
                .style(image_frame_style),
        )
        .width(Fill)
        .center_x(Fill);

        container(column![bar, framed].width(Fill).height(Fill))
            .width(Fill)
            .height(Fill)
            .style(theme::canvas)
            .into()
    }
}
pub fn save(image: &RgbaImage) -> Result<PathBuf, String> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("缺少 HOME")?);
    let pictures = home.join("Pictures");
    let dir = if pictures.is_dir() { pictures } else { home };
    let stamp =
        SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e|
                        e.to_string())?.as_nanos();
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
    fn zoom_limits_and_independent_windows() {
        let img = Arc::new(RgbaImage::new(100, 50));
        let mut first =
            Pane::new(window::Id::unique(), img.clone(), false, 0);
        let second = Pane::new(window::Id::unique(), img, false, 0);
        for _ in 0..40 { let _ = first.zoom(1.); }
        assert_eq!(first.scaled(),Size::new(300.,150.));
        for _ in 0..40 { let _ = first.zoom(-1.); }
        assert_eq!(first.scaled(),Size::new(50.,25.));
        assert_eq!(second.zoom,1.);
    }

    #[test]
    fn reverse_selection_and_compare() {
        let img = Arc::new(RgbaImage::new(100, 50));
        let mut pane = Pane::new(window::Id::unique(), img.clone(), false, 0);
        let bbox = RectF { x: 0., y: 0., w: 30., h: 12. };
        let mut paragraphs =
            cluster_lines_to_paragraphs(vec![OcrLine{bbox,text:"abc".into(),confidence:1.}],
                &img);
        paragraphs[0].translated_text = "甲乙丙".into();
        paragraphs[0].glyph_hitboxes =
            (0..3).map(|i|
                        CharHitBox {
                            byte_range: i * 3..i * 3 + 3,
                            rect: RectF { x: i as f32 * 10., w: 10., ..bbox },
                            line_index: 0,
                        }).collect();
        let session =
            TranslationOverlaySession {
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
        pane.sheet =
            Some(crate::overlay::Sheet::new(Box::new(crate::pipeline::Document::new(session,
                            vec![None]))));
        pane.region = Some([0, 0, 100, 50]);
        pane.pointer(Down(Point::new(23., 3.)));
        pane.pointer(Up(Point::new(13., 3.)));
        let sheet = pane.sheet.as_mut().unwrap();
        assert_eq!(sheet.copy(CopySelection).as_deref(),Some("乙丙"));
        sheet.toggle();
        assert!(sheet.original());
        assert_eq!(sheet.copy(CopySource).as_deref(),Some("abc"));
    }
}
