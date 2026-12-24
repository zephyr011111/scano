use crate::{
    Action,
    Action::*,
    Msg,
    icons::{Icon, icon},
    pipeline::Document,
    theme,
};
use iced::{
    *,
    advanced::{
        Clipboard, Layout, Renderer as _, Shell, Widget,
        graphics::geometry::Renderer as _,
        image::{self as core_image, Renderer as _},
        layout, renderer,
        widget::{Tree, tree},
    },
    widget::{
        button, canvas, column, container,
        image::{FilterMethod, Handle, Image as WidgetImage},
        pin, responsive, row, rule, stack, text, tooltip,
    },
};
use image::RgbaImage;
use scano_core::{
    layout::{hit_test, hit_test_nearest, selected_ranges, slice_selected_paragraphs},
    model::*,
};
use std::{sync::Arc, time::{Duration, Instant}};

const FLOAT_ERROR_TEXT: Color = Color {
    r: 0xFC as f32 / 255.0,
    g: 0xA5 as f32 / 255.0,
    b: 0xA5 as f32 / 255.0,
    a: 1.0,
};

fn toolbar_sep<'a>() -> Element<'a, Msg> {
    container(rule::vertical(1).style(|_| rule::Style {
        color: theme::FLOAT_BORDER,
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }))
    .height(16)
    .into()
}

fn handle(i: &RgbaImage) -> Handle {
    Handle::from_rgba(i.width(), i.height(), i.as_raw().clone())
}

fn dim_handle(i: &RgbaImage) -> Handle {
    let raw = i.as_raw();
    let mut buf = vec![0u8; raw.len()];
    for (dst, src) in buf.chunks_exact_mut(4).zip(raw.chunks_exact(4)) {
        dst[0] = ((src[0] as u16 * 133) >> 8) as u8;
        dst[1] = ((src[1] as u16 * 133) >> 8) as u8;
        dst[2] = ((src[2] as u16 * 133) >> 8) as u8;
        dst[3] = 255;
    }
    Handle::from_rgba(i.width(), i.height(), buf)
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

#[derive(Clone)]
pub struct Sheet {
    pub doc: Box<Document>,
    original: Handle,
    rendered: Handle,
    scaled_cache: Option<(bool, u32, u32, Handle)>,
    source_hitboxes: Vec<Vec<CharHitBox>>,
}

fn build_source_hitboxes(paragraphs: &[ParagraphBlock]) -> Vec<Vec<CharHitBox>> {
    paragraphs
        .iter()
        .map(|p| {
            let mut hits = Vec::new();
            let mut search_from = 0usize;
            for (line_index, line) in p.source_lines.iter().enumerate() {
                let text = line.text.as_str();
                if text.is_empty() || line.bbox.w <= 0.0 || line.bbox.h <= 0.0 {
                    continue;
                }
                let line_start = p
                    .source_text
                    .get(search_from..)
                    .and_then(|tail| tail.find(text))
                    .map(|off| search_from + off)
                    .unwrap_or(search_from.min(p.source_text.len()));
                search_from = (line_start + text.len()).min(p.source_text.len());
                let count = text.chars().count();
                if count == 0 {
                    continue;
                }
                let cw = line.bbox.w / count as f32;
                for (ci, (byte_off, ch)) in text.char_indices().enumerate() {
                    let start = line_start + byte_off;
                    let end = (start + ch.len_utf8()).min(p.source_text.len());
                    if start < end {
                        hits.push(CharHitBox {
                            byte_range: start..end,
                            rect: RectF {
                                x: line.bbox.x + ci as f32 * cw,
                                y: line.bbox.y,
                                w: cw,
                                h: line.bbox.h,
                            },
                            line_index,
                        });
                    }
                }
            }
            hits
        })
        .collect()
}

fn hit_test_boxes(boxes: &[CharHitBox], x: f32, y: f32) -> Option<usize> {
    boxes
        .iter()
        .position(|h| x >= h.rect.x && x <= h.rect.right() && y >= h.rect.y && y <= h.rect.bottom())
}

fn hit_test_nearest_boxes(
    paragraphs: &[ParagraphBlock],
    boxes_per_para: &[Vec<CharHitBox>],
    x: f32,
    y: f32,
) -> Option<(u32, usize)> {
    let mut best: Option<(f32, u32, usize)> = None;
    for (p, boxes) in paragraphs.iter().zip(boxes_per_para.iter()) {
        for (idx, h) in boxes.iter().enumerate() {
            let dx = if x < h.rect.x {
                h.rect.x - x
            } else if x > h.rect.right() {
                x - h.rect.right()
            } else {
                0.0
            };
            let dy = if y < h.rect.y {
                h.rect.y - y
            } else if y > h.rect.bottom() {
                y - h.rect.bottom()
            } else {
                0.0
            };
            let dist = dx * dx + dy * dy;
            if best.is_none_or(|(d, _, _)| dist < d) {
                best = Some((dist, p.id, idx));
            }
        }
    }
    best.map(|(_, pid, idx)| (pid, idx))
}

fn selected_ranges_with(
    paragraphs: &[ParagraphBlock],
    boxes_per_para: &[Vec<CharHitBox>],
    sel: &TextSelection,
) -> Vec<(usize, usize, usize)> {
    let Some(a_pi) = paragraphs.iter().position(|p| p.id == sel.start_para_id) else {
        return Vec::new();
    };
    let Some(b_pi) = paragraphs.iter().position(|p| p.id == sel.end_para_id) else {
        return Vec::new();
    };
    let ((s_pi, s_ci), (e_pi, e_ci)) =
        if (a_pi, sel.start_char_idx) <= (b_pi, sel.end_char_idx) {
            ((a_pi, sel.start_char_idx), (b_pi, sel.end_char_idx))
        } else {
            ((b_pi, sel.end_char_idx), (a_pi, sel.start_char_idx))
        };
    let mut out = Vec::new();
    for pi in s_pi..=e_pi {
        let len = boxes_per_para.get(pi).map_or(0, Vec::len);
        if len == 0 {
            continue;
        }
        let lo = if pi == s_pi { s_ci.min(len - 1) } else { 0 };
        let hi = if pi == e_pi { e_ci.min(len - 1) } else { len - 1 };
        if lo <= hi {
            out.push((pi, lo, hi));
        }
    }
    out
}

impl Sheet {
    pub fn new(doc: Box<Document>) -> Self {
        let s = &doc.session;
        let source_hitboxes = build_source_hitboxes(&s.paragraphs);
        Self {
            original: handle(&s.original_image),
            rendered: handle(&s.rendered_image),
            scaled_cache: None,
            source_hitboxes,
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
        self.doc.session.selection = None;
        self.scaled_cache = None;
    }
    pub fn prepare_scaled(&mut self, zoom: f32) {
        if zoom >= 0.999 {
            self.scaled_cache = None;
            return;
        }
        let is_orig = self.original();
        let src = self.image();
        let w = ((src.width() as f32 * zoom).round() as u32).max(1);
        let h = ((src.height() as f32 * zoom).round() as u32).max(1);
        if w >= src.width() && h >= src.height() {
            self.scaled_cache = None;
            return;
        }
        if let Some((orig, cw, ch, _)) = &self.scaled_cache
            && *orig == is_orig
            && *cw == w
            && *ch == h
        {
            return;
        }
        let resized =
            image::imageops::resize(src.as_ref(), w, h, image::imageops::FilterType::CatmullRom);
        self.scaled_cache = Some((is_orig, w, h, handle(&resized)));
    }
    pub fn copy(&self, action: Action) -> Option<String> {
        let s = &self.doc.session;
        if matches!(action, CopySelection) {
            let selection = s.selection.as_ref()?;
            if self.original() {
                let ranges = selected_ranges_with(&s.paragraphs, &self.source_hitboxes, selection);
                let mut parts = Vec::new();
                for (pi, lo, hi) in ranges {
                    let boxes = &self.source_hitboxes[pi];
                    let start = boxes[lo].byte_range.start;
                    let end = boxes[hi].byte_range.end;
                    if let Some(slice) = s.paragraphs[pi].source_text.get(start..end)
                        && !slice.is_empty()
                    {
                        parts.push(slice);
                    }
                }
                return (!parts.is_empty()).then(|| parts.join("\n"));
            }
            return slice_selected_paragraphs(&s.paragraphs, selection);
        }
        Some(s.paragraphs.iter().map(|p|
                            if matches!(action,CopySource) {
                                p.source_text.as_str()
                            } else {
                                p.translated_text.as_str()
                            }).collect::<Vec<_>>().join("\n"))
    }
    fn select(&mut self, point: Point, start: bool) {
        let is_orig = self.original();
        let s = &mut self.doc.session;
        if is_orig {
            if start {
                s.selection = None;
                for (p, boxes) in s.paragraphs.iter().zip(self.source_hitboxes.iter()) {
                    if let Some(i) = hit_test_boxes(boxes, point.x, point.y) {
                        s.selection = Some(TextSelection {
                            start_para_id: p.id,
                            start_char_idx: i,
                            end_para_id: p.id,
                            end_char_idx: i,
                        });
                        break;
                    }
                }
            } else if let Some(sel) = &mut s.selection
                && let Some((pid, idx)) =
                    hit_test_nearest_boxes(&s.paragraphs, &self.source_hitboxes, point.x, point.y)
            {
                sel.end_para_id = pid;
                sel.end_char_idx = idx;
            }
            return;
        }
        if start {
            s.selection = None;
            for p in &s.paragraphs {
                if let Some(i) = hit_test(p, point.x, point.y) {
                    s.selection = Some(TextSelection {
                        start_para_id: p.id,
                        start_char_idx: i,
                        end_para_id: p.id,
                        end_char_idx: i,
                    });
                    break;
                }
            }
        } else if let Some(sel) = &mut s.selection
            && let Some((pid, idx)) = hit_test_nearest(&s.paragraphs, point.x, point.y)
        {
            sel.end_para_id = pid;
            sel.end_char_idx = idx;
        }
    }
}

#[derive(Default)]
pub struct DragState {
    anchor: Option<Point>,
    current: Option<Point>,
    last_redraw: Option<Instant>,
    last_click: Option<(Instant, Point)>,
    pending_drag: Option<Point>,
}

pub struct Pane {
    pub id: window::Id,
    pub screen: Option<(Arc<RgbaImage>, Handle)>,
    pub dimmed: Option<Handle>,
    pub size: Size,
    pub region: Option<[u32; 4]>,
    anchor: Option<Point>,
    pub sheet: Option<Sheet>,
    pub loading: bool,
    pub error: Option<String>,
    pub index: usize,
    pub ocr: bool,
    pub zoom: f32,
    pub scale_factor: f32,
    pub hovered: bool,
    pub focused: bool,
    pub engine_menu_open: bool,
}
impl Pane {
    pub fn new(id: window::Id, img: Arc<RgbaImage>, ocr: bool, index: usize)
        -> Self {
        let dimmed = dim_handle(&img);
        Self {
            id,
            size: Size::new(img.width() as _, img.height() as _),
            screen: Some((img.clone(), handle(&img))),
            dimmed: Some(dimmed),
            region: None,
            anchor: None,
            sheet: None,
            loading: false,
            error: None,
            index,
            ocr,
            zoom: 1.,
            scale_factor: 1.,
            hovered: false,
            focused: true,
            engine_menu_open: false,
        }
    }
    pub fn empty_pinned(
        region: [u32; 4],
        sheet: Option<Sheet>,
        index: usize,
        ocr: bool,
        scale_factor: f32,
    ) -> Self {
        Self {
            id: window::Id::unique(),
            screen: None,
            dimmed: None,
            size: Size::new(region[2] as _, region[3] as _),
            region: Some([0, 0, region[2], region[3]]),
            anchor: None,
            sheet,
            loading: false,
            error: None,
            index,
            ocr,
            zoom: 1.,
            scale_factor,
            hovered: false,
            focused: true,
            engine_menu_open: false,
        }
    }
    pub fn clear_selection(&mut self) {
        self.anchor = None;
        if let Some(sheet) = &mut self.sheet {
            sheet.doc.session.selection = None;
        }
    }
    pub fn hits_text(&self, p: Point) -> bool {
        let Some(sheet) = &self.sheet else { return false };
        let [x, y, _, _] = self.region.unwrap_or_default();
        let (lx, ly) = (p.x - x as f32, p.y - y as f32);
        if sheet.original() {
            return sheet
                .source_hitboxes
                .iter()
                .any(|boxes| hit_test_boxes(boxes, lx, ly).is_some());
        }
        sheet
            .doc
            .session
            .paragraphs
            .iter()
            .any(|para| hit_test(para, lx, ly).is_some())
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
    fn rect_of(&self, region: Option<[u32; 4]>, size: Size) -> Rectangle {
        let [x, y, w, h] = region.unwrap_or_default();
        let (sx, sy) =
            (size.width / self.size.width, size.height / self.size.height);
        Rectangle {
            x: x as f32 * sx,
            y: y as f32 * sy,
            width: w as f32 * sx,
            height: h as f32 * sy,
        }
    }
    fn rect(&self, size: Size) -> Rectangle {
        self.rect_of(self.region, size)
    }
    fn active_region(&self, state: &DragState) -> Option<[u32; 4]> {
        if let (Some(a), Some(b)) = (state.anchor, state.current) {
            crop(a, b, self.size)
        } else {
            self.region
        }
    }
    pub fn canvas(&self) -> widget::Stack<'_, Msg> {
        self.canvas_with_radius(0.0)
    }
    pub fn canvas_with_radius(&self, corner_radius: f32) -> widget::Stack<'_, Msg> {
        self.canvas_with_frame(corner_radius, None)
    }
    pub fn canvas_with_frame(
        &self,
        corner_radius: f32,
        frame_border: Option<Color>,
    ) -> widget::Stack<'_, Msg> {
        let mut layers = stack![];
        if let Some(dimmed) = &self.dimmed {
            layers = layers.push(
                WidgetImage::new(dimmed.clone())
                    .width(Fill)
                    .height(Fill)
                    .content_fit(ContentFit::Fill)
                    .filter_method(FilterMethod::Nearest),
            );
        }
        layers.push(Element::new(OverlayCanvas(self, corner_radius, frame_border)))
    }
    pub fn view<'a>(
        &'a self,
        profile: &'a str,
        engines: Vec<(String, bool)>,
    ) -> Element<'a, Msg> {
        responsive(move |size| {
            let engines_menu = engines.clone();
            let r = self.rect(size);
            let bar: Element<Msg> = if self.loading {
                let status = if self.ocr { "识别中…" } else { "识别翻译中…" };
                container(text(status).size(12).color(theme::FLOAT_TEXT))
                    .padding(Padding::from([6, 14]))
                    .style(theme::floating_capsule)
                    .into()
            } else if let Some(sheet) = &self.sheet {
                let tb = |kind: Icon, label: &'a str, action: Action, active: bool| {
                    let fg = if active { theme::INK } else { theme::FLOAT_TEXT };
                    button(
                        row![icon(kind, 13.5, fg), text(label).size(12).color(fg)]
                            .spacing(5)
                            .align_y(Center),
                    )
                    .padding(Padding::from([5, 9]))
                    .style(theme::btn_icon_capsule(active))
                    .on_press(Msg::Do(self.id, action))
                };
                let engine_name = crate::popup::source_short_label(profile);
                let source = if sheet.doc.ocr_offline {
                    format!("离线/{engine_name}")
                } else {
                    engine_name.to_string()
                };
                let switch_action = if engines_menu.len() > 1 {
                    ToggleEngineMenu
                } else {
                    Switch
                };
                let sw_fg = if self.engine_menu_open {
                    theme::INK
                } else {
                    theme::FLOAT_TEXT
                };
                let switch_btn = tooltip(
                    button(
                        row![
                            text(source).size(12).color(sw_fg),
                            icon(Icon::ChevronDown, 11.0, sw_fg),
                        ]
                        .spacing(4)
                        .align_y(Center),
                    )
                    .padding(Padding::from([5, 9]))
                    .style(theme::btn_icon_capsule(self.engine_menu_open))
                    .on_press(Msg::Do(self.id, switch_action)),
                    container(text("选择翻译源").size(11).color(theme::FLOAT_TEXT))
                        .padding(Padding::from([3, 7]))
                        .style(theme::tooltip_box),
                    tooltip::Position::Top,
                )
                .gap(6);
                let close_btn = tooltip(
                    button(icon(Icon::Close, 13.5, theme::FLOAT_TEXT))
                        .padding(Padding::from([5, 6]))
                        .style(theme::btn_icon_capsule(false))
                        .on_press(Msg::Do(self.id, Close)),
                    container(text("关闭 (Esc / 右键)").size(11).color(theme::FLOAT_TEXT))
                        .padding(Padding::from([3, 7]))
                        .style(theme::tooltip_box),
                    tooltip::Position::Top,
                )
                .gap(6);
                let compare_label = if sheet.original() {
                    "查看译文"
                } else {
                    "查看原文"
                };
                let content = row![
                    tb(Icon::Eye, compare_label, Compare, sheet.original()),
                    switch_btn,
                    toolbar_sep(),
                    tb(Icon::Copy, "复制译文", CopyText, false),
                    tb(Icon::FileText, "复制原文", CopySource, false),
                    tb(Icon::Save, "保存图片", Save, false),
                    toolbar_sep(),
                    tb(Icon::Pin, "贴图", Pin, false),
                    tb(Icon::ExternalLink, "窗口", ToPopup, false),
                    toolbar_sep(),
                    close_btn,
                ]
                .spacing(3)
                .align_y(Center);
                container(content)
                    .padding(Padding::from([4, 7]))
                    .style(theme::floating_capsule)
                    .into()
            } else if let Some(e) = &self.error {
                let content = row![
                    text(e).size(13).color(FLOAT_ERROR_TEXT),
                    toolbar_sep(),
                    button(text("换源重试").size(12.5).color(theme::FLOAT_TEXT))
                        .padding(Padding::from([4, 9]))
                        .style(theme::btn_icon_capsule(false))
                        .on_press(Msg::Do(self.id, Switch)),
                    button(text("关闭").size(12.5).color(theme::FLOAT_TEXT))
                        .padding(Padding::from([4, 9]))
                        .style(theme::btn_icon_capsule(false))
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
            if self.engine_menu_open && self.sheet.is_some() && engines_menu.len() > 1 {
                let mut menu_col = column![].spacing(2);
                for (idx, (label, active)) in engines_menu.iter().enumerate() {
                    let fg = if *active { theme::INK } else { theme::FLOAT_TEXT };
                    menu_col = menu_col.push(
                        button(text(label.clone()).size(12).color(fg))
                            .width(Fill)
                            .padding(Padding::from([5, 10]))
                            .style(theme::btn_icon_capsule(*active))
                            .on_press(Msg::Do(self.id, SelectEngine(idx))),
                    );
                }
                let menu_h = (engines_menu.len() as f32 * 30.0 + 12.0).min(240.0);
                let mx = (x + 86.0).clamp(8., (size.width - 168.).max(8.));
                let my = if y + 42.0 + menu_h < size.height {
                    y + 42.0
                } else {
                    (y - menu_h - 6.0).max(8.)
                };
                let menu_box = container(menu_col)
                    .width(Length::Fixed(156.0))
                    .padding(5)
                    .style(theme::floating_bar);
                layers = layers.push(pin(menu_box).x(mx).y(my));
            }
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

struct OverlayCanvas<'a>(&'a Pane, f32, Option<Color>);

impl Widget<Msg, Theme, Renderer> for OverlayCanvas<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<DragState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(DragState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::atomic(limits, Fill, Fill)
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if self.0.sheet.is_none() && !self.0.loading && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Crosshair
        } else if self.0.screen.is_none()
            && let Some(pos) = cursor.position_in(layout.bounds())
        {
            let b = layout.bounds();
            let pt = Point::new(
                pos.x * self.0.size.width / b.width.max(1.0),
                pos.y * self.0.size.height / b.height.max(1.0),
            );
            if self.0.hits_text(pt) {
                mouse::Interaction::Text
            } else {
                mouse::Interaction::Grab
            }
        } else {
            mouse::Interaction::default()
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Msg>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<DragState>();
        if let Some(action) =
            canvas::Program::update(self.0, state, event, layout.bounds(), cursor)
        {
            let (message, redraw_request, event_status) = action.into_inner();
            shell.request_redraw_at(redraw_request);
            if let Some(message) = message {
                shell.publish(message);
            }
            if event_status == event::Status::Captured {
                shell.capture_event();
            }
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if bounds.width < 1.0 || bounds.height < 1.0 {
            return;
        }
        let state = tree.state.downcast_ref::<DragState>();
        let region = self.0.active_region(state);
        let r = self.0.rect_of(region, bounds.size());

        // tiny-skia 0.14 ignores per-image clip_bounds from Frame::with_clip and paints
        // images after primitives within a single layer, so isolate clipped images and
        // vector overlays into dedicated renderer layers.
        if let Some(sheet) = &self.0.sheet {
            let is_orig = sheet.original();
            let dst = Rectangle {
                x: bounds.x + r.x,
                y: bounds.y + r.y,
                width: r.width,
                height: r.height,
            };
            let sf = self.0.scale_factor.max(0.5);
            let dst_w_px = ((dst.x + dst.width) * sf).round() - (dst.x * sf).round();
            let dst_h_px = ((dst.y + dst.height) * sf).round() - (dst.y * sf).round();
            let (handle, tex_w, tex_h) = if self.0.screen.is_some() {
                (
                    if is_orig { &sheet.original } else { &sheet.rendered },
                    sheet.doc.session.image_width,
                    sheet.doc.session.image_height,
                )
            } else if let Some((orig, cw, ch, cached)) = &sheet.scaled_cache
                && *orig == is_orig
                && self.0.zoom < 0.999
            {
                (cached, *cw, *ch)
            } else {
                (
                    if is_orig { &sheet.original } else { &sheet.rendered },
                    sheet.doc.session.image_width,
                    sheet.doc.session.image_height,
                )
            };
            let filter = if self.0.screen.is_some()
                || ((dst_w_px - tex_w as f32).abs() < 0.5 && (dst_h_px - tex_h as f32).abs() < 0.5)
            {
                FilterMethod::Nearest
            } else {
                FilterMethod::Linear
            };
            renderer.with_layer(bounds, |renderer| {
                let mut img = core_image::Image::new(handle.clone())
                    .filter_method(filter)
                    .snap(true);
                img.border_radius = self.1.into();
                renderer.draw_image(img, dst, bounds);
            });
        } else if r.width > 0.0
            && r.height > 0.0
            && let Some((_, orig)) = &self.0.screen
        {
            let clip = Rectangle {
                x: bounds.x + r.x,
                y: bounds.y + r.y,
                width: r.width,
                height: r.height,
            };
            if let Some(clip) = clip.intersection(&bounds)
                && clip.width > 0.0
                && clip.height > 0.0
            {
                renderer.with_layer(clip, |renderer| {
                    renderer.draw_image(
                        core_image::Image::new(orig.clone())
                            .filter_method(FilterMethod::Nearest)
                            .snap(true),
                        bounds,
                        clip,
                    );
                });
            }
        }

        let geometries =
            canvas::Program::draw(self.0, state, renderer, theme, bounds, cursor);
        if !geometries.is_empty() {
            renderer.with_layer(bounds, |renderer| {
                renderer.with_translation(Vector::new(bounds.x, bounds.y), |renderer| {
                    for geometry in geometries {
                        renderer.draw_geometry(geometry);
                    }
                });
            });
        }
        if let Some(border_color) = self.2 {
            renderer.with_layer(bounds, |renderer| {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds,
                        border: iced::Border {
                            color: border_color,
                            width: 1.0,
                            radius: self.1.into(),
                        },
                        shadow: iced::Shadow::default(),
                        snap: true,
                    },
                    Color::TRANSPARENT,
                );
            });
        }
    }
}

impl canvas::Program<Msg> for Pane {
    type State = DragState;
    fn update(&self, state: &mut DragState, event: &Event, b: Rectangle,
        c: mouse::Cursor) -> Option<canvas::Action<Msg>> {
        let Event::Mouse(e) = event else { return None };
        use mouse::{Event::*, Button::Left};
        let p = c.position_from(b.position())?;
        let p =
            Point::new(p.x * self.size.width / b.width,
                p.y * self.size.height / b.height);
        if self.sheet.is_none() && !self.loading {
            return match e {
                ButtonPressed(Left) if c.is_over(b) => {
                    state.anchor = Some(p);
                    state.current = Some(p);
                    state.last_redraw = Some(Instant::now());
                    Some(canvas::Action::request_redraw())
                }
                CursorMoved { .. } if state.anchor.is_some() => {
                    state.current = Some(p);
                    let now = Instant::now();
                    if state
                        .last_redraw
                        .is_some_and(|t| now.duration_since(t) < Duration::from_millis(16))
                    {
                        None
                    } else {
                        state.last_redraw = Some(now);
                        Some(canvas::Action::request_redraw())
                    }
                }
                ButtonReleased(Left) if state.anchor.is_some() => {
                    let a = state.anchor.take().unwrap();
                    state.current = None;
                    if let Some(region) = crop(a, p, self.size) {
                        Some(canvas::Action::publish(Msg::Do(self.id, Select(region))))
                    } else {
                        Some(canvas::Action::request_redraw())
                    }
                }
                _ => None,
            };
        }
        if self.screen.is_none() {
            return match e {
                ButtonPressed(Left) if c.is_over(b) => {
                    let now = Instant::now();
                    if let Some((prev_t, prev_p)) = state.last_click
                        && now.duration_since(prev_t) <= Duration::from_millis(350)
                        && (p.x - prev_p.x).hypot(p.y - prev_p.y) <= 6.0
                    {
                        state.last_click = None;
                        state.pending_drag = None;
                        return Some(canvas::Action::publish(Msg::Do(self.id, Close)));
                    }
                    state.last_click = Some((now, p));
                    if self.hits_text(p) {
                        state.pending_drag = None;
                        Some(canvas::Action::publish(Msg::Do(self.id, Down(p))))
                    } else {
                        state.pending_drag = Some(p);
                        Some(canvas::Action::publish(Msg::Do(self.id, ClearSelection)))
                    }
                }
                CursorMoved { .. } if state.pending_drag.is_some() => {
                    let start = state.pending_drag.unwrap();
                    if (p.x - start.x).hypot(p.y - start.y) >= 3.0 {
                        state.pending_drag = None;
                        state.last_click = None;
                        Some(canvas::Action::publish(Msg::Do(self.id, Drag)))
                    } else {
                        None
                    }
                }
                CursorMoved { .. } if self.anchor.is_some() => {
                    Some(canvas::Action::publish(Msg::Do(self.id, Move(p))))
                }
                ButtonReleased(Left) if state.pending_drag.take().is_some() => None,
                ButtonReleased(Left) if self.anchor.is_some() => {
                    Some(canvas::Action::publish(Msg::Do(self.id, Up(p))))
                }
                _ => None,
            };
        }
        let a = match e {
            ButtonPressed(Left) if c.is_over(b) => Down(p),
            CursorMoved { .. } if self.anchor.is_some() => Move(p),
            ButtonReleased(Left) if self.anchor.is_some() => Up(p),
            _ => return None,
        };
        Some(canvas::Action::publish(Msg::Do(self.id, a)))
    }
    fn draw(&self, state: &DragState, renderer: &Renderer, _: &Theme, b: Rectangle,
        _: mouse::Cursor) -> Vec<canvas::Geometry> {
        let mut layers = vec![];
        let size = b.size();
        let region = self.active_region(state);
        let r = self.rect_of(region, size);
        if self.screen.is_some() && r.area() > 0. {
            let mut mask = canvas::Frame::new(renderer, size);
            mask.stroke_rectangle(
                r.position(),
                r.size(),
                canvas::Stroke::default()
                    .with_color(theme::ACCENT)
                    .with_width(1.5),
            );
            if state.anchor.is_some()
                && self.sheet.is_none()
                && let Some([_, _, rw, rh]) = region
            {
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
            layers.push(mask.into_geometry());
        }
        if let Some(sheet) = &self.sheet {
            let s = &sheet.doc.session;
            if let Some(sel) = &s.selection {
                let is_orig = sheet.original();
                let ranges = if is_orig {
                    selected_ranges_with(&s.paragraphs, &sheet.source_hitboxes, sel)
                } else {
                    selected_ranges(&s.paragraphs, sel)
                };
                if !ranges.is_empty() {
                    let mut high = canvas::Frame::new(renderer, size);
                    let (sx, sy) = (
                        r.width / s.image_width as f32,
                        r.height / s.image_height as f32,
                    );
                    let fill = theme::SELECTION_BLUE;
                    for (pi, lo, hi) in ranges {
                        let boxes = if is_orig {
                            &sheet.source_hitboxes[pi]
                        } else {
                            &s.paragraphs[pi].glyph_hitboxes
                        };
                        for hit in &boxes[lo..=hi] {
                            let t = hit.rect;
                            high.fill_rectangle(
                                Point::new(r.x + t.x * sx, r.y + t.y * sy),
                                Size::new(t.w * sx, t.h * sy),
                                fill,
                            );
                        }
                    }
                    layers.push(high.into_geometry());
                }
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
