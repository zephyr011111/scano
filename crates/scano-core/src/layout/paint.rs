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
    let bg_lum = luminance(bg);
    let fg_lum = luminance(fg);
    // Preserve crisp white text on mid-dark / saturated gradient CTA buttons (e.g. pink/purple/blue)
    // instead of flipping it to pure black when luminance hovers around the crossover point.
    if fg_lum > 0.72 && bg_lum < 0.40 {
        return white;
    }
    let best = if contrast_ratio(black, bg) > contrast_ratio(white, bg) { black } else { white };
    if ratio < 4.5 { return best; }

    // Move along the same hue toward the endpoint on this side of the background.
    let end = if fg_lum < bg_lum { black } else { white };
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

#[cfg(test)]
fn erase(img:&RgbaImage,out:&mut RgbaImage,r:RectF, lines:&[OcrLine], guard_left:bool) -> (Color,Color,bool,bool) {
    erase_with_neighbors(img, out, r, lines, &[], guard_left)
}

fn erase_with_neighbors(
    img:&RgbaImage,
    out:&mut RgbaImage,
    r:RectF,
    lines:&[OcrLine],
    other_boxes:&[RectF],
    guard_left:bool,
) -> (Color,Color,bool,bool) {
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
    // Tighten gradient detection (fixes C1 brown opaque stripes on bokeh photos):
    // A true 1D gradient has opposite uniform edges AND the orthogonal edges
    // must not contain abrupt high-variance photo features.
    let edge_sp: [f32; 4] = from_fn(|i| if edges[i].is_empty() { 999. } else { spread(&edges[i]) });
    let is_vert_grad = sigma > 6. && edge_sp[0] <= 5. && edge_sp[1] <= 5. && edge_sp[2] <= 24. && edge_sp[3] <= 24.;
    let is_horiz_grad = sigma > 6. && edge_sp[2] <= 5. && edge_sp[3] <= 5. && edge_sp[0] <= 24. && edge_sp[1] <= 24.;
    let smooth_edge = |side: usize| -> bool {
        let e = &edges[side];
        if e.len() < 4 { return true; }
        let mut max_step = 0u8;
        for pair in e.windows(2) {
            for ch in 0..3 {
                max_step = max_step.max(pair[0][ch].abs_diff(pair[1][ch]));
            }
        }
        max_step <= 18
    };
    let gradient = (is_vert_grad && smooth_edge(2) && smooth_edge(3))
        || (is_horiz_grad && smooth_edge(0) && smooth_edge(1));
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
        // Also respect neighboring paragraph source_bbox edges (fixes D1).
        for &b in other_boxes {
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
        // Double-buffered boundary-only diffusion inpainting (fixes C2 black ghost residue):
        // Never stamp the global ring median `bg` inside the stroke mask!
        // Instead, diffuse inward strictly from known unmasked neighbor pixels.
        let bw = (right - left) as usize;
        let bh = (bottom - top) as usize;
        let mut mask = vec![false; bw * bh];
        for (_,_,x,y,_) in pixels {
            for j in y.saturating_sub(1)..=(y+1).min(h-1) {
                for i in x.saturating_sub(1).max(limit)..=(x+1).min(w-1) {
                    if i >= left && i < right && j >= top && j < bottom {
                        mask[(j - top) as usize * bw + (i - left) as usize] = true;
                    }
                }
            }
        }
        let mut known = vec![true; bw * bh];
        let mut buf: Vec<Color> = Vec::with_capacity(bw * bh);
        for j in top..bottom {
            for i in left..right {
                buf.push(out[(i, j)].0);
            }
        }
        for (k, &m) in mask.iter().enumerate() {
            if m { known[k] = false; }
        }
        let mut next_buf = buf.clone();
        let mut next_known = known.clone();
        for _ in 0..16 {
            let mut changed = 0usize;
            for ly in 0..bh {
                for lx in 0..bw {
                    let k = ly * bw + lx;
                    if known[k] { continue; }
                    let mut sum = [0u32; 4];
                    let mut cnt = 0u32;
                    let ny0 = ly.saturating_sub(1);
                    let ny1 = (ly + 1).min(bh - 1);
                    let nx0 = lx.saturating_sub(1);
                    let nx1 = (lx + 1).min(bw - 1);
                    for ny in ny0..=ny1 {
                        for nx in nx0..=nx1 {
                            let nk = ny * bw + nx;
                            if known[nk] {
                                let c = buf[nk];
                                sum[0] += c[0] as u32;
                                sum[1] += c[1] as u32;
                                sum[2] += c[2] as u32;
                                sum[3] += c[3] as u32;
                                cnt += 1;
                            }
                        }
                    }
                    if cnt > 0 {
                        next_buf[k] = sum.map(|v| (v / cnt) as u8);
                        next_known[k] = true;
                        changed += 1;
                    }
                }
            }
            buf.copy_from_slice(&next_buf);
            known.copy_from_slice(&next_known);
            if changed == 0 { break; }
        }
        // Fallback only for pixels that remained completely enclosed after 16 passes.
        for (k, &m) in mask.iter().enumerate() {
            if !m { continue; }
            let c = if known[k] { buf[k] } else { bg };
            let px = left + (k % bw) as u32;
            let py = top + (k / bw) as u32;
            out[(px, py)] = Rgba(c);
        }
    } else {
        // Directional 1D gradient interpolation along the true smooth axis (fixes C1 & preserves exact vertical gradients).
        let (l,t) = (left.saturating_sub(1),top.saturating_sub(1));
        let (end_x,end_y) = (right.min(w-1),bottom.min(h-1));
        for y in top..bottom {
            for x in left.max(limit)..right {
                let c = if is_vert_grad {
                    let v = (y-t) as f32/(end_y-t).max(1) as f32;
                    mix(img[(x.min(w-1), t)].0, img[(x.min(w-1), end_y)].0, v)
                } else if is_horiz_grad {
                    let u = (x-l) as f32/(end_x-l).max(1) as f32;
                    mix(img[(l, y.min(h-1))].0, img[(end_x, y.min(h-1))].0, u)
                } else {
                    let u = (x-l) as f32/(end_x-l).max(1) as f32;
                    let v = (y-t) as f32/(end_y-t).max(1) as f32;
                    mix(mix(img[(l,t)].0,img[(end_x,t)].0,u),
                        mix(img[(l,end_y)].0,img[(end_x,end_y)].0,u),v)
                };
                out[(x,y)] = Rgba(c);
            }
        }
    }
    (fg,bg,complex,solid)
}

/// Computes a sleek, paragraph-level uniform translucent scrim color when a complex/busy
/// background threatens translation legibility (readability-first, no per-line opaque bars).
fn compute_paragraph_scrim(inpainted: &RgbaImage, bbox: RectF, fg: Color) -> Option<Color> {
    let (w, h) = inpainted.dimensions();
    let x0 = (bbox.x.floor().max(0.) as u32).min(w);
    let y0 = (bbox.y.floor().max(0.) as u32).min(h);
    let x1 = (bbox.right().ceil().max(0.) as u32).min(w);
    let y1 = (bbox.bottom().ceil().max(0.) as u32).min(h);
    if x1 <= x0 + 1 || y1 <= y0 + 1 {
        return None;
    }
    let step_x = ((x1 - x0) / 32).max(1);
    let step_y = ((y1 - y0) / 24).max(1);
    let mut lums = Vec::new();
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            lums.push(luminance(inpainted[(x, y)].0));
            x += step_x;
        }
        y += step_y;
    }
    if lums.len() < 4 {
        return None;
    }
    lums.sort_by(f32::total_cmp);
    let p10 = lums[lums.len() / 10];
    let p90 = lums[(lums.len() * 9) / 10];
    let fg_lum = luminance(fg);
    let worst_lum = if fg_lum >= 0.5 { p90 } else { p10 };
    let worst_contrast = (fg_lum.max(worst_lum) + 0.05) / (fg_lum.min(worst_lum) + 0.05);
    if worst_contrast >= 4.8 && (p90 - p10) <= 0.16 {
        // Uniform-enough and already comfortably readable.
        return None;
    }
    let scrim_rgb: [u8; 3] = if fg_lum >= 0.5 { [18, 20, 26] } else { [248, 249, 252] };
    let scrim_lum = luminance([scrim_rgb[0], scrim_rgb[1], scrim_rgb[2], 255]);
    // Binary search minimal alpha in [0.42, 0.72] ensuring worst-case luminance hits >= 4.8 contrast.
    let mut chosen = 0.72_f32;
    for step in 0..=15 {
        let a = 0.42 + (step as f32 / 15.0) * 0.30;
        let blended = (1.0 - a) * worst_lum + a * scrim_lum;
        let cr = (fg_lum.max(blended) + 0.05) / (fg_lum.min(blended) + 0.05);
        if cr >= 4.8 {
            chosen = a;
            break;
        }
    }
    Some([scrim_rgb[0], scrim_rgb[1], scrim_rgb[2], (chosen * 255.0).round() as u8])
}

/// Zero-dependency heuristic font-class detector (Sans / Serif / Mono).
/// Combines semantic safety guards (small text / UI / pills -> Sans) with
/// pixel stroke-width contrast, terminal serif spur ratio, and glyph step CV.
fn detect_font_class(img: &RgbaImage, p: &ParagraphBlock, solid_or_grad: bool) -> FontClass {
    if p.style.is_vertical || !solid_or_grad || p.style.orig_font_size < 12.5 {
        return FontClass::Sans;
    }
    let trimmed = p.source_text.trim();
    let chars = trimmed.chars().count();
    if chars < 4 {
        return FontClass::Sans;
    }
    // Single short line on a saturated colored pill/button stays crisp Sans.
    let bg = p.style.bg_color;
    let max_ch = bg[0].max(bg[1]).max(bg[2]);
    let min_ch = bg[0].min(bg[1]).min(bg[2]);
    if p.source_lines.len() == 1 && chars <= 16 && (max_ch - min_ch) > 40 {
        return FontClass::Sans;
    }
    let (iw, ih) = img.dimensions();
    let is_ink = |x: u32, y: u32| -> bool {
        let c = img[(x, y)].0;
        distance(c, bg) > 9 * 22 * 22
    };

    let mut h_runs = Vec::new();
    let mut v_runs = Vec::new();
    let mut spur_hits = 0usize;
    let mut stem_checks = 0usize;
    let mut adv_widths: Vec<f32> = Vec::new();

    for line in &p.source_lines {
        let r = line.bbox;
        if r.h < 15.0 || r.w < 40.0 {
            continue;
        }
        let x0 = r.x.floor().max(0.) as u32;
        let x1 = (r.right().ceil() as u32).min(iw);
        let y0 = r.y.floor().max(0.) as u32;
        let y1 = (r.bottom().ceil() as u32).min(ih);
        let lh = y1.saturating_sub(y0);
        if lh < 14 || x1 <= x0 + 8 {
            continue;
        }
        // Horizontal run lengths (stroke widths of vertical stems).
        let mid_y0 = y0 + lh / 4;
        let mid_y1 = y0 + (lh * 3) / 4;
        for y in mid_y0..mid_y1 {
            let mut run = 0u32;
            for x in x0..x1 {
                if is_ink(x, y) {
                    run += 1;
                } else if run > 0 {
                    if run <= lh / 2 { h_runs.push(run as f32); }
                    run = 0;
                }
            }
        }
        // Vertical run lengths (crossbars / serifs).
        for x in (x0..x1).step_by(2) {
            let mut run = 0u32;
            for y in y0..y1 {
                if is_ink(x, y) {
                    run += 1;
                } else if run > 0 {
                    if run <= lh / 2 { v_runs.push(run as f32); }
                    run = 0;
                }
            }
        }
        // Column projection for monospace advance-width CV and serif foot spurs.
        let bw = (x1 - x0) as usize;
        let mut col_has_ink = vec![false; bw];
        let mut stem_cols = Vec::new();
        for lx in 0..bw {
            let x = x0 + lx as u32;
            let mut mid_cnt = 0u32;
            let mut any_cnt = 0u32;
            for y in y0..y1 {
                if is_ink(x, y) {
                    any_cnt += 1;
                    if y >= mid_y0 && y < mid_y1 { mid_cnt += 1; }
                }
            }
            col_has_ink[lx] = any_cnt > 0;
            if mid_cnt as f32 >= (mid_y1 - mid_y0) as f32 * 0.72 {
                stem_cols.push(lx);
            }
        }
        // Check bottom/top 18% serif foot flare immediately adjacent to vertical stems.
        let foot_y0 = y1.saturating_sub((lh as f32 * 0.22).ceil() as u32);
        for &sc in &stem_cols {
            let left_ok = sc >= 2 && !col_has_ink[sc - 1];
            let right_ok = sc + 2 < bw && !col_has_ink[sc + 1];
            if !left_ok && !right_ok { continue; }
            stem_checks += 1;
            let x = x0 + sc as u32;
            let mut flare = false;
            if left_ok && x >= 2 {
                for y in foot_y0..y1 {
                    if is_ink(x - 1, y) || is_ink(x - 2, y) { flare = true; break; }
                }
            }
            if !flare && right_ok && x + 2 < iw {
                for y in foot_y0..y1 {
                    if is_ink(x + 1, y) || is_ink(x + 2, y) { flare = true; break; }
                }
            }
            if flare { spur_hits += 1; }
        }
        // Glyph bounding runs for monospace CV (only on pure ASCII/Latin lines).
        if !trimmed.chars().any(is_cjk_char) && adv_widths.len() < 80 {
            let mut starts = Vec::new();
            let mut in_g = false;
            for (lx, &has) in col_has_ink.iter().enumerate() {
                if has && !in_g { starts.push(lx); in_g = true; }
                else if !has { in_g = false; }
            }
            for w in starts.windows(2) {
                let d = (w[1] - w[0]) as f32;
                if d >= lh as f32 * 0.25 && d <= lh as f32 * 1.1 {
                    adv_widths.push(d);
                }
            }
        }
    }

    if adv_widths.len() >= 10 {
        let mean = adv_widths.iter().sum::<f32>() / adv_widths.len() as f32;
        if mean > 3.0 {
            let var = adv_widths.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / adv_widths.len() as f32;
            let cv = var.sqrt() / mean;
            if cv < 0.13 {
                return FontClass::Mono;
            }
        }
    }

    if h_runs.len() >= 16 && v_runs.len() >= 16 {
        let h_med = median_value(h_runs);
        let v_med = median_value(v_runs);
        let stroke_contrast = if v_med > 0.5 { h_med / v_med } else { 1.0 };
        let spur_ratio = if stem_checks >= 4 {
            spur_hits as f32 / stem_checks as f32
        } else {
            0.0
        };
        if (stroke_contrast >= 1.48 && spur_ratio >= 0.30) || spur_ratio >= 0.58 {
            return FontClass::Serif;
        }
    }
    FontClass::Sans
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

pub fn analyze_and_inpaint_translated(img:&RgbaImage, paragraphs:&mut [ParagraphBlock]) -> RgbaImage {
    paint_blocks(img, paragraphs, true)
}

pub(super) fn paint_blocks(img: &RgbaImage, paragraphs: &mut [ParagraphBlock], translated_only: bool) -> RgbaImage {
    let mut out = img.clone();
    let boxes: Vec<_> = paragraphs.iter().map(|p| p.source_bbox).collect();
    for (i, p) in paragraphs.iter_mut().enumerate() {
        if translated_only && p.translated_text.trim().is_empty() { continue; }
        let area = icon_area(&p.source_lines);
        let (mut foreground, mut background) = (vec![], vec![]);
        let mut any_complex = false;
        let mut any_solid_or_grad = false;
        p.style.needs_stroke = false;
        p.style.scrim_color = None;
        let neighbor_boxes: Vec<RectF> = boxes
            .iter()
            .enumerate()
            .filter(|&(k, _)| k != i)
            .map(|(_, &b)| b)
            .collect();
        // Erase absorbed giant drop-cap letter cleanly before body lines.
        if let Some(dc_r) = p.style.drop_cap_rect {
            let (fg, bg, complex, solid) = erase_with_neighbors(img, &mut out, dc_r, &p.source_lines, &neighbor_boxes, false);
            foreground.push(fg);
            background.push(bg);
            any_complex |= complex;
            any_solid_or_grad |= solid || !complex;
        }
        for (j, line) in p.source_lines.iter().enumerate() {
            let guard_left = j == 0 && (area.is_some() || (p.style.keep_top && p.style.align == TextAlign::Left && hanging_indent(p).is_some()));
            let mut rect = line.bbox;
            if j == 0 {
                if let Some(x) = preserved_gutter(p) {
                    rect.w = rect.right() - x;
                    rect.x = x;
                }
            }
            let (fg, bg, complex, solid) = erase_with_neighbors(img, &mut out, rect, &p.source_lines, &neighbor_boxes, guard_left);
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
            any_complex |= complex;
            any_solid_or_grad |= solid || !complex;
            p.style.needs_stroke |= complex;
        }
        p.style.bg_color = median(&background);
        p.style.fg_color = ensure_wcag_contrast(median(&foreground), p.style.bg_color);
        if any_complex {
            p.style.scrim_color = compute_paragraph_scrim(&out, p.source_bbox, p.style.fg_color);
        }
        p.style.font_class = detect_font_class(img, p, any_solid_or_grad && !any_complex);
    }
    // Cross-paragraph peer font-class voting (prevents one quirky line from flipping font style).
    let mut serif_votes = 0usize;
    let mut body_count = 0usize;
    for p in paragraphs.iter() {
        if !p.style.is_heading && p.source_text.trim().chars().count() >= 18 {
            body_count += 1;
            if p.style.font_class == FontClass::Serif {
                serif_votes += 1;
            }
        }
    }
    if body_count >= 3 && serif_votes * 2 >= body_count {
        for p in paragraphs.iter_mut() {
            if !p.style.is_heading && p.style.font_class == FontClass::Sans && p.source_text.trim().chars().count() >= 18 && !p.style.needs_stroke {
                p.style.font_class = FontClass::Serif;
            }
        }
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
