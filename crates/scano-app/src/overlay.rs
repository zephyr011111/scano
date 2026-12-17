use crate::{Action, Action::*, Msg, pipeline::Document, theme};
use iced::{
    *,
    widget::{button, canvas, container, image::Handle, pin, responsive, row, stack, text},
};
use image::RgbaImage;
use scano_core::{layout::{hit_test, slice_selected_text}, model::*};
use std::sync::Arc;

const FLOAT_ERROR_TEXT: Color = Color {
    r: 0xFC as f32 / 255.0,
    g: 0xA5 as f32 / 255.0,
    b: 0xA5 as f32 / 255.0,
    a: 1.0,
};

fn toolbar_sep<'a>() -> Element<'a, Msg> {
    container(text(""))
        .width(1)
        .height(16)
        .style(|_| container::Style {
            background: Some(Background::Color(theme::FLOAT_BORDER)),
            ..Default::default()
        })
        .into()
}

fn handle(i: &RgbaImage) -> Handle {
    Handle::from_rgba(i.width(), i.height(), i.as_raw().clone())
}

fn crop(a: Point, b: Point, size: Size) -> Option<[u32; 4]> {
    fn axis(a: f32, b: f32, max: f32) -> Option<(u32, u32)> {
        let lo = a.min(b).clamp(0., max);
        let hi = a.max(b).clamp(0., max);
        (hi > lo).then(|| (lo as u32, hi.ceil() as u32 - lo as u32))
    }
    let (x, w) = axis(a.x, b.x, size.width)?;
    let (y, h) = axis(a.y, b.y, size.height)?;
    Some([x, y, w, h])
}

pub struct Sheet {
    pub doc: Box<Document>,
    original: Handle,
    rendered: Handle,
}
impl Sheet {
    pub fn new(doc: Box<Document>) -> Self {
        let s = &doc.session;
        Self {
            original: handle(&s.original_image),
            rendered: handle(&s.rendered_image),
            doc,
        }
    }
    pub fn original(&self) -> bool {
        self.doc.session.view_mode == OverlayViewMode::Original
    }
    pub fn image(&self) -> Arc<RgbaImage> {
        let s = &self.doc.session;
        if self.original() {
            s.original_image.clone()
        } else { s.rendered_image.clone() }
    }
    pub fn toggle(&mut self) {
        self.doc.session.view_mode =
            if self.original() {
                OverlayViewMode::Translated
            } else { OverlayViewMode::Original };
    }
    pub fn copy(&self, action: Action) -> Option<String> {
        let s = &self.doc.session;
        if matches!(action,CopySelection) {
            let selection = s.selection.as_ref()?;
            return s.paragraphs.iter().find_map(|p|
                            slice_selected_text(p, selection)).map(String::from)
        }
        Some(s.paragraphs.iter().map(|p|
                            if matches!(action,CopySource) {
                                p.source_text.as_str()
                            } else {
                                p.translated_text.as_str()
                            }).collect::<Vec<_>>().join("\n"))
    }
    fn select(&mut self, point: Point, start: bool) {
        if self.original() { return }
        let s = &mut self.doc.session;
        if start { s.selection = None }
        for p in &s.paragraphs {
            if let Some(i) = hit_test(p, point.x, point.y) {
                if start {
                    s.selection =
                        Some(TextSelection {
                                para_id: p.id,
                                start_char_idx: i,
                                end_char_idx: i,
                            })
                } else if let Some(sel) = &mut s.selection &&
                        sel.para_id == p.id {
                    sel.end_char_idx = i
                }
                break
            }
        }
    }
}

pub struct Pane {
    pub id: window::Id,
    pub screen: Option<(Arc<RgbaImage>, Handle)>,
    pub size: Size,
    pub region: Option<[u32; 4]>,
    anchor: Option<Point>,
    pub sheet: Option<Sheet>,
    pub loading: bool,
    pub error: Option<String>,
    pub index: usize,
    pub ocr: bool,
    pub zoom: f32,
}
impl Pane {
    pub fn new(id: window::Id, img: Arc<RgbaImage>, ocr: bool, index: usize)
        -> Self {
        Self {
            id,
            size: Size::new(img.width() as _, img.height() as _),
            screen: Some((img.clone(), handle(&img))),
            region: None,
            anchor: None,
            sheet: None,
            loading: false,
            error: None,
            index,
            ocr,
            zoom: 1.,
        }
    }
    pub fn pointer(&mut self, action: Action) -> bool {
        if self.loading { return false }
        let start = matches!(action,Down(_));
        let end = matches!(action,Up(_));
        let point =
            match action {
                Down(p) | Move(p) | Up(p) => p,
                _ => return false,
            };
        if start { self.anchor = Some(point); self.error = None }
        let Some(a) = self.anchor else { return false };
        if end { self.anchor = None }
        if let Some(sheet) = &mut self.sheet {
            let [x, y, _, _] = self.region.unwrap();
            sheet.select(Point::new(point.x - x as f32, point.y - y as f32),
                start);
            false
        } else {
            self.region = crop(a, point, self.size);
            end && self.region.is_some()
        }
    }
    fn rect(&self, size: Size) -> Rectangle {
        let [x, y, w, h] = self.region.unwrap_or_default();
        let (sx, sy) =
            (size.width / self.size.width, size.height / self.size.height);
        Rectangle {
            x: x as f32 * sx,
            y: y as f32 * sy,
            width: w as f32 * sx,
            height: h as f32 * sy,
        }
    }
    // tiny-skia paints all images after primitives within a renderer layer.
    pub fn canvas(&self) -> widget::Stack<'_, Msg> {
        stack![canvas(Images(self)).width(Fill).height(Fill),canvas(self).width(Fill).height(Fill)]
    }
    pub fn view<'a>(&'a self, profile: &'a str) -> Element<'a, Msg> {
        responsive(move |size| {
            let r = self.rect(size);
            let bar: Element<Msg> = if self.loading {
                let status = if self.ocr { "识别中…" } else { "识别翻译中…" };
                container(text(status).size(13).color(theme::FLOAT_TEXT))
                    .padding(Padding::from([7, 14]))
                    .style(theme::floating_bar)
                    .into()
            } else if let Some(sheet) = &self.sheet {
                let tb = |label: &'a str, action: Action, active: bool| {
                    button(text(label).size(13))
                        .padding(Padding::from([5, 9]))
                        .style(theme::btn_toolbar(active))
                        .on_press(Msg::Do(self.id, action))
                };
                let source = if sheet.doc.ocr_offline {
                    format!("离线 OCR · {profile}")
                } else {
                    profile.to_string()
                };
                let content = row![
                    tb("对比原文", Compare, sheet.original()),
                    button(text(source).size(13))
                        .padding(Padding::from([5, 9]))
                        .style(theme::btn_toolbar(false))
                        .on_press(Msg::Do(self.id, Switch)),
                    toolbar_sep(),
                    tb("复制译文", CopyText, false),
                    tb("复制原文", CopySource, false),
                    toolbar_sep(),
                    tb("钉屏", Pin, false),
                    tb("浮窗对比", ToPopup, false),
                    toolbar_sep(),
                    tb("关闭", Close, false),
                ]
                .spacing(4)
                .align_y(Center);
                container(content)
                    .padding(Padding::from([5, 6]))
                    .style(theme::floating_bar)
                    .into()
            } else if let Some(e) = &self.error {
                let content = row![
                    text(e).size(13).color(FLOAT_ERROR_TEXT),
                    toolbar_sep(),
                    button(text("关闭").size(13))
                        .padding(Padding::from([4, 9]))
                        .style(theme::btn_toolbar(false))
                        .on_press(Msg::Do(self.id, Close)),
                ]
                .spacing(8)
                .align_y(Center);
                container(content)
                    .padding(Padding::from([6, 12]))
                    .style(theme::floating_bar)
                    .into()
            } else {
                return self.canvas().into()
            };

            let x = if self.loading {
                (r.x + (r.width - 130.).max(0.) * 0.5).clamp(8., (size.width - 160.).max(8.))
            } else {
                r.x.clamp(8., (size.width - 600.).max(8.))
            };
            let y = if self.loading {
                if r.y + r.height + 48. < size.height {
                    r.y + r.height + 8.
                } else if r.y > 48. {
                    r.y - 42.
                } else {
                    (r.y + r.height * 0.5 - 18.).clamp(8., (size.height - 44.).max(8.))
                }
            } else if r.y + r.height + 52. < size.height {
                r.y + r.height + 8.
            } else {
                (r.y - 46.).max(8.)
            };
            let mut layers = stack![self.canvas(), pin(bar).x(x).y(y)];
            if self.sheet.is_some() && let Some(e) = &self.error {
                let error = container(text(e).size(13).color(FLOAT_ERROR_TEXT))
                    .padding(Padding::from([6, 12]))
                    .style(theme::floating_bar);
                let ey = if y < 48. { y + 44. } else { y - 42. };
                layers = layers.push(pin(error).x(x).y(ey));
            }
            layers.into()
        }).into()
    }
}

struct Images<'a>(&'a Pane);
impl canvas::Program<Msg> for Images<'_> {
    type State = ();
    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, b: Rectangle,
        _: mouse::Cursor) -> Vec<canvas::Geometry> {
        let size = b.size();
        let r = self.0.rect(size);
        let mut layers = vec![];
        if let Some((_, image)) = &self.0.screen {
            let mut bg = canvas::Frame::new(renderer, size);
            bg.draw_image(Rectangle::with_size(size), image);
            layers.push(bg.into_geometry());
        }
        if let Some(sheet) = &self.0.sheet {
            let mut img = canvas::Frame::new(renderer, size);
            img.draw_image(r,
                if sheet.original() {
                    &sheet.original
                } else { &sheet.rendered });
            layers.push(img.into_geometry());
        }
        layers
    }
}

impl canvas::Program<Msg> for Pane {
    type State = ();
    fn update(&self, _: &mut (), event: &Event, b: Rectangle,
        c: mouse::Cursor) -> Option<canvas::Action<Msg>> {
        let Event::Mouse(e) = event else { return None };
        use mouse::{Event::*, Button::Left};
        let p = c.position_from(b.position())?;
        let p =
            Point::new(p.x * self.size.width / b.width,
                p.y * self.size.height / b.height);
        let a =
            match e {
                ButtonPressed(Left) if c.is_over(b) => Down(p),
                CursorMoved { .. } if self.anchor.is_some() => Move(p),
                ButtonReleased(Left) if self.anchor.is_some() => Up(p),
                _ => return None,
            };
        Some(canvas::Action::publish(Msg::Do(self.id, a)))
    }
    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, b: Rectangle,
        _: mouse::Cursor) -> Vec<canvas::Geometry> {
        let mut layers = vec![];
        let size = b.size();
        let r = self.rect(size);
        if self.screen.is_some() {
            let mut mask = canvas::Frame::new(renderer, size);
            let (w, h) = (size.width, size.height);
            let (x, y, u, v) = (r.x, r.y, r.x + r.width, r.y + r.height);
            for (a, b, c, d) in
                [(0., 0., w, y), (0., v, w, h - v), (0., y, x, r.height),
                        (u, y, w - u, r.height)] {
                if c > 0. && d > 0. {
                    mask.fill_rectangle(Point::new(a, b), Size::new(c, d),
                        Color::from_rgba(0., 0., 0., 0.48))
                }
            }
            if r.area() > 0. {
                mask.stroke_rectangle(
                    r.position(),
                    r.size(),
                    canvas::Stroke::default()
                        .with_color(theme::ACCENT)
                        .with_width(1.5),
                );
                if self.anchor.is_some() && self.sheet.is_none() && let Some([_, _, rw, rh]) = self.region {
                    let label = format!("{rw} × {rh}");
                    let badge_w = (label.chars().count() as f32 * 7.2 + 16.).max(64.);
                    let badge_h = 22.;
                    let (bx, by) = if r.y >= badge_h + 8. {
                        (r.x, r.y - badge_h - 6.)
                    } else if r.y + r.height + badge_h + 8. <= size.height {
                        ((r.x + r.width - badge_w).max(4.), r.y + r.height + 6.)
                    } else {
                        (r.x + 8., r.y + 8.)
                    };
                    let bx = bx.clamp(4., (size.width - badge_w - 4.).max(4.));
                    let pill = canvas::Path::rounded_rectangle(
                        Point::new(bx, by),
                        Size::new(badge_w, badge_h),
                        6.0.into(),
                    );
                    mask.fill(&pill, theme::FLOAT_BG);
                    mask.stroke(
                        &pill,
                        canvas::Stroke::default()
                            .with_color(theme::FLOAT_BORDER)
                            .with_width(1.0),
                    );
                    mask.fill_text(canvas::Text {
                        content: label,
                        position: Point::new(bx + badge_w * 0.5, by + badge_h * 0.5),
                        color: theme::FLOAT_TEXT,
                        size: 12.0.into(),
                        align_x: text::Alignment::Center,
                        align_y: alignment::Vertical::Center,
                        ..Default::default()
                    });
                }
            }
            layers.push(mask.into_geometry());
        }
        if let Some(sheet) = &self.sheet {
            let s = &sheet.doc.session;
            if !sheet.original() && let Some(sel) = &s.selection &&
                    let Some(p) =
                        s.paragraphs.iter().find(|p| p.id == sel.para_id) {
                let mut high = canvas::Frame::new(renderer, size);
                let (a, b) = (sel.start_char_idx, sel.end_char_idx);
                let (sx, sy) =
                    (r.width / s.image_width as f32,
                        r.height / s.image_height as f32);
                for hit in &p.glyph_hitboxes[a.min(b)..=a.max(b)] {
                    let t = hit.rect;
                    high.fill_rectangle(
                        Point::new(r.x + t.x * sx, r.y + t.y * sy),
                        Size::new(t.w * sx, t.h * sy),
                        Color::from_rgba(theme::ACCENT.r, theme::ACCENT.g, theme::ACCENT.b, 0.34),
                    );
                }
                layers.push(high.into_geometry());
            }
        }
        layers
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reverse_and_clamp() {
        let size = Size::new(100., 80.);
        assert_eq!(crop(Point::new(120.,81.),Point::new(-3.,2.5),size),Some([0,2,100,78]));
        assert_eq!(crop(Point::new(1.9,2.1),Point::new(2.1,3.9),size),Some([1,2,2,2]));
    }
    #[test]
    fn empty() {
        let size = Size::new(100., 80.);
        for p in [Point::new(0., 4.), Point::new(-5., 9.), Point::new(3., 0.)]
            {
            assert_eq!(crop(Point::ORIGIN,p,size),None)
        }
    }
}
