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
        button, canvas, container,
        image::{FilterMethod, Handle, Image as WidgetImage},
        pin, responsive, row, rule, stack, text, tooltip,
    },
};
use image::RgbaImage;
use scano_core::{
    layout::{hit_test_boxes, hit_test_nearest_by, selected_ranges_by, slice_selected_by},
    model::*,
};
use std::{sync::Arc, time::{Duration, Instant}};

const FLOAT_ERROR_TEXT: Color = theme::DANGER;

fn toolbar_sep_alpha<'a>(alpha: f32, ui_scale: f32) -> Element<'a, Msg> {
    container(rule::vertical(1).style(move |_| rule::Style {
        color: theme::scale_alpha(theme::FLOAT_DIVIDER, alpha),
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }))
    .height((14.0 * ui_scale).round())
    .into()
}

fn handle(i: &RgbaImage) -> Handle {
    Handle::from_rgba(i.width(), i.height(), i.as_raw().clone())
}

fn dim_handle(i: &RgbaImage) -> Handle {
    let raw = i.as_raw();
    let mut buf = vec![0u8; raw.len()];
    for (dst, src) in buf.chunks_exact_mut(4).zip(raw.chunks_exact(4)) {
        dst[0] = ((src[0] as u16 * 120) >> 8) as u8;
        dst[1] = ((src[1] as u16 * 120) >> 8) as u8;
        dst[2] = ((src[2] as u16 * 120) >> 8) as u8;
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

fn is_rtl_char(c: char) -> bool {
    matches!(
        c as u32,
        0x0590..=0x05FF
            | 0x0600..=0x06FF
            | 0x0700..=0x074F
            | 0x0750..=0x077F
            | 0x0780..=0x07BF
            | 0x07C0..=0x07FF
            | 0x08A0..=0x08FF
            | 0xFB50..=0xFDFF
            | 0xFE70..=0xFEFF
    )
}

fn is_rtl_line(text: &str) -> bool {
    let mut rtl = 0usize;
    let mut ltr = 0usize;
    for c in text.chars() {
        if is_rtl_char(c) {
            rtl += 1;
        } else if c.is_alphabetic() {
            ltr += 1;
        }
    }
    rtl > 0 && rtl >= ltr
}

/// Maps each logical char index to its visual left-to-right slot index on a single line.
/// On RTL lines (Arabic/Hebrew), runs are ordered right-to-left while embedded LTR/digit
/// runs (e.g. `123 USD`) remain left-to-right inside their visual slot.
fn visual_slot_indices(text: &str) -> Vec<usize> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    if n == 0 || !is_rtl_line(text) {
        return (0..n).collect();
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Dir {
        Rtl,
        Ltr,
        Neutral,
    }
    let mut dirs: Vec<Dir> = chars
        .iter()
        .map(|&c| {
            if is_rtl_char(c) {
                Dir::Rtl
            } else if c.is_ascii_alphanumeric() || c.is_alphabetic() {
                Dir::Ltr
            } else {
                Dir::Neutral
            }
        })
        .collect();
    // Resolve neutral runs: neutrals bounded by LTR on both sides stay LTR (keeping
    // `123 USD` as a single LTR run); all other neutrals inherit the RTL base direction.
    let mut i = 0;
    while i < n {
        if dirs[i] == Dir::Neutral {
            let start = i;
            while i < n && dirs[i] == Dir::Neutral {
                i += 1;
            }
            let prev_ltr = start > 0 && dirs[start - 1] == Dir::Ltr;
            let next_ltr = i < n && dirs[i] == Dir::Ltr;
            let resolved = if prev_ltr && next_ltr {
                Dir::Ltr
            } else {
                Dir::Rtl
            };
            for d in &mut dirs[start..i] {
                *d = resolved;
            }
        } else {
            i += 1;
        }
    }
    // Group into contiguous resolved runs.
    let mut runs: Vec<(Dir, std::ops::Range<usize>)> = Vec::new();
    let mut start = 0;
    while start < n {
        let dir = dirs[start];
        let mut end = start + 1;
        while end < n && dirs[end] == dir {
            end += 1;
        }
        runs.push((dir, start..end));
        start = end;
    }
    // Lay out runs right-to-left (base direction RTL): reverse run order for visual L->R slots.
    let mut slots = vec![0usize; n];
    let mut cursor = 0usize;
    for (dir, range) in runs.into_iter().rev() {
        let len = range.len();
        if dir == Dir::Rtl {
            for (k, ci) in range.rev().enumerate() {
                slots[ci] = cursor + k;
            }
        } else {
            for (k, ci) in range.enumerate() {
                slots[ci] = cursor + k;
            }
        }
        cursor += len;
    }
    slots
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
                let slots = visual_slot_indices(text);
                for (ci, (byte_off, ch)) in text.char_indices().enumerate() {
                    let start = line_start + byte_off;
                    let end = (start + ch.len_utf8()).min(p.source_text.len());
                    if start < end {
                        let vis = slots.get(ci).copied().unwrap_or(ci);
                        hits.push(CharHitBox {
                            byte_range: start..end,
                            rect: RectF {
                                x: line.bbox.x + vis as f32 * cw,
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
    fn boxes_for<'a>(&'a self, pi: usize, p: &'a ParagraphBlock) -> &'a [CharHitBox] {
        if self.original() {
            self.source_hitboxes.get(pi).map_or(&[], Vec::as_slice)
        } else {
            &p.glyph_hitboxes
        }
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
            let is_orig = self.original();
            return slice_selected_by(
                &s.paragraphs,
                |pi, p| self.boxes_for(pi, p),
                |p| if is_orig { p.source_text.as_str() } else { p.translated_text.as_str() },
                selection,
            );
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
        let source_hitboxes = &self.source_hitboxes;
        let s = &mut self.doc.session;
        if start {
            s.selection = None;
            for (pi, p) in s.paragraphs.iter().enumerate() {
                let boxes = if is_orig {
                    source_hitboxes.get(pi).map_or(&[][..], Vec::as_slice)
                } else {
                    &p.glyph_hitboxes
                };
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
        } else if let Some(sel) = &mut s.selection {
            let found = hit_test_nearest_by(
                &s.paragraphs,
                |pi, p| {
                    if is_orig {
                        source_hitboxes.get(pi).map_or(&[][..], Vec::as_slice)
                    } else {
                        &p.glyph_hitboxes
                    }
                },
                point.x,
                point.y,
            );
            if let Some((pid, idx)) = found {
                sel.end_para_id = pid;
                sel.end_char_idx = idx;
            }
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

#[derive(Clone, Copy, Debug)]
pub struct ToolbarAnim {
    pub opacity: f32,
    pub offset_y: f32,
    pub last_tick: Option<Instant>,
    pub stage_key: u8,
}

impl Default for ToolbarAnim {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            offset_y: 0.0,
            last_tick: None,
            stage_key: 0,
        }
    }
}

impl ToolbarAnim {
    pub fn trigger(&mut self, initial: bool, stage_key: u8) {
        self.stage_key = stage_key;
        if initial {
            self.opacity = 0.0;
            self.offset_y = 14.0;
        } else {
            self.opacity = 0.38;
            self.offset_y = 6.0;
        }
        self.last_tick = Some(Instant::now());
    }

    pub fn is_animating(&self) -> bool {
        self.opacity < 0.995 || self.offset_y.abs() > 0.3
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        if !self.is_animating() {
            self.opacity = 1.0;
            self.offset_y = 0.0;
            self.last_tick = None;
            return false;
        }
        let dt = self
            .last_tick
            .map_or(1.0 / 60.0, |t| now.duration_since(t).as_secs_f32())
            .clamp(0.001, 0.05);
        self.last_tick = Some(now);
        self.opacity = (self.opacity + 5.5 * dt).min(1.0);
        self.offset_y *= (-14.0 * dt).exp();
        if self.opacity >= 0.995 {
            self.opacity = 1.0;
        }
        if self.offset_y.abs() <= 0.3 {
            self.offset_y = 0.0;
        }
        if !self.is_animating() {
            self.last_tick = None;
        }
        true
    }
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
    pub ui_scale: f32,
    pub hovered: bool,
    pub focused: bool,
    pub engine_menu_open: bool,
    pub lang_menu_open: bool,
    pub target_lang: String,
    pub toolbar_anim: ToolbarAnim,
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
            ui_scale: 1.,
            hovered: false,
            focused: true,
            engine_menu_open: false,
            lang_menu_open: false,
            target_lang: "zh-CHS".to_string(),
            toolbar_anim: ToolbarAnim::default(),
        }
    }
    pub fn empty_pinned(
        region: [u32; 4],
        sheet: Option<Sheet>,
        index: usize,
        ocr: bool,
        scale_factor: f32,
    ) -> Self {
        let target_lang = sheet
            .as_ref()
            .map(|s| s.doc.target_lang.clone())
            .unwrap_or_else(|| "zh-CHS".to_string());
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
            ui_scale: 1.,
            hovered: false,
            focused: true,
            engine_menu_open: false,
            lang_menu_open: false,
            target_lang,
            toolbar_anim: ToolbarAnim::default(),
        }
    }
    pub fn trigger_toolbar_anim(&mut self, initial: bool) {
        let stage_key = if self.loading {
            1
        } else if self.sheet.is_some() {
            2
        } else if self.error.is_some() {
            3
        } else {
            0
        };
        if self.screen.is_none() {
            // Pin bar slides upward gently into place below the image.
            self.toolbar_anim = ToolbarAnim {
                opacity: 0.0,
                offset_y: -10.0,
                last_tick: Some(Instant::now()),
                stage_key,
            };
        } else {
            self.toolbar_anim.trigger(initial, stage_key);
        }
    }
    pub fn is_toolbar_animating(&self) -> bool {
        self.toolbar_anim.is_animating()
    }
    pub fn tick_toolbar_anim(&mut self, now: Instant) -> bool {
        self.toolbar_anim.tick(now)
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
        sheet
            .doc
            .session
            .paragraphs
            .iter()
            .enumerate()
            .any(|(pi, para)| hit_test_boxes(sheet.boxes_for(pi, para), lx, ly).is_some())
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
        ui_scale: f32,
    ) -> Element<'a, Msg> {
        let sc = ui_scale.clamp(0.75, 1.5);
        responsive(move |size| {
            let engines_menu = engines.clone();
            let r = self.rect(size);
            let alpha = self.toolbar_anim.opacity.clamp(0.0, 1.0);
            let offset_y = self.toolbar_anim.offset_y * sc;
            let text_sz = (12.0 * sc).round();
            let icon_sz = 13.5 * sc;
            let pad_v = (5.0 * sc).round();
            let pad_h = (9.0 * sc).round();
            let bar: Element<Msg> = if self.loading {
                let status = if self.ocr { "识别中…" } else { "识别翻译中…" };
                container(
                    text(status)
                        .size(text_sz)
                        .color(theme::scale_alpha(theme::FLOAT_TEXT, alpha)),
                )
                .padding(Padding::from([(6.0 * sc).round(), (14.0 * sc).round()]))
                .style(theme::floating_capsule_alpha(alpha))
                .into()
            } else if let Some(sheet) = &self.sheet {
                let tb = |kind: Icon, label: &'a str, action: Action, active: bool| {
                    let fg = theme::scale_alpha(
                        if active { theme::FLOAT_ACTIVE_TEXT } else { theme::FLOAT_TEXT },
                        alpha,
                    );
                    let ic = theme::scale_alpha(
                        if active { theme::FLOAT_ACTIVE_TEXT } else { theme::FLOAT_GLYPH },
                        alpha,
                    );
                    button(
                        row![icon(kind, icon_sz, ic), text(label).size(text_sz).color(fg)]
                            .spacing((5.0 * sc).round())
                            .align_y(Center),
                    )
                    .padding(Padding::from([pad_v, pad_h]))
                    .style(theme::btn_icon_capsule_alpha(active, alpha))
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
                            text(source).size(text_sz).color(sw_fg),
                            icon(Icon::ChevronDown, 11.0 * sc, sw_fg),
                        ]
                        .spacing((4.0 * sc).round())
                        .align_y(Center),
                    )
                    .padding(Padding::from([pad_v, pad_h]))
                    .style(theme::btn_icon_capsule_alpha(self.engine_menu_open, alpha))
                    .on_press(Msg::Do(self.id, switch_action)),
                    "选择翻译源",
                    tooltip::Position::Top,
                    6.0,
                );
                let lang_fg = theme::scale_alpha(
                    if self.lang_menu_open {
                        theme::FLOAT_ACTIVE_TEXT
                    } else {
                        theme::FLOAT_TEXT
                    },
                    alpha,
                );
                let lang_label = crate::popup::target_short_label(&self.target_lang);
                let lang_btn = theme::tip(
                    button(
                        row![
                            text(lang_label).size(text_sz).color(lang_fg),
                            icon(Icon::ChevronDown, 11.0 * sc, lang_fg),
                        ]
                        .spacing((4.0 * sc).round())
                        .align_y(Center),
                    )
                    .padding(Padding::from([pad_v, pad_h]))
                    .style(theme::btn_icon_capsule_alpha(self.lang_menu_open, alpha))
                    .on_press(Msg::Do(self.id, ToggleLangMenu)),
                    "选择目标语言",
                    tooltip::Position::Top,
                    6.0,
                );
                let close_btn = theme::tip(
                    button(icon(
                        Icon::Close,
                        icon_sz,
                        theme::scale_alpha(theme::FLOAT_GLYPH, alpha),
                    ))
                    .padding(Padding::from([pad_v, (7.0 * sc).round()]))
                    .style(theme::btn_icon_close_capsule_alpha(alpha))
                    .on_press(Msg::Do(self.id, Close)),
                    "关闭 (Esc / 右键)",
                    tooltip::Position::Top,
                    6.0,
                );
                let compare_label = if sheet.original() {
                    "查看译文"
                } else {
                    "查看原文"
                };
                let truncated_count = if sheet.original() {
                    0
                } else {
                    sheet
                        .doc
                        .session
                        .paragraphs
                        .iter()
                        .filter(|p| p.style.is_truncated)
                        .count()
                };
                let mut content_items: Vec<Element<'_, Msg>> = vec![
                    tb(Icon::Eye, compare_label, Compare, sheet.original()).into(),
                    switch_btn,
                    lang_btn,
                ];
                if truncated_count > 0 {
                    let warn_fg = theme::scale_alpha(Color::from_rgb8(0xD9, 0x77, 0x06), alpha);
                    let tip_msg = format!("有 {truncated_count} 段译文超出原框，点击对照原文");
                    content_items.push(theme::tip(
                        button(text(format!("截断 {truncated_count}")).size(text_sz).color(warn_fg))
                            .padding(Padding::from([pad_v, pad_h]))
                            .style(theme::btn_icon_capsule_alpha(false, alpha))
                            .on_press(Msg::Do(self.id, Compare)),
                        tip_msg,
                        tooltip::Position::Top,
                        6.0,
                    ));
                }
                content_items.extend([
                    toolbar_sep_alpha(alpha, sc),
                    tb(Icon::Copy, "复制译文", CopyText, false).into(),
                    tb(Icon::FileText, "复制原文", CopySource, false).into(),
                    tb(Icon::Save, "保存图片", Save, false).into(),
                    toolbar_sep_alpha(alpha, sc),
                    tb(Icon::Pin, "贴图", Pin, false).into(),
                    tb(Icon::ExternalLink, "窗口", ToPopup, false).into(),
                    toolbar_sep_alpha(alpha, sc),
                    close_btn,
                ]);
                let content = row(content_items)
                    .spacing((4.0 * sc).round())
                    .align_y(Center);
                container(content)
                    .padding(Padding::from([pad_v, (8.0 * sc).round()]))
                    .style(theme::floating_capsule_alpha(alpha))
                    .into()
            } else if let Some(e) = &self.error {
                let err_sz = (12.5 * sc).round();
                let content = row![
                    text(e)
                        .size((13.0 * sc).round())
                        .color(theme::scale_alpha(FLOAT_ERROR_TEXT, alpha)),
                    toolbar_sep_alpha(alpha, sc),
                    button(
                        text("换源重试")
                            .size(err_sz)
                            .color(theme::scale_alpha(theme::FLOAT_TEXT, alpha)),
                    )
                    .padding(Padding::from([(4.0 * sc).round(), pad_h]))
                    .style(theme::btn_icon_capsule_alpha(false, alpha))
                    .on_press(Msg::Do(self.id, Switch)),
                    button(
                        text("关闭")
                            .size(err_sz)
                            .color(theme::scale_alpha(theme::FLOAT_TEXT, alpha)),
                    )
                    .padding(Padding::from([(4.0 * sc).round(), pad_h]))
                    .style(theme::btn_icon_capsule_alpha(false, alpha))
                    .on_press(Msg::Do(self.id, Close)),
                ]
                .spacing((8.0 * sc).round())
                .align_y(Center);
                container(content)
                    .padding(Padding::from([(6.0 * sc).round(), (12.0 * sc).round()]))
                    .style(theme::floating_bar_alpha(alpha))
                    .into()
            } else {
                return self.canvas().into()
            };

            let est_w: f32 = if self.loading {
                124.0 * sc
            } else if self.sheet.is_some() {
                662.0 * sc
            } else {
                320.0 * sc
            };
            let bar_h = 38.0 * sc;
            let sel_cx = r.x + r.width * 0.5;
            let x = (sel_cx - est_w * 0.5).clamp(8., (size.width - est_w - 8.).max(8.));
            let (base_y, signed_offset) = if r.y + r.height + bar_h + 14. < size.height {
                (r.y + r.height + 8., -offset_y)
            } else if r.y >= bar_h + 14. {
                (r.y - bar_h - 8., offset_y)
            } else {
                ((r.y + r.height - bar_h - 10.).clamp(8., (size.height - bar_h - 8.).max(8.)), offset_y)
            };
            let y = (base_y + signed_offset).clamp(4., (size.height - bar_h - 4.).max(4.));
            let mut layers = stack![self.canvas(), pin(bar).x(x).y(y)];
            if self.engine_menu_open && self.sheet.is_some() && engines_menu.len() > 1 {
                let menu_w = (156.0 * sc).round();
                let menu_h = (engines_menu.len() as f32 * 30.0 * sc + 12.0).min(240.0 * sc);
                let mx = (x + 86.0 * sc).clamp(8., (size.width - menu_w - 12.0).max(8.));
                let my = if y + bar_h + 4.0 + menu_h < size.height {
                    y + bar_h + 4.0
                } else {
                    (y - menu_h - 6.0).max(8.)
                };
                let id = self.id;
                let menu_box = theme::engine_menu(engines_menu, menu_w, move |idx| Msg::Do(id, SelectEngine(idx)));
                layers = layers.push(pin(menu_box).x(mx).y(my));
            }
            if self.lang_menu_open && self.sheet.is_some() {
                let lang_items: Vec<(String, bool)> = crate::popup::SCREENSHOT_TARGETS
                    .iter()
                    .map(|&(code, lbl)| (lbl.to_string(), code.eq_ignore_ascii_case(&self.target_lang)))
                    .collect();
                let menu_w = (112.0 * sc).round();
                let menu_h = (lang_items.len() as f32 * 30.0 * sc + 12.0).min(260.0 * sc);
                let mx = (x + 178.0 * sc).clamp(8., (size.width - menu_w - 12.0).max(8.));
                let my = if y + bar_h + 4.0 + menu_h < size.height {
                    y + bar_h + 4.0
                } else {
                    (y - menu_h - 6.0).max(8.)
                };
                let id = self.id;
                let menu_box = theme::engine_menu(lang_items, menu_w, move |idx| {
                    Msg::Do(id, SelectTargetLang(idx))
                });
                layers = layers.push(pin(menu_box).x(mx).y(my));
            }
            if self.sheet.is_some() && let Some(e) = &self.error {
                let error = container(text(e).size((13.0 * sc).round()).color(FLOAT_ERROR_TEXT))
                    .padding(Padding::from([(6.0 * sc).round(), (12.0 * sc).round()]))
                    .style(theme::floating_bar);
                let ey = if y < bar_h + 10. { y + bar_h + 6. } else { y - bar_h - 4. };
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
        } else if let Some(pos) = cursor.position_in(layout.bounds()) {
            let b = layout.bounds();
            let pt = Point::new(
                pos.x * self.0.size.width / b.width.max(1.0),
                pos.y * self.0.size.height / b.height.max(1.0),
            );
            if self.0.sheet.is_some() && self.0.hits_text(pt) {
                mouse::Interaction::Text
            } else if self.0.screen.is_none() {
                mouse::Interaction::Grab
            } else {
                mouse::Interaction::default()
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
            let border_r = if self.sheet.is_none() {
                8.0_f32.min(r.width * 0.5).min(r.height * 0.5)
            } else {
                2.0_f32.min(r.width * 0.5).min(r.height * 0.5)
            };
            let border_path = canvas::Path::rounded_rectangle(
                r.position(),
                r.size(),
                border_r.into(),
            );
            mask.stroke(
                &border_path,
                canvas::Stroke::default()
                    .with_color(theme::ACCENT)
                    .with_width(2.0),
            );
            if state.anchor.is_some() && self.sheet.is_none() && r.width >= 16.0 && r.height >= 16.0 {
                let corners = [
                    Point::new(r.x, r.y),
                    Point::new(r.x + r.width, r.y),
                    Point::new(r.x, r.y + r.height),
                    Point::new(r.x + r.width, r.y + r.height),
                ];
                for c in corners {
                    let dot = canvas::Path::circle(c, 4.0);
                    mask.fill(&dot, Color::WHITE);
                    mask.stroke(
                        &dot,
                        canvas::Stroke::default()
                            .with_color(theme::ACCENT)
                            .with_width(1.8),
                    );
                }
            }
            if state.anchor.is_some()
                && self.sheet.is_none()
                && let Some([_, _, rw, rh]) = region
            {
                let label = format!("{rw} × {rh}");
                let badge_w = (label.chars().count() as f32 * 7.6 + 18.).max(72.);
                let badge_h = 26.;
                let (bx, by) = if r.y + r.height + badge_h + 10. <= size.height {
                    (r.x, r.y + r.height + 6.)
                } else if r.y >= badge_h + 10. {
                    (r.x, r.y - badge_h - 6.)
                } else {
                    (r.x + 6., r.y + r.height - badge_h - 6.)
                };
                let bx = bx.clamp(4., (size.width - badge_w - 4.).max(4.));
                let by = by.clamp(4., (size.height - badge_h - 4.).max(4.));
                let pill = canvas::Path::rounded_rectangle(
                    Point::new(bx, by),
                    Size::new(badge_w, badge_h),
                    8.0.into(),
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
                let ranges = selected_ranges_by(&s.paragraphs, |pi, p| sheet.boxes_for(pi, p), sel);
                if !ranges.is_empty() {
                    let mut high = canvas::Frame::new(renderer, size);
                    let (sx, sy) = (
                        r.width / s.image_width as f32,
                        r.height / s.image_height as f32,
                    );
                    let fill = theme::SELECTION_BLUE;
                    for (pi, lo, hi) in ranges {
                        let boxes = sheet.boxes_for(pi, &s.paragraphs[pi]);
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
    #[test]
    fn toolbar_anim_converges_within_350ms() {
        let mut anim = ToolbarAnim::default();
        let start = Instant::now();
        anim.trigger(true, 1);
        anim.last_tick = Some(start);
        assert!(anim.is_animating());
        for step in 1..=22 {
            anim.tick(start + Duration::from_millis(step * 16));
        }
        assert!(!anim.is_animating());
        assert_eq!(anim.opacity, 1.0);
        assert_eq!(anim.offset_y, 0.0);
        assert!(anim.last_tick.is_none());
    }

    #[test]
    fn rtl_source_hitboxes_map_right_to_left_and_preserve_embedded_ltr() {
        let img = image::RgbaImage::new(400, 100);
        let ar_text = "مرحبا بالعالم";
        let ar_para = scano_core::layout::paragraph_from_region(
            vec![OcrLine {
                bbox: RectF { x: 10., y: 10., w: 260., h: 24. },
                text: ar_text.into(),
                confidence: 0.99,
            }],
            &img,
        )
        .unwrap();
        let boxes = &build_source_hitboxes(&[ar_para])[0];
        assert_eq!(boxes.len(), ar_text.chars().count());
        assert!(
            boxes.first().unwrap().rect.x > boxes.last().unwrap().rect.x,
            "first logical Arabic char must sit right of the last char"
        );

        let mixed = "السعر 123 USD";
        let mixed_para = scano_core::layout::paragraph_from_region(
            vec![OcrLine {
                bbox: RectF { x: 10., y: 40., w: 260., h: 24. },
                text: mixed.into(),
                confidence: 0.99,
            }],
            &img,
        )
        .unwrap();
        let mboxes = &build_source_hitboxes(std::slice::from_ref(&mixed_para))[0];
        let idx_first_ar = 0;
        let idx_1 = mixed.chars().position(|c| c == '1').unwrap();
        let idx_3 = mixed.chars().position(|c| c == '3').unwrap();
        let idx_u = mixed.chars().position(|c| c == 'U').unwrap();
        let idx_d = mixed.chars().position(|c| c == 'D').unwrap();
        // Arabic prefix sits to the right of the embedded LTR run "123 USD".
        assert!(mboxes[idx_first_ar].rect.x > mboxes[idx_d].rect.x);
        // Inside "123 USD", left-to-right order is preserved.
        assert!(mboxes[idx_1].rect.x < mboxes[idx_3].rect.x);
        assert!(mboxes[idx_3].rect.x < mboxes[idx_u].rect.x);
        assert!(mboxes[idx_u].rect.x < mboxes[idx_d].rect.x);
    }
}
