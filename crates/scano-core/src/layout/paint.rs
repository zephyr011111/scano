use super::*;
use image::Rgba;
use std::array::from_fn;

type Color = [u8;4];

fn median(colors: &[Color]) -> Color {
    if colors.is_empty() { return [255;4]; }
    from_fn(|i| {
        let mut values: Vec<_> = colors.iter().map(|p| p[i]).collect();
        *values.select_nth_unstable(colors.len()/2).1
    })
}

fn spread(colors: &[Color]) -> f32 {
    let n = colors.len().max(1) as f32;
    (0..3).map(|i| {
        let mean = colors.iter().map(|p| p[i] as f32).sum::<f32>()/n;
        (colors.iter().map(|p| (p[i] as f32-mean).powi(2)).sum::<f32>()/n).sqrt()
    }).fold(0.,f32::max)
}

fn luminance(c: Color) -> f32 {
    let [r,g,b,_] = c.map(|v| {
        let x = v as f32/255.;
        if x<=0.04045 { x/12.92 } else { ((x+0.055)/1.055).powf(2.4) }
    });
    0.2126*r+0.7152*g+0.0722*b
}

pub fn contrast_ratio(a: Color,b: Color) -> f32 {
    let (x,y) = (luminance(a),luminance(b));
    (x.max(y)+0.05)/(x.min(y)+0.05)
}

pub fn ensure_wcag_contrast(mut fg: Color,bg: Color) -> Color {
    fg[3] = 255;
    let ratio = contrast_ratio(fg, bg);
    if ratio >= 6. { return fg; }
    let black = [0, 0, 0, 255];
    let white = [255; 4];
    let best = if contrast_ratio(black, bg) > contrast_ratio(white, bg) { black } else { white };
    if ratio < 4.5 { return best; }

    // Move along the same hue toward the endpoint on this side of the background.
    let end = if luminance(fg) < luminance(bg) { black } else { white };
    let goal = contrast_ratio(end, bg).min(6.);
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..10 {
        let mid = (lo + hi) * 0.5;
        if contrast_ratio(mix(fg, end, mid), bg) >= goal { hi = mid; } else { lo = mid; }
    }
    mix(fg, end, hi)
}

fn distance(a: Color,b: Color) -> u32 {
    [2,4,3].into_iter().enumerate().map(|(i,w)| w*(a[i].abs_diff(b[i]) as u32).pow(2)).sum()
}

// Maximize between-class variance over quantized squared distances.
fn otsu(hist: &[usize;256]) -> usize {
    let n: usize = hist.iter().sum();
    let total: usize = hist.iter().enumerate().map(|(i,k)| i*k).sum();
    let (mut count,mut sum,mut threshold,mut best) = (0,0,0,0.);
    for (i,&k) in hist.iter().enumerate() {
        count += k;
        sum += i*k;
        if count==n { break; }
        if count==0 { continue; }
        let delta = sum as f64/count as f64 - (total-sum) as f64/(n-count) as f64;
        let score = count as f64*(n-count) as f64*delta*delta;
        if score>best { best=score; threshold=i; }
    }
    threshold
}

fn mix(a:Color,b:Color,t:f32) -> Color {
    from_fn(|i| ((1.-t)*a[i] as f32+t*b[i] as f32).round() as u8)
}

fn erase(img:&RgbaImage,out:&mut RgbaImage,r:RectF, lines:&[OcrLine], guard_left:bool) -> (Color,Color,bool,bool) {
    let (w,h) = img.dimensions();
    let (x0,y0) = (r.x as u32,r.y as u32);
    let (x1,y1) = ((r.right().ceil() as u32).min(w),(r.bottom().ceil() as u32).min(h));
    if x0>=x1 || y0>=y1 { return ([0;4],[255;4],false,false); }
    let limit = if guard_left { x0 } else { 0 };
    let left = x0.saturating_sub(1);
    let top = y0.saturating_sub(1);
    let right = (x1+1).min(w);
    let bottom = (y1+1).min(h);
    let mut ring = vec![];
    let mut edges: [Vec<Color>;4] = Default::default();
    for y in top.saturating_sub(2)..(bottom+2).min(h) {
        for x in left.saturating_sub(2)..(right+2).min(w) {
            let side = if y<top {0} else if y>=bottom {1}
                else if x<left {2} else if x>=right {3} else {continue};
            let c = img[(x,y)].0;
            ring.push(c);
            edges[side].push(c);
        }
    }
    if ring.is_empty() {
        ring.extend((x0..x1).map(|x| img[(x,y0)].0));
    }
    let bg = median(&ring);
    // Sparse descenders in the sampling ring can dominate its raw variance.
    let near: Vec<_> = ring.iter().copied()
        .filter(|c| (0..3).all(|i| c[i].abs_diff(bg[i])<=8)).collect();
    let sigma = spread(&ring);
    let solid = near.len()*10>=ring.len()*9 && spread(&near)<=6.;
    let gradient = sigma>6. && edges.chunks_exact(2).any(|pair|
        pair.iter().all(|e| !e.is_empty() && spread(e)<=5.));
    let complex = !solid && !gradient;

    // Repeated texture colors can be far from the median. Exclude common
    // background bins before Otsu so they don't become a dense stroke mask.
    let bin_for = |[r,g,b,_]: Color| {
        ((r as usize >> 5) << 6) | ((g as usize >> 5) << 3) | (b as usize >> 5)
    };
    let mut background_bins = [0usize;512];
    if complex {
        for &c in &ring { background_bins[bin_for(c)] += 1; }
    }
    let mut pixels = vec![];
    let mut hist = [0usize;256];
    for y in y0..y1 {
        for x in x0..x1 {
            let c = img[(x,y)].0;
            let d = distance(c,bg);
            let bin = (d/2295) as usize;
            if complex && background_bins[bin_for(c)] * 10 >= ring.len() {
                hist[0] += 1;
                continue;
            }
            hist[bin]+=1;
            pixels.push((d,bin,x,y,c));
        }
    }
    let threshold = otsu(&hist);
    pixels.retain(|p| p.1>threshold);
    let half = pixels.len().div_ceil(2);
    if half<pixels.len() { pixels.select_nth_unstable_by(half,|a,b| b.0.cmp(&a.0)); }
    let fg = median(&pixels[..half].iter().map(|p| p.4).collect::<Vec<_>>());

    if solid {
        let pad = (r.h * 0.07).round().clamp(1., 3.) as u32;
        let descent = (r.h * 0.14).round().clamp(2., 5.) as u32;
        let left = x0.saturating_sub(pad).max(limit);
        let right = x1.saturating_add(pad).min(w);
        let mut ceiling = 0;
        let mut floor = h;
        for other in lines {
            let b = other.bbox;
            if b.right() <= left as f32 || b.x >= right as f32 { continue; }
            if b.bottom() <= r.y { ceiling = ceiling.max(b.bottom().ceil() as u32); }
            if b.y >= r.bottom() { floor = floor.min(b.y as u32); }
        }
        let top = y0.saturating_sub(pad).max(ceiling.min(y0));
        let bottom = y1.saturating_add(descent).min(floor.max(y1));
        for y in top..bottom {
            for x in left..right { out[(x,y)] = Rgba(bg); }
        }

        // Extend only short ink runs, including lighter subpixel fringes.
        // A continuous rule or a dense row is unlikely to be a descender.
        let ink = |c| {
            let d = distance(c,bg);
            d > 9*18*18 && distance(c,fg) < d
        };
        let start = left.saturating_sub(3).max(limit);
        let end = right.saturating_add(3).min(w);
        for y in top.saturating_sub(3).max(ceiling)..bottom.saturating_add(3).min(floor) {
            let outside = y < top || y >= bottom;
            if outside && (left..right).filter(|&x| ink(img[(x,y)].0)).count() as u32
                > (right-left)/3 { continue; }
            for x in start..end {
                if !outside && (left..right).contains(&x) { continue; }
                if distance(img[(x,y)].0,bg) > 9*8*8
                    && (x.saturating_sub(1)..=(x+1).min(w-1)).any(|i| ink(img[(i,y)].0))
                {
                    out[(x,y)] = Rgba(bg);
                }
            }
        }
    } else if complex {
        // Dilate the stroke mask, seed with background and diffuse only inside it.
        let mut mask = vec![false; ((right-left)*(bottom-top)) as usize];
        for (_,_,x,y,_) in pixels {
            for j in y.saturating_sub(1)..=(y+1).min(h-1) {
                for i in x.saturating_sub(1).max(limit)..=(x+1).min(w-1) {
                    mask[((j-top)*(right-left)+i-left) as usize]=true;
                }
            }
        }
        let mut points = vec![];
        for (k,marked) in mask.into_iter().enumerate() {
            if marked {
                let point = (left+k as u32%(right-left),top+k as u32/(right-left));
                out[point]=Rgba(bg);
                points.push(point);
            }
        }
        for _ in 0..5 {
            for &(x,y) in &points {
                let mut sum = [0u32;4];
                let mut n = 0;
                for j in y.saturating_sub(1)..=(y+1).min(h-1) {
                    for i in x.saturating_sub(1).max(limit)..=(x+1).min(w-1) {
                        for (s,v) in sum.iter_mut().zip(out[(i,j)].0) { *s+=v as u32; }
                        n+=1;
                    }
                }
                out[(x,y)]=Rgba(sum.map(|v| (v/n) as u8));
            }
        }
    } else {
        let (l,t) = (left.saturating_sub(1),top.saturating_sub(1));
        let (end_x,end_y) = (right.min(w-1),bottom.min(h-1));
        for y in top..bottom {
            for x in left.max(limit)..right {
                out[(x,y)] = Rgba({
                    let u = (x-l) as f32/(end_x-l).max(1) as f32;
                    let v = (y-t) as f32/(end_y-t).max(1) as f32;
                    mix(mix(img[(l,t)].0,img[(end_x,t)].0,u),
                        mix(img[(l,end_y)].0,img[(end_x,end_y)].0,u),v)
                });
            }
        }
    }
    (fg,bg,complex,solid)
}

// Inspect the original pixels, before text padding can split a component.
// A one-pixel halo detects connections across any side of the search window.
fn erase_icon(img: &RgbaImage, out: &mut RgbaImage, area: RectF, bg: Color, line_h: f32) {
    let x0 = area.x.ceil() as u32;
    let x1 = (area.right() as u32).min(img.width());
    let y0 = area.y.floor() as u32;
    let y1 = (area.bottom().ceil() as u32).min(img.height());
    if x0 >= x1 || y0 >= y1 { return; }
    let width = (x1 - x0) as usize;
    let mut seen = vec![false; width * (y1 - y0) as usize];
    let index = |x: u32, y: u32| (y - y0) as usize * width + (x - x0) as usize;
    let ink = |x, y| distance(img[(x, y)].0, bg) > 9 * 12 * 12;
    let mut component = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            if seen[index(x, y)] || !ink(x, y) { continue; }
            component.clear();
            component.push((x, y));
            seen[index(x, y)] = true;
            let (mut left, mut right, mut bottom) = (x, x, y);
            let mut isolated = true;
            let mut cursor = 0;
            while cursor < component.len() {
                let (i, j) = component[cursor];
                cursor += 1;
                left = left.min(i);
                right = right.max(i);
                bottom = bottom.max(j);
                for ny in j.saturating_sub(1)..=(j + 1).min(img.height() - 1) {
                    for nx in i.saturating_sub(1)..=(i + 1).min(img.width() - 1) {
                        if !ink(nx, ny) { continue; }
                        if !(x0..x1).contains(&nx) || !(y0..y1).contains(&ny) {
                            isolated = false;
                        } else if !seen[index(nx, ny)] {
                            seen[index(nx, ny)] = true;
                            component.push((nx, ny));
                        }
                    }
                }
            }
            let w = (right - left + 1) as f32;
            let h = (bottom - y + 1) as f32;
            if isolated && (0.45 * line_h..=1.3 * line_h).contains(&h)
                && (0.4 * line_h..=1.5 * line_h).contains(&w)
                && (0.5..=1.8).contains(&(w / h))
                && component.len() as f32 >= 0.12 * w * h
            {
                for &point in &component { out[point] = Rgba(bg); }
            }
        }
    }
}

fn icon_area(lines: &[OcrLine]) -> Option<RectF> {
    let (first, rest) = lines.split_first()?;
    let r = first.bbox;
    let x = rest.iter().map(|line| line.bbox.x).reduce(f32::min)?;
    let w = r.x - x;
    if w <= 0.45 * r.h || w > 2.4 * r.h { return None; }
    let top = (r.h * 0.07).round().clamp(1., 3.);
    let bottom = (r.h * 0.14).round().clamp(2., 5.);
    Some(RectF { x, y: r.y - top, w, h: r.h + top + bottom })
}

fn intersects(a: RectF, b: RectF) -> bool {
    overlap(a, b) > 0. && a.bottom() > b.y && b.bottom() > a.y
}

pub fn analyze_and_inpaint(img:&RgbaImage, paragraphs:&mut [ParagraphBlock]) -> RgbaImage {
    paint_blocks(img, paragraphs, false)
}

pub(super) fn paint_blocks(img: &RgbaImage, paragraphs: &mut [ParagraphBlock], translated_only: bool) -> RgbaImage {
    let mut out = img.clone();
    let boxes: Vec<_> = paragraphs.iter().map(|p| p.source_bbox).collect();
    for (i, p) in paragraphs.iter_mut().enumerate() {
        if translated_only && p.translated_text.trim().is_empty() { continue; }
        let area = icon_area(&p.source_lines);
        let (mut foreground, mut background) = (vec![], vec![]);
        p.style.needs_stroke = false;
        for (j, line) in p.source_lines.iter().enumerate() {
            let guard_left = j == 0 && (area.is_some() || p.style.keep_top);
            let mut rect = line.bbox;
            if j == 0 {
                if let Some(x) = preserved_gutter(p) {
                    rect.w = rect.right() - x;
                    rect.x = x;
                }
            }
            let (fg, bg, complex, solid) = erase(img, &mut out, rect, &p.source_lines, guard_left);
            if j == 0 && solid {
                if let Some(a) = area {
                    if !boxes.iter().enumerate().any(|(k, &b)| k != i && intersects(a, b))
                        && !p.source_lines[1..].iter().any(|l| intersects(a, l.bbox))
                    {
                        erase_icon(img, &mut out, a, bg, line.bbox.h);
                    }
                }
            }
            foreground.push(fg);
            background.push(bg);
            p.style.needs_stroke |= complex;
        }
        p.style.bg_color = median(&background);
        p.style.fg_color = ensure_wcag_contrast(median(&foreground), p.style.bg_color);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: Rgba<u8> = Rgba([0,0,0,255]);
    const LINE: RectF = RectF { x: 8., y: 4., w: 48., h: 14. };

    #[test]
    fn clears_descender_and_subpixel_fringe_but_stops_at_next_line() {
        let mut clean = RgbaImage::from_pixel(64, 32, Rgba([255;4]));
        clean[(20,22)] = BLACK;
        let mut img = clean.clone();
        for y in 8..18 { img[(20,y)] = BLACK; }
        // OCR ends at exclusive y=18. The second extra row is inside
        // the original sampling ring, the fourth needs the outer scan.
        for x in 19..24 {
            img[(x,19)] = BLACK;
            img[(x,21)] = BLACK;
        }
        img[(18,21)] = Rgba([240,190,130,255]);
        img[(24,21)] = Rgba([100,180,240,255]);
        let next = OcrLine {
            bbox: RectF { y: 22., ..LINE }, text: "next".into(), confidence: 1.,
        };
        let mut out = img.clone();
        assert!(!erase(&img, &mut out, LINE, &[next], false).2);
        assert_eq!(out, clean);
    }

    #[test]
    fn high_contrast_texture_changes_only_near_strokes() {
        let mut img = RgbaImage::from_fn(64, 32, |x,y| {
            let v = if (x+y)%2 == 0 { 128 } else { 255 };
            Rgba([v,v,v,255])
        });
        for y in 8..18 { img[(20,y)] = BLACK; }
        let mut out = img.clone();
        assert!(erase(&img, &mut out, LINE, &[], false).2);
        assert_ne!(out[(20,14)], BLACK);
        for (x,y,c) in img.enumerate_pixels() {
            if !(19..=21).contains(&x) || !(7..=18).contains(&y) {
                assert_eq!(out[(x,y)], *c);
            }
        }
    }

    #[test]
    fn isolated_icon_erasure_preserves_bullets_and_connected_neighbors() {
        for (start, end, erase_expected) in [(30, 45, true), (18, 34, false), (34, 50, false)] {
            let mut img = RgbaImage::from_pixel(180, 80, Rgba([255; 4]));
            for y in 17..23 {
                for x in 14..20 { img[(x, y)] = BLACK; }
                for x in 21..26 { img[(x, y)] = BLACK; }
            }
            let mut expected = img.clone();
            for y in 12..28 {
                for x in start..end {
                    img[(x, y)] = Rgba([255, 170, 0, 255]);
                    if !erase_expected && x < 48 { expected[(x, y)] = img[(x, y)]; }
                }
            }
            for x in 52..140 { img[(x, 20)] = BLACK; }
            let lines = [RectF { x: 48., y: 10., w: 110., h: 20. },
                RectF { x: 20., y: 36., w: 100., h: 20. }].map(|bbox| OcrLine {
                    bbox, text: "text".into(), confidence: 1.,
                });
            let mut ps = cluster_lines_to_paragraphs(lines.into(), &img);
            assert_eq!(ps.len(), 1);
            assert!(ps[0].style.keep_top);
            assert_eq!(analyze_and_inpaint(&img, &mut ps), expected);
        }
    }
}
