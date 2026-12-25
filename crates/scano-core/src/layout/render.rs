use super::*;
use cosmic_text::{Attrs, Buffer, Color, Metrics, Shaping, SwashContent, Weight, Wrap};
use image::{Pixel, Rgba};
use unicode_segmentation::UnicodeSegmentation;

static MASK_ALPHA: LazyLock<[u8; 256]> = LazyLock::new(|| {
    std::array::from_fn(|i| ((i as f32 / 255.).powf(0.90) * 255.).round() as u8)
});

/// Finds the byte end of a translated inline heading prefix:
/// - Leading bracket tags (`【核心优势】`, `[提示]`, `「注意」`, with optional trailing `：`/`:`)
/// - Colon prefixes (`即时止痒：`, `双倍价值包（2x20g）：`)
fn translated_bold_prefix_end(text: &str) -> Option<usize> {
    if let Some(end) = super::bracket_prefix_end(text)
        && text[end..].trim().chars().count() >= 3
    {
        return Some(end);
    }
    let (idx, ch) = text.char_indices().find(|&(_, c)| c == '：' || c == ':')?;
    let prefix = text[..idx].trim();
    let end = idx + ch.len_utf8();
    let body = text[end..].trim();
    let p_len = prefix.chars().count();
    let b_len = body.chars().count();
    if !(1..=20).contains(&p_len) || b_len < 3 {
        return None;
    }
    if prefix.chars().any(|c| matches!(c, '。' | '！' | '？' | '.' | '!' | '?' | '\n')) {
        return None;
    }
    Some(end)
}

/// Fallback check for explicit CJK bracketed heading tags (`【...】` / `「...」` / `『...』`)
/// directly in the translated text, recovering bolding when source OCR misreads a bracket.
fn translated_explicit_bracket_end(text: &str) -> Option<usize> {
    let first = text.trim_start().chars().next()?;
    if !matches!(first, '【' | '「' | '『') {
        return None;
    }
    let end = super::bracket_prefix_end(text)?;
    (text[end..].trim().chars().count() >= 3).then_some(end)
}

fn shape(fonts:&mut FontSystem, p:&ParagraphBlock, size:f32) -> (Buffer,f32,f32,f32) {
    let ratio = (size/p.style.orig_font_size-0.62)/0.13;
    let pitch = p.style.source_line_pitch;
    let follow_pitch = pitch > 0. && (p.source_lines.len() > 1 || p.source_bbox.h > pitch * 1.45);
    let mut height = if follow_pitch {
        pitch.clamp(size * 1.32, size * 1.85)
    } else {
        size * (1.22 + 0.12 * ratio.clamp(0., 1.))
    };
    let mut buf = Buffer::new(fonts,Metrics::new(size,height));
    buf.set_size(fonts,Some(p.render_bbox.w),None);
    buf.set_wrap(fonts,Wrap::WordOrGlyph);
    if p.style.is_heading {
        buf.set_text(
            fonts,
            &p.translated_text,
            &Attrs::new().weight(Weight::SEMIBOLD),
            Shaping::Advanced,
            None,
        );
    } else if let Some(end) = if p.style.bold_prefix {
        translated_bold_prefix_end(&p.translated_text)
    } else {
        translated_explicit_bracket_end(&p.translated_text)
    } {
        let spans = [
            (&p.translated_text[..end], Attrs::new().weight(Weight::BOLD)),
            (&p.translated_text[end..], Attrs::new()),
        ];
        buf.set_rich_text(fonts, spans, &Attrs::new(), Shaping::Advanced, None);
    } else {
        buf.set_text(fonts, &p.translated_text, &Attrs::new(), Shaping::Advanced, None);
    }
    buf.shape_until_scroll(fonts,false);
    if follow_pitch {
        // At a fixed width and font size, line spacing does not affect wrapping.
        // Tighten before shrinking when overflowing, and gently relax when fewer
        // translated lines leave vertical room inside the source paragraph box.
        let rows = buf.layout_runs().count().max(1);
        let available = p.source_bbox.h / rows as f32;
        let next_height = if available < height {
            available.max(size * 1.10)
        } else if rows >= 2 && available > height * 1.05 {
            let relax_cap = (pitch * 1.35).max(size * 1.65);
            available.min(relax_cap)
        } else {
            height
        };
        if (next_height - height).abs() > 0.05 {
            height = next_height;
            buf.set_metrics(fonts, Metrics::new(size, height));
            buf.shape_until_scroll(fonts, false);
        }
    }
    let needed = buf.layout_runs().map(|run| run.line_top+run.line_height).fold(0.,f32::max);
    let max_line_w = buf.layout_runs().map(|run| run.line_w).fold(0.,f32::max);
    // Fractional run heights can accumulate a few ulps at the lower edge.
    let needed = if (needed - p.source_bbox.h).abs() < 0.001 { p.source_bbox.h } else { needed };
    (buf,height,needed,max_line_w)
}

fn fit(fonts:&mut FontSystem,p:&mut ParagraphBlock,extra:f32) -> Buffer {
    let is_multiline = p.source_lines.len() > 1
        || (p.style.source_line_pitch > 0. && p.source_bbox.h > p.style.source_line_pitch * 1.45);
    let mut high = if !is_multiline {
        (p.source_bbox.h / 1.15)
            .min(p.style.orig_font_size * 1.45)
            .max(p.style.orig_font_size)
    } else {
        let pitch = p.style.source_line_pitch;
        let pitch_cap = if pitch > 0. { pitch * 0.88 } else { p.source_bbox.h / 1.15 };
        (p.style.orig_font_size * 1.38).min(pitch_cap)
    }
    .min(p.render_bbox.w.max(p.style.orig_font_size));
    let mut low = high.min(11_f32.max(p.style.orig_font_size*0.62));
    let h = p.source_bbox.h;
    let fits = |needed_h:f32, max_line_w:f32| needed_h <= h && max_line_w <= p.render_bbox.w + 1.;
    let mut best = shape(fonts,p,high);
    if fits(best.2,best.3) {
        low=high;
    } else {
        best=shape(fonts,p,low);
        if fits(best.2,best.3) {
            for _ in 0..10 {
                if high-low<=0.5 { break; }
                let mid = (low+high)*0.5;
                let candidate = shape(fonts,p,mid);
                if fits(candidate.2,candidate.3) {
                    low=mid;
                    best=candidate;
                } else { high=mid; }
            }
        }
    }
    p.render_bbox.h=h.max(best.2.min(h+extra));
    p.style.fitted_font_size=low;
    p.style.line_height=best.1;
    p.style.is_truncated=best.2>p.render_bbox.h;
    best.0
}

fn draw(img:&mut RgbaImage,p:&mut ParagraphBlock,buf:&Buffer,
    fonts:&mut FontSystem,cache:&mut SwashCache) {
    let r = p.render_bbox;
    let content_h = buf.layout_runs().map(|run| run.line_top+run.line_height).fold(0.,f32::max);
    let y_offset = if p.style.keep_top {
        0.
    } else if p.source_lines.len() >= 2 {
        if buf.layout_runs().count() < p.source_lines.len() {
            ((r.h - content_h).max(0.) * 0.30).min(p.style.source_line_pitch * 0.5)
        } else {
            0.
        }
    } else {
        (r.h - content_h).max(0.) * 0.5
    };
    let [red,green,blue,_] = p.style.fg_color;
    let color = Color::rgb(red,green,blue);
    // LayoutGlyph offsets are line-relative, including across soft wraps.
    let mut starts = vec![0];
    let text = &p.translated_text;
    for (i,c) in text.char_indices() {
        if c=='\n' || (c=='\r' && !text[i+1..].starts_with('\n')) { starts.push(i+1); }
    }
    // When `keep_top` aligns a bulleted/list paragraph to line 0, cosmic-text's
    // top half-leading ((line_height - font_size) / 2) pushes line 0 ink below the
    // preserved left bullet dot. Trim that top half-leading so line 0 centers with "•".
    let top_trim = if p.style.keep_top {
        let first_h = p.source_lines.first().map_or(p.style.fitted_font_size, |l| l.bbox.h);
        ((p.style.line_height - p.style.fitted_font_size) * 0.5)
            .min(((p.style.line_height - first_h) * 0.5).max(0.))
            .max(0.)
    } else {
        0.
    };
    let clip_top = (r.y - top_trim).max(0.);
    let stroke_shade = if p.style.needs_stroke {
        Some(if contrast_ratio(p.style.fg_color, [255; 4]) > 4.5 { 255u8 } else { 0u8 })
    } else {
        None
    };
    let (img_w, img_h) = (img.width() as i32, img.height() as i32);
    let (rx0, rx1) = (r.x.ceil() as i32, r.right().ceil() as i32);
    let (ry0, ry1) = (clip_top.ceil() as i32, r.bottom().ceil() as i32);
    for (index,run) in buf.layout_runs().enumerate() {
        let y = r.y+y_offset+run.line_top;
        if y>=r.bottom() { break; }
        let left = run.glyphs.iter().map(|g| g.x).reduce(f32::min).unwrap_or(0.);
        let x = r.x-left+match p.style.align {
            TextAlign::Left => 0.,
            TextAlign::Center => (r.w-run.line_w)*0.5,
            TextAlign::Right => r.w-run.line_w,
        };
        if run.line_w>r.w { p.style.is_truncated=true; }
        let Some(&base) = starts.get(run.line_i) else { continue };
        let baseline = (r.y + y_offset + run.line_y - top_trim).round();
        for g in run.glyphs {
            let physical = g.physical((x,baseline),1.);
            let mask = cache.get_image(fonts, physical.cache_key).as_ref()
                .is_some_and(|image| matches!(image.content, SwashContent::Mask));
            cache.with_pixels(fonts,physical.cache_key,color,|dx,dy,c| {
                let px = physical.x+dx;
                let py = physical.y+dy;
                let mut blend = |a:i32,b:i32,ink:Rgba<u8>| {
                    if a >= rx0 && a < rx1 && b >= ry0 && b < ry1
                        && a >= 0 && a < img_w && b >= 0 && b < img_h
                    {
                        img[(a as u32,b as u32)].blend(&ink);
                    }
                };
                if let Some(shade) = stroke_shade {
                    blend(px+1,py+1,Rgba([shade,shade,shade,c.a()/3]));
                }
                let mut rgba = c.as_rgba();
                if mask { rgba[3] = MASK_ALPHA[rgba[3] as usize]; }
                blend(px,py,Rgba(rgba));
            });
            let Some(cluster) = text.get(base+g.start..base+g.end) else { continue };
            let count = cluster.graphemes(true).count();
            if count==0 || g.w<=0. { continue; }
            let width = g.w/count as f32;
            for (k,(offset,part)) in cluster.grapheme_indices(true).enumerate() {
                let slot = if g.level.is_rtl() { count-1-k } else { k };
                let origin = x+g.x+slot as f32*width;
                let start = base+g.start+offset;
                let rect = RectF {
                    x:origin.max(r.x), y,
                    w:(origin+width).min(r.right())-origin.max(r.x),
                    h:run.line_height.min(r.bottom()-y),
                };
                if rect.w>0. {
                    p.glyph_hitboxes.push(CharHitBox {
                        byte_range:start..start+part.len(),rect,line_index:index,
                    });
                }
            }
        }
    }
    p.glyph_hitboxes.sort_by_key(|h| h.byte_range.start);
    p.glyph_hitboxes.dedup_by(|a,b| {
        if a.byte_range!=b.byte_range { return false; }
        let right = a.rect.right().max(b.rect.right());
        b.rect.x = a.rect.x.min(b.rect.x);
        b.rect.w = right-b.rect.x;
        true
    });
}

pub fn layout_and_rasterize(base:&RgbaImage, paragraphs:&mut [ParagraphBlock],
    fonts:&mut FontSystem,cache:&mut SwashCache) -> RgbaImage {
    let mut out=base.clone();
    let boxes: Vec<_> = paragraphs.iter().map(|p| p.source_bbox).collect();
    let mut buffers: Vec<Option<Buffer>> = Vec::with_capacity(paragraphs.len());
    let mut extras: Vec<f32> = Vec::with_capacity(paragraphs.len());
    for p in paragraphs.iter_mut() {
        let r=p.source_bbox;
        p.render_bbox=r;
        if let Some(x) = preserved_gutter(p) {
            p.render_bbox.x = x;
            p.render_bbox.w = r.right() - x;
        }
        p.glyph_hitboxes.clear();
        if p.translated_text.is_empty() || p.style.orig_font_size<=0. {
            buffers.push(None);
            extras.push(0.);
            continue;
        }
        let next = boxes.iter().filter(|b| b.y>r.y && overlap(r,**b)>0.)
            .map(|b| b.y).fold(base.height() as f32,f32::min);
        let extra = (next-r.bottom()-4.).clamp(0.,0.45*r.h);
        let buf = fit(fonts,p,extra);
        buffers.push(Some(buf));
        extras.push(extra);
    }

    // Normalize fitted_font_size across all peer paragraphs with similar orig_font_size (<= 20%).
    let mut peer_indices: Vec<usize> = paragraphs
        .iter()
        .enumerate()
        .filter(|(i, _)| buffers[*i].is_some())
        .map(|(i, _)| i)
        .collect();
    peer_indices.sort_by(|&a, &b| {
        paragraphs[a]
            .style
            .orig_font_size
            .total_cmp(&paragraphs[b].style.orig_font_size)
    });

    let mut groups: Vec<Vec<usize>> = Vec::new();
    for idx in peer_indices {
        let sz = paragraphs[idx].style.orig_font_size;
        if let Some(group) = groups.last_mut() {
            let base_sz = paragraphs[group[0]].style.orig_font_size;
            if base_sz > 0. && (sz - base_sz) / base_sz <= 0.25 {
                group.push(idx);
                continue;
            }
        }
        groups.push(vec![idx]);
    }

    for group in groups {
        if group.len() <= 1 {
            continue;
        }
        let preferred = median_value(group
            .iter()
            .map(|&i| paragraphs[i].style.fitted_font_size)
            .collect());
        for i in group {
            let individual = paragraphs[i].style.fitted_font_size;
            if individual > preferred {
                let target = preferred.max(individual * 0.92);
                if individual > target {
                    let (buf, line_height, needed, _) = shape(fonts, &paragraphs[i], target);
                    let h = paragraphs[i].source_bbox.h;
                    paragraphs[i].render_bbox.h = h.max(needed.min(h + extras[i]));
                    paragraphs[i].style.fitted_font_size = target;
                    paragraphs[i].style.line_height = line_height;
                    paragraphs[i].style.is_truncated = needed > paragraphs[i].render_bbox.h;
                    buffers[i] = Some(buf);
                }
            } else if individual < preferred {
                // DBNet box-height jitter can slightly under-estimate `orig_font_size` on one
                // peer paragraph; promote it to the peer median `preferred` whenever it fits cleanly.
                let (buf, line_height, needed, max_w) = shape(fonts, &paragraphs[i], preferred);
                let h = paragraphs[i].source_bbox.h;
                if max_w <= paragraphs[i].render_bbox.w + 0.5 && needed <= h + extras[i] {
                    paragraphs[i].render_bbox.h = h.max(needed.min(h + extras[i]));
                    paragraphs[i].style.fitted_font_size = preferred;
                    paragraphs[i].style.line_height = line_height;
                    paragraphs[i].style.is_truncated = false;
                    buffers[i] = Some(buf);
                }
            }
        }
    }

    for (p, buf) in paragraphs.iter_mut().zip(buffers) {
        if let Some(buf) = buf {
            draw(&mut out, p, &buf, fonts, cache);
        }
    }
    out
}
