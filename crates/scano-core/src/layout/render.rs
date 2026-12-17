use super::*;
use cosmic_text::{Attrs, Buffer, Color, Metrics, Shaping, Wrap};
use image::{Pixel, Rgba};
use unicode_segmentation::UnicodeSegmentation;

fn shape(fonts:&mut FontSystem, p:&ParagraphBlock, size:f32) -> (Buffer,f32,f32,f32) {
    let ratio = (size/p.style.orig_font_size-0.62)/0.13;
    let height = size*(1.1+0.1*ratio.clamp(0.,1.));
    let mut buf = Buffer::new(fonts,Metrics::new(size,height));
    buf.set_size(fonts,Some(p.source_bbox.w),None);
    buf.set_wrap(fonts,Wrap::WordOrGlyph);
    buf.set_text(fonts,&p.translated_text,Attrs::new(),Shaping::Advanced);
    buf.shape_until_scroll(fonts,false);
    let needed = buf.layout_runs().map(|run| run.line_top+run.line_height).fold(0.,f32::max);
    let max_line_w = buf.layout_runs().map(|run| run.line_w).fold(0.,f32::max);
    (buf,height,needed,max_line_w)
}

fn fit(fonts:&mut FontSystem,p:&mut ParagraphBlock,extra:f32) -> Buffer {
    let mut high = (p.source_bbox.h / 1.12).max(p.style.orig_font_size)
        .min(p.source_bbox.w.max(p.style.orig_font_size));
    let mut low = high.min(11_f32.max(p.style.orig_font_size*0.62));
    let h = p.source_bbox.h;
    let fits = |needed_h:f32, max_line_w:f32| needed_h <= h && max_line_w <= p.source_bbox.w + 1.;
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
    let y_offset = (r.h-content_h).max(0.)*0.5;
    let [red,green,blue,_] = p.style.fg_color;
    let color = Color::rgb(red,green,blue);
    // LayoutGlyph offsets are line-relative, including across soft wraps.
    let mut starts = vec![0];
    let text = &p.translated_text;
    for (i,c) in text.char_indices() {
        if c=='\n' || (c=='\r' && !text[i+1..].starts_with('\n')) { starts.push(i+1); }
    }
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
        for g in run.glyphs {
            let physical = g.physical((x,r.y+y_offset+run.line_y),1.);
            cache.with_pixels(fonts,physical.cache_key,color,|dx,dy,c| {
                let px = physical.x+dx;
                let py = physical.y+dy;
                let mut blend = |a:i32,b:i32,ink:Rgba<u8>| {
                    if r.contains(a as f32,b as f32) && (a as u32)<img.width() && (b as u32)<img.height() {
                        img[(a as u32,b as u32)].blend(&ink);
                    }
                };
                if p.style.needs_stroke {
                    let shade = if contrast_ratio(p.style.fg_color,[255;4])>4.5 {255} else {0};
                    blend(px+1,py+1,Rgba([shade,shade,shade,c.a()/3]));
                }
                blend(px,py,Rgba(c.as_rgba()));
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
    for p in paragraphs {
        let r=p.source_bbox;
        p.render_bbox=r;
        p.glyph_hitboxes.clear();
        if p.translated_text.is_empty() || p.style.orig_font_size<=0. { continue; }
        let next = boxes.iter().filter(|b| b.y>r.y && overlap(r,**b)>0.)
            .map(|b| b.y).fold(base.height() as f32,f32::min);
        let extra = (next-r.bottom()-4.).clamp(0.,0.45*r.h);
        let buf = fit(fonts,p,extra);
        draw(&mut out,p,&buf,fonts,cache);
    }
    out
}
