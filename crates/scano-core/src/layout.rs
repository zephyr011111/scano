//! Cluster first, populate translated_text, then call render_session.
use crate::model::*;
use cosmic_text::{FontSystem, SwashCache};
use image::RgbaImage;
use regex::Regex;
use std::sync::{Arc, LazyLock};

mod paint;
mod render;
pub use paint::{analyze_and_inpaint, contrast_ratio, ensure_wcag_contrast};
pub use render::layout_and_rasterize;

static LIST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(\d+[.)）、]|[•·\-*▪▸◆●○■□]|\[[ xX]\]|【)").unwrap()
});

fn overlap(a: RectF, b: RectF) -> f32 {
    a.right().min(b.right()) - a.x.max(b.x)
}

fn has_left_bullet(img: &RgbaImage, r: RectF, h: f32) -> bool {
    let x0 = (r.x - 1.8 * h).floor().max(0.) as u32;
    let x1 = (r.x - 0.15 * h).ceil().clamp(0., img.width() as f32) as u32;
    let y0 = r.y.floor().max(0.) as u32;
    let y1 = r.bottom().ceil().clamp(0., img.height() as f32) as u32;
    if x1 <= x0 + 1 || y1 <= y0 + 1 {
        return false;
    }
    let mut lumas = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize);
    for y in y0..y1 {
        for x in x0..x1 {
            let [cr, cg, cb, _] = img[(x, y)].0;
            lumas.push((cr as f32 + 2. * cg as f32 + cb as f32) * 0.25);
        }
    }
    if lumas.is_empty() {
        return false;
    }
    let mut sorted = lumas.clone();
    sorted.sort_by(f32::total_cmp);
    let bg = sorted[sorted.len() / 2];

    let mut ink_count = 0u32;
    let mut min_x = u32::MAX;
    let mut max_x = 0u32;
    let mut min_y = u32::MAX;
    let mut max_y = 0u32;
    let w = (x1 - x0) as usize;
    for (idx, &l) in lumas.iter().enumerate() {
        if (l - bg).abs() > 45. {
            let x = x0 + (idx % w) as u32;
            let y = y0 + (idx / w) as u32;
            ink_count += 1;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    if ink_count < 4 {
        return false;
    }
    let area = lumas.len() as f32;
    let ink_w = (max_x - min_x + 1) as f32;
    let ink_h = (max_y - min_y + 1) as f32;
    (ink_count as f32) <= 0.45 * area && ink_w <= 1.1 * h && ink_h <= 0.85 * h
}

fn divider(img: &RgbaImage, a: RectF, b: RectF) -> bool {
    let left = a.x.max(b.x).ceil() as u32;
    let right = a.right().min(b.right()) as u32;
    if right <= left { return false; }
    let row = |y| {
        let mut sum = 0.;
        let mut sq = 0.;
        for x in left..right {
            let [r,g,b,_] = img[(x,y)].0;
            let l = (r as f32 + 2.*g as f32 + b as f32)/4.;
            sum += l;
            sq += l*l;
        }
        let n = (right-left) as f32;
        (sum/n, sq/n - (sum/n).powi(2))
    };
    (a.bottom().ceil() as u32..b.y as u32).any(|y| {
        let (mean, variance) = row(y);
        variance < 36. && (mean-row(y-1).0).abs().max((mean-row(y+1).0).abs()) > 32.
    })
}

static HEADING_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*([A-Z][A-Za-z0-9\s&/+'-]{2,40}[:：]|[\p{Han}A-Za-z0-9&]{2,14}[：:])").unwrap()
});

fn ends_sentence(text: &str) -> bool {
    let trimmed = text.trim().trim_end_matches(|c: char| {
        matches!(c, '"' | '\'' | '”' | '’' | ')' | '）' | ']' | '】' | '》' | '」')
    });
    trimmed.chars().last().is_some_and(|c| {
        matches!(c, '.' | '!' | '?' | '。' | '！' | '？' | '…' | ':' | '：' | ';' | '；')
    })
}

fn starts_continuation(text: &str) -> bool {
    text.trim_start().chars().next().is_some_and(|c| {
        c.is_ascii_lowercase() || matches!(c, ',' | ';' | ')' | ']' | '，' | '、' | '；' | '）')
    })
}

fn is_cjk_char(c: char) -> bool {
    matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF)
}

fn merge_same_row_fragments(mut lines: Vec<OcrLine>) -> Vec<OcrLine> {
    if lines.len() <= 1 {
        return lines;
    }
    lines.sort_by(|a, b| a.bbox.y.total_cmp(&b.bbox.y).then(a.bbox.x.total_cmp(&b.bbox.x)));
    let mut rows: Vec<Vec<OcrLine>> = Vec::new();
    for line in lines {
        let mut placed = false;
        for row in &mut rows {
            let ref_box = row[0].bbox;
            let ov_y = (ref_box.bottom().min(line.bbox.bottom()) - ref_box.y.max(line.bbox.y)).max(0.0);
            let min_h = ref_box.h.min(line.bbox.h).max(1.0);
            if ov_y >= 0.55 * min_h && (ref_box.h - line.bbox.h).abs() <= 0.35 * min_h {
                row.push(line.clone());
                placed = true;
                break;
            }
        }
        if !placed {
            rows.push(vec![line]);
        }
    }
    let mut merged = Vec::with_capacity(rows.len());
    for mut row in rows {
        row.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
        let mut iter = row.into_iter();
        let Some(mut cur) = iter.next() else { continue };
        for next in iter {
            let h = (cur.bbox.h + next.bbox.h) * 0.5;
            let gap_x = next.bbox.x - cur.bbox.right();
            if (-0.35 * h..=1.6 * h).contains(&gap_x) {
                let x = cur.bbox.x.min(next.bbox.x);
                let y = cur.bbox.y.min(next.bbox.y);
                let right = cur.bbox.right().max(next.bbox.right());
                let bottom = cur.bbox.bottom().max(next.bbox.bottom());
                let join_no_space = cur.text.trim_end().chars().last().is_some_and(is_cjk_char)
                    && next.text.trim_start().chars().next().is_some_and(is_cjk_char);
                let sep = if join_no_space { "" } else { " " };
                cur.text = format!("{}{}{}", cur.text.trim_end(), sep, next.text.trim_start());
                cur.bbox = RectF { x, y, w: right - x, h: bottom - y };
                cur.confidence = (cur.confidence + next.confidence) * 0.5;
            } else {
                merged.push(cur);
                cur = next;
            }
        }
        merged.push(cur);
    }
    merged
}

fn candidate(group: &[OcrLine], next: &OcrLine, img: &RgbaImage) -> Option<f32> {
    let last = group.last()?;
    let a = last.bbox;
    let b = next.bbox;
    let h = (a.h+b.h)*0.5;
    let gap = b.y-a.bottom();
    let common = overlap(a,b);
    if (a.h-b.h).abs() > 0.28*a.h.min(b.h) || !(-0.15*h..=0.85*h).contains(&gap) || common <= 0. {
        return None;
    }
    let max_w = group.iter().map(|l| l.bbox.w).fold(0.0_f32, f32::max);
    let dx = a.x-b.x;
    let dr = a.right()-b.right();
    let indent = group.len()==1 && dx > 0.45*h && dx <= 2.8*h;
    let mid_sentence = !ends_sentence(&last.text) || starts_continuation(&next.text);
    // A completed sentence followed by a new "Title: ..." heading always starts a new paragraph.
    if !mid_sentence && HEADING_PREFIX.is_match(&next.text) {
        return None;
    }
    let short_tail_ratio = if mid_sentence { 0.45 } else { 0.78 };
    if (group.len() >= 2 && a.w < short_tail_ratio * max_w)
        || (group.len() == 1 && !indent && a.w < 0.72 * b.w)
    {
        return None;
    }
    if group.len() >= 2 {
        let intra_gap = median_value(
            group
                .windows(2)
                .map(|w| (w[1].bbox.y - w[0].bbox.bottom()).max(0.0))
                .collect(),
        );
        let intra_pitch = median_value(
            group
                .windows(2)
                .map(|w| w[1].bbox.center_y() - w[0].bbox.center_y())
                .collect(),
        );
        let pitch = b.center_y() - a.center_y();
        if mid_sentence {
            let gap_limit = intra_gap.max(2.0) * 1.65 + 4.0;
            let pitch_limit = intra_pitch.max(h) * 1.32;
            if gap > gap_limit && pitch > pitch_limit {
                return None;
            }
        } else {
            let gap_limit = intra_gap.max(2.0) * 1.35 + 2.5;
            let pitch_limit = intra_pitch.max(h) * 1.18;
            if gap > gap_limit || pitch > pitch_limit {
                return None;
            }
        }
    }
    if has_left_bullet(img, b, h) && !has_left_bullet(img, a, h) {
        return None;
    }
    let center = (dx+dr).abs()*0.5;
    let options = [
        (if indent { 0. } else { dx.abs() }, 0.5*h),
        (center, if common/(a.w+b.w-common)>=0.5 {0.4*h} else {-1.}),
        (dr.abs(), 0.4*h),
    ];
    let (error,_) = options.into_iter().filter(|(d,max)| d<=max)
        .min_by(|a,b| a.0.total_cmp(&b.0))?;
    if gap > 0. && divider(img,a,b) { return None; }
    Some(gap+1.5*error)
}

fn detect_alignment(lines: &[OcrLine], line_h: f32) -> TextAlign {
    if lines.len() <= 1 {
        return TextAlign::Left;
    }
    let (min_x, max_x) = lines.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), l| {
        (lo.min(l.bbox.x), hi.max(l.bbox.x))
    });
    let left_span = max_x - min_x;
    let (tail_min_x, tail_max_x) = lines[1..].iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), l| {
        (lo.min(l.bbox.x), hi.max(l.bbox.x))
    });
    let tail_left_span = tail_max_x - tail_min_x;
    let first_indent = lines[0].bbox.x - tail_min_x;
    if left_span <= 0.65 * line_h
        || ((1.2 * line_h..=2.8 * line_h).contains(&first_indent) && tail_left_span <= 0.65 * line_h)
    {
        return TextAlign::Left;
    }
    let (min_r, max_r) = lines.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), l| {
        let r = l.bbox.right();
        (lo.min(r), hi.max(r))
    });
    if max_r - min_r <= 0.5 * line_h {
        return TextAlign::Right;
    }
    let (min_c, max_c) = lines.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), l| {
        let c = (l.bbox.x + l.bbox.right()) * 0.5;
        (lo.min(c), hi.max(c))
    });
    let (min_w, max_w) = lines.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), l| {
        (lo.min(l.bbox.w), hi.max(l.bbox.w))
    });
    if max_c - min_c <= 0.45 * line_h && max_w - min_w > 0.5 * line_h {
        return TextAlign::Center;
    }
    TextAlign::Left
}

pub fn cluster_lines_to_paragraphs(mut lines: Vec<OcrLine>, img: &RgbaImage) -> Vec<ParagraphBlock> {
    lines.retain_mut(|line| {
        let r = &mut line.bbox;
        if ![r.x,r.y,r.w,r.h].iter().all(|v| v.is_finite()) { return false; }
        r.w = r.right().min(img.width() as f32)-r.x.max(0.);
        r.h = r.bottom().min(img.height() as f32)-r.y.max(0.);
        r.x = r.x.max(0.);
        r.y = r.y.max(0.);
        r.w>=1. && r.h>=1. && !line.text.trim().is_empty()
    });
    lines = merge_same_row_fragments(lines);
    lines.sort_by(|a,b| a.bbox.y.total_cmp(&b.bbox.y).then(a.bbox.x.total_cmp(&b.bbox.x)));
    let mut groups: Vec<Vec<OcrLine>> = vec![];
    for line in lines {
        if !LIST.is_match(&line.text) {
            let best = groups.iter().enumerate().filter_map(|(i, lines)| {
                candidate(lines, &line, img).map(|cost| (cost, i))
            }).min_by(|a,b| a.0.total_cmp(&b.0));
            if let Some((_, i)) = best {
                groups[i].push(line);
                continue;
            }
        }
        groups.push(vec![line]);
    }
    groups.into_iter().enumerate().map(|(id, lines)| {
        make_paragraph(id as u32, lines, img)
    }).collect()
}

pub fn paragraph_from_region(lines: Vec<OcrLine>, img: &RgbaImage) -> Option<ParagraphBlock> {
    paragraph_from_region_with_line_height(lines, None, img)
}

pub fn paragraph_from_region_with_line_height(
    mut lines: Vec<OcrLine>,
    line_height: Option<f32>,
    img: &RgbaImage,
) -> Option<ParagraphBlock> {
    lines.retain_mut(|line| {
        let r = &mut line.bbox;
        if ![r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()) {
            return false;
        }
        r.w = r.right().min(img.width() as f32) - r.x.max(0.);
        r.h = r.bottom().min(img.height() as f32) - r.y.max(0.);
        r.x = r.x.max(0.);
        r.y = r.y.max(0.);
        r.w >= 1. && r.h >= 1. && !line.text.trim().is_empty()
    });
    if lines.is_empty() {
        return None;
    }
    lines.sort_by(|a, b| a.bbox.y.total_cmp(&b.bbox.y).then(a.bbox.x.total_cmp(&b.bbox.x)));
    Some(make_paragraph_with_hint(0, lines, line_height, img))
}

fn median_value(mut values: Vec<f32>) -> f32 {
    let n = values.len();
    if n == 0 { return 0.; }
    values.sort_by(f32::total_cmp);
    (values[n / 2] + values[(n - 1) / 2]) * 0.5
}

// Both entry points supply nonempty lines in reading order.
fn make_paragraph(id: u32, lines: Vec<OcrLine>, img: &RgbaImage) -> ParagraphBlock {
    make_paragraph_with_hint(id, lines, None, img)
}

fn make_paragraph_with_hint(
    id: u32,
    lines: Vec<OcrLine>,
    line_height_hint: Option<f32>,
    img: &RgbaImage,
) -> ParagraphBlock {
    let bbox = lines
        .iter()
        .map(|l| l.bbox)
        .reduce(|a, b| {
            let x = a.x.min(b.x);
            let y = a.y.min(b.y);
            RectF {
                x,
                y,
                w: a.right().max(b.right()) - x,
                h: a.bottom().max(b.bottom()) - y,
            }
        }).unwrap();
    let mut median_h = median_value(lines.iter().map(|l| l.bbox.h).collect());
    let mut source_line_pitch = median_value(lines.windows(2)
        .map(|w| w[1].bbox.center_y() - w[0].bbox.center_y())
        .filter(|&d| d > 0.45 * median_h && d <= 2.5 * median_h)
        .collect());
    // Integrated OCR+translation APIs (e.g. Youdao) often return a single paragraph box
    // with `lines` empty plus a `lineheight` hint. Recover real line height & pitch from it.
    if source_line_pitch <= 0.
        && lines.len() == 1
        && let Some(lh) = line_height_hint.filter(|v| v.is_finite() && *v > 4.0)
        && bbox.h > lh * 1.55
    {
        median_h = lh;
        let est_rows = (bbox.h / lh).round().max(2.0);
        source_line_pitch = (bbox.h / est_rows).clamp(lh, lh * 1.85);
    }
    let first = &lines[0];
    let keep_top = LIST.is_match(&first.text)
        || first.bbox.x - bbox.x > 0.45 * median_h
        || has_left_bullet(img, first.bbox, median_h);
    let orig_font_size = median_h * 0.68;
    let align = detect_alignment(&lines, median_h);
    let mut block = ParagraphBlock {
        id,
        source_bbox: bbox,
        render_bbox: bbox,
        source_text: lines
            .iter()
            .map(|l| l.text.trim())
            .collect::<Vec<_>>()
            .join(" "),
        source_lines: lines,
        translated_text: String::new(),
        glyph_hitboxes: vec![],
        style: ParagraphStyle {
            align,
            orig_font_size,
            source_line_pitch,
            keep_top,
            ..Default::default()
        },
    };
    // OCR sometimes includes a hanging bullet in the first box but omits
    // it from the transcript. Check the gutter relative to the body text.
    if let Some(x) = hanging_indent(&block) {
        let first = block.source_lines[0].bbox;
        if has_left_bullet(img, RectF { x, ..first }, first.h) {
            block.style.keep_top = true;
            block.style.align = TextAlign::Left;
        }
    }
    block
}

fn hanging_indent(p: &ParagraphBlock) -> Option<f32> {
    let (first, rest) = p.source_lines.split_first()?;
    let x = rest.iter().map(|l| l.bbox.x).reduce(f32::min)?;
    let indent = (x - first.bbox.x) / first.bbox.h;
    ((0.45..=1.8).contains(&indent) && x < first.bbox.right()).then_some(x)
}

// Reserve the same gutter during inpainting, wrapping and hit testing.
// If the translation supplies its own marker, erase and redraw it once.
fn preserved_gutter(p: &ParagraphBlock) -> Option<f32> {
    if !p.style.keep_top || LIST.is_match(&p.translated_text) { return None; }
    hanging_indent(p)
}

pub fn paragraphs_from_regions(
    regions: &[(RectF, Vec<OcrLine>)],
    img: &RgbaImage,
) -> Vec<ParagraphBlock> {
    let mut out = Vec::new();
    for (_, lines) in regions {
        if lines.is_empty() {
            continue;
        }
        for mut p in cluster_lines_to_paragraphs(lines.clone(), img) {
            p.id = out.len() as u32;
            out.push(p);
        }
    }
    out
}

pub fn render_session(original: Arc<RgbaImage>, mut paragraphs: Vec<ParagraphBlock>,
    fonts: &mut FontSystem, cache: &mut SwashCache) -> TranslationOverlaySession {
    // Preserve the original pixels when a translation provider returns no text.
    let base = paint::paint_blocks(&original, &mut paragraphs, true);
    let rendered = layout_and_rasterize(&base,&mut paragraphs,fonts,cache);
    TranslationOverlaySession {
        image_width:original.width(), image_height:original.height(), dpi_scale:1.,
        original_image:original, inpainted_image:Arc::new(base), rendered_image:Arc::new(rendered),
        paragraphs, view_mode:OverlayViewMode::Translated, hovered_para_id:None, selection:None,
    }
}

pub fn hit_test(p: &ParagraphBlock, x:f32, y:f32) -> Option<usize> {
    p.glyph_hitboxes.iter().position(|h| h.rect.contains(x,y))
}

/// Finds the glyph hitbox under `(x, y)`, or the nearest glyph across all paragraphs
/// when dragging across inter-paragraph whitespace so multi-paragraph selection stays fluid.
pub fn hit_test_nearest(paragraphs: &[ParagraphBlock], x: f32, y: f32) -> Option<(u32, usize)> {
    for p in paragraphs {
        if let Some(i) = hit_test(p, x, y) {
            return Some((p.id, i));
        }
    }
    let mut best: Option<(u32, usize, f32)> = None;
    for p in paragraphs {
        for (i, h) in p.glyph_hitboxes.iter().enumerate() {
            let cx = h.rect.x + h.rect.w * 0.5;
            let cy = h.rect.y + h.rect.h * 0.5;
            let dx = x - cx;
            let dy = y - cy;
            // Weight vertical distance slightly higher so dragging horizontally on a line
            // prefers glyphs on the same line over adjacent lines.
            let d2 = dx * dx + (dy * 1.6) * (dy * 1.6);
            if best.is_none_or(|(_, _, b)| d2 < b) {
                best = Some((p.id, i, d2));
            }
        }
    }
    best.map(|(pid, idx, _)| (pid, idx))
}

/// Returns inclusive `(paragraph_vec_index, start_char_idx, end_char_idx)` spans in reading order
/// for a single- or multi-paragraph selection (supports forward and reverse dragging).
pub fn selected_ranges(
    paragraphs: &[ParagraphBlock],
    s: &TextSelection,
) -> Vec<(usize, usize, usize)> {
    let Some(sp) = paragraphs.iter().position(|p| p.id == s.start_para_id) else {
        return Vec::new();
    };
    let Some(ep) = paragraphs.iter().position(|p| p.id == s.end_para_id) else {
        return Vec::new();
    };
    let ((p0, c0), (p1, c1)) = if (sp, s.start_char_idx) <= (ep, s.end_char_idx) {
        ((sp, s.start_char_idx), (ep, s.end_char_idx))
    } else {
        ((ep, s.end_char_idx), (sp, s.start_char_idx))
    };
    let mut out = Vec::with_capacity(p1 - p0 + 1);
    for pi in p0..=p1 {
        let len = paragraphs[pi].glyph_hitboxes.len();
        if len == 0 {
            continue;
        }
        let lo = if pi == p0 { c0.min(len - 1) } else { 0 };
        let hi = if pi == p1 { c1.min(len - 1) } else { len - 1 };
        if lo <= hi {
            out.push((pi, lo, hi));
        }
    }
    out
}

/// Both endpoints are inclusive indices in logical reading order (single-paragraph helper).
pub fn slice_selected_text<'a>(p: &'a ParagraphBlock, s: &TextSelection) -> Option<&'a str> {
    if p.id != s.start_para_id || p.id != s.end_para_id {
        return None;
    }
    let (a,b) = (s.start_char_idx,s.end_char_idx);
    let start = p.glyph_hitboxes.get(a.min(b))?.byte_range.start;
    let end = p.glyph_hitboxes.get(a.max(b))?.byte_range.end;
    p.translated_text.get(start..end)
}

/// Slices selected text across one or more paragraphs in logical reading order,
/// joining distinct paragraphs with `\n`.
pub fn slice_selected_paragraphs(
    paragraphs: &[ParagraphBlock],
    s: &TextSelection,
) -> Option<String> {
    let ranges = selected_ranges(paragraphs, s);
    let mut parts = Vec::with_capacity(ranges.len());
    for (pi, lo, hi) in ranges {
        let p = &paragraphs[pi];
        let start = p.glyph_hitboxes.get(lo)?.byte_range.start;
        let end = p.glyph_hitboxes.get(hi)?.byte_range.end;
        if let Some(chunk) = p.translated_text.get(start..end) {
            parts.push(chunk);
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n"))
}

#[cfg(test)]
mod tests;
