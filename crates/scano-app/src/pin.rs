use crate::{Action::*, Msg, overlay::Pane};
use iced::{
    Center, Element, Fill, Point, Size, Task, mouse, window,
    widget::{button, column, container, mouse_area, row, text},
};
use image::RgbaImage;
use std::{path::PathBuf, time::{SystemTime, UNIX_EPOCH}};

const BAR: f32 = 36.;
impl Pane {
    fn scaled(&self) -> Size {
        Size::new(self.size.width * self.zoom, self.size.height * self.zoom)
    }
    fn window_size(&self) -> Size {
        let s = self.scaled();
        Size::new(s.width.max(440.).ceil(), s.height.ceil() + BAR)
    }
    pub fn pin(&mut self) -> Task<Msg> {
        let [x, y, w, h] = self.region.unwrap();
        self.screen = None;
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
        let b =
            |label, a|
                button(text(label).size(14)).on_press(Msg::Do(self.id, a));
        let grip =
            mouse_area(container(text("⠿")).center_x(Fill).height(BAR)).on_press(Msg::Do(self.id,
                        Drag)).interaction(mouse::Interaction::Grab);
        let bar =
            row![grip,b("对比原文",Compare),b("复制译文",CopyText),b("复制图片",CopyImage),b("另存 PNG",Save),b("关闭",Close)].height(BAR).spacing(4).align_y(Center);
        let size = self.scaled();
        column![bar,container(self.canvas().width(size.width).height(size.height)).center_x(Fill)].into()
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
