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
    Regex::new(r"^\s*(\d+[.)）、]|[•·\-*▪▸◆]|\[[ xX]\])").unwrap()
});

fn overlap(a: RectF, b: RectF) -> f32 {
    a.right().min(b.right()) - a.x.max(b.x)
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

fn candidate(group: &[OcrLine], b: RectF, img: &RgbaImage) -> Option<(f32, TextAlign)> {
    let last = group.last()?;
    let a = last.bbox;
    let h = (a.h+b.h)*0.5;
    let gap = b.y-a.bottom();
    let common = overlap(a,b);
    if (a.h-b.h).abs() > 0.25*a.h.min(b.h) || !(-0.15*h..=0.85*h).contains(&gap)
        || common <= 0. || (a.w < 0.65*b.w && !last.text.trim_end().ends_with(
            &['。','！','？','.','!','?',':','：','；',';'][..])) {
        return None;
    }
    let dx = a.x-b.x;
    let dr = a.right()-b.right();
    let center = (dx+dr).abs()*0.5;
    let indent = group.len()==1 && (1.5*h..=2.5*h).contains(&dx);
    let options = [
        (if indent { 0. } else { dx.abs() }, 0.5*h, TextAlign::Left),
        (center, if common/(a.w+b.w-common)>=0.5 {0.4*h} else {-1.}, TextAlign::Center),
        (dr.abs(), 0.4*h, TextAlign::Right),
    ];
    let (error,_,align) = options.into_iter().filter(|(d,max,_)| d<=max)
        .min_by(|a,b| a.0.total_cmp(&b.0))?;
    if gap > 0. && divider(img,a,b) { return None; }
    Some((gap+1.5*error,align))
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
    lines.sort_by(|a,b| a.bbox.y.total_cmp(&b.bbox.y).then(a.bbox.x.total_cmp(&b.bbox.x)));
    let mut groups: Vec<(Vec<OcrLine>,TextAlign)> = vec![];
    for line in lines {
        if !LIST.is_match(&line.text) {
            let best = groups.iter().enumerate().filter_map(|(i,(lines,_))| {
                candidate(lines,line.bbox,img).map(|(cost,align)| (cost,i,align))
            }).min_by(|a,b| a.0.total_cmp(&b.0));
            if let Some((_,i,align)) = best {
                if align != TextAlign::Left { groups[i].1 = align; }
                groups[i].0.push(line);
                continue;
            }
        }
        groups.push((vec![line],TextAlign::Left));
    }
    groups.into_iter().enumerate().map(|(id,(lines,align))| {
        let bbox = lines.iter().map(|l| l.bbox).reduce(|a,b| {
            let x = a.x.min(b.x);
            let y = a.y.min(b.y);
            RectF { x,y,w:a.right().max(b.right())-x,h:a.bottom().max(b.bottom())-y }
        }).unwrap();
        let mut heights: Vec<_> = lines.iter().map(|l| l.bbox.h).collect();
        heights.sort_by(f32::total_cmp);
        let n = heights.len();
        let orig_font_size = (heights[n/2]+heights[(n-1)/2])*0.41;
        ParagraphBlock {
            id:id as u32, source_bbox:bbox, render_bbox:bbox,
            source_text:lines.iter().map(|l| l.text.trim()).collect::<Vec<_>>().join(" "),
            source_lines:lines, translated_text:String::new(), glyph_hitboxes:vec![],
            style:ParagraphStyle { align, orig_font_size, ..Default::default() },
        }
    }).collect()
}

pub fn render_session(original: Arc<RgbaImage>, mut paragraphs: Vec<ParagraphBlock>,
    fonts: &mut FontSystem, cache: &mut SwashCache) -> TranslationOverlaySession {
    // Preserve the original pixels when a translation provider returns no text.
    let mut base = (*original).clone();
    for p in &mut paragraphs {
        if !p.translated_text.trim().is_empty() {
            paint::paint_block(&original, &mut base, p);
        }
    }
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

/// Both endpoints are inclusive indices in logical reading order.
pub fn slice_selected_text<'a>(p: &'a ParagraphBlock, s: &TextSelection) -> Option<&'a str> {
    if p.id != s.para_id { return None; }
    let (a,b) = (s.start_char_idx,s.end_char_idx);
    let start = p.glyph_hitboxes.get(a.min(b))?.byte_range.start;
    let end = p.glyph_hitboxes.get(a.max(b))?.byte_range.end;
    p.translated_text.get(start..end)
}

#[cfg(test)]
mod tests;
