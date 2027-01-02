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
    let white_cr = contrast_ratio(white, bg);
    let black_cr = contrast_ratio(black, bg);
    let bg_sat = bg[0].max(bg[1]).max(bg[2]) - bg[0].min(bg[1]).min(bg[2]);
    // Preserve crisp white text on saturated brand/CTA buttons (e.g. pink/purple/blue)
    // only when white actually satisfies WCAG large-text/UI contrast (>= 3.0:1).
    if fg_lum > 0.72 && bg_sat >= 60 && white_cr >= 3.0 {
        return white;
    }
    let best = if black_cr > white_cr { black } else { white };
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
    let mut bg = median(&ring);
    // Sparse descenders in the sampling ring can dominate its raw variance.
    let near: Vec<_> = ring.iter().copied()
        .filter(|c| (0..3).all(|i| c[i].abs_diff(bg[i])<=8)).collect();
    let sigma = spread(&ring);
    let near_sp = spread(&near);
    let solid = near.len()*10>=ring.len()*9 && near_sp<=1.8;
    let gentle_grad = !solid && near.len()*10>=ring.len()*9 && near_sp<=6.;
    // Tighten gradient detection (fixes C1 brown opaque stripes on bokeh photos):
    // A true 1D gradient has opposite uniform edges AND the orthogonal edges
    // must step smoothly strictly within each row/column (avoiding row-wrap jumps
    // across a 2px-tall strip that falsely rejected smooth horizontal gradients
    // such as pink-to-purple CTA buttons).
    let edge_sp: [f32; 4] = from_fn(|i| if edges[i].is_empty() { 999. } else { spread(&edges[i]) });
    let rx0 = left.saturating_sub(2);
    let rx1 = (right + 2).min(w);
    let ry0 = top.saturating_sub(2);
    let ry1 = (bottom + 2).min(h);
    let smooth_horiz = |y_start: u32, y_end: u32| -> bool {
        if rx1 <= rx0 + 2 { return true; }
        let mut max_step = 0u8;
        for y in y_start..y_end {
            for x in rx0..rx1 - 1 {
                let a = img[(x, y)].0;
                let b = img[(x + 1, y)].0;
                for ch in 0..3 {
                    max_step = max_step.max(a[ch].abs_diff(b[ch]));
                }
            }
        }
        max_step <= 12
    };
    let smooth_vert = |x_start: u32, x_end: u32| -> bool {
        if bottom <= top + 2 { return true; }
        let mut max_step = 0u8;
        for x in x_start..x_end {
            for y in top..bottom - 1 {
                let a = img[(x, y)].0;
                let b = img[(x, y + 1)].0;
                for ch in 0..3 {
                    max_step = max_step.max(a[ch].abs_diff(b[ch]));
                }
            }
        }
        max_step <= 12
    };
    let linear_mid_match = |horizontal: bool| -> bool {
        if horizontal {
            let (l, end_x) = (left.saturating_sub(1), right.min(w - 1));
            let mid_x = (l + end_x) / 2;
            let ty = top.saturating_sub(1);
            let by = bottom.min(h - 1);
            for y in [ty, by] {
                let expected = mix(img[(l, y)].0, img[(end_x, y)].0, 0.5);
                let actual = img[(mid_x, y)].0;
                if (0..3).any(|ch| actual[ch].abs_diff(expected[ch]) > 10) {
                    return false;
                }
            }
            true
        } else {
            let (t, end_y) = (top.saturating_sub(1), bottom.min(h - 1));
            let mid_y = (t + end_y) / 2;
            let lx = left.saturating_sub(1);
            let rx = right.min(w - 1);
            for x in [lx, rx] {
                let expected = mix(img[(x, t)].0, img[(x, end_y)].0, 0.5);
                let actual = img[(x, mid_y)].0;
                if (0..3).any(|ch| actual[ch].abs_diff(expected[ch]) > 10) {
                    return false;
                }
            }
            true
        }
    };
    let is_vert_grad = sigma > 6.
        && edge_sp[0] <= 5. && edge_sp[1] <= 5.
        && edge_sp[2] <= 48. && edge_sp[3] <= 48.
        && smooth_vert(rx0, left) && smooth_vert(right, rx1)
        && linear_mid_match(false);
    let is_horiz_grad = sigma > 6.
        && edge_sp[2] <= 5. && edge_sp[3] <= 5.
        && edge_sp[0] <= 48. && edge_sp[1] <= 48.
        && smooth_horiz(ry0, top) && smooth_horiz(bottom, ry1)
        && linear_mid_match(true);
    let gradient = gentle_grad || is_vert_grad || is_horiz_grad;
    let complex = !solid && !gradient;

    // Repeated texture colors can be far from the median. Exclude common
    // background bins before Otsu so they don't become a dense stroke mask.
    let bin_for = |[r,g,b,_]: Color| {
        ((r as usize >> 5) << 6) | ((g as usize >> 5) << 3) | (b as usize >> 5)
    };
    let mut background_bins = [0usize;512];
    let mut pill_bg_recovered = false;
    if complex || solid {
        if complex {
            for &c in &ring { background_bins[bin_for(c)] += 1; }
        }
        // If an OCR box tightly hugs a saturated UI pill/badge, the outer sampling ring
        // can leak into the surrounding card background. Recover the true dominant pill
        // color from the interior when >= 60% of interior pixels form one tight saturated cluster.
        let total_interior = ((x1 - x0) * (y1 - y0)) as usize;
        if total_interior >= 16 {
            let mut inner_bins = [0usize; 512];
            for y in y0..y1 {
                for x in x0..x1 {
                    inner_bins[bin_for(img[(x, y)].0)] += 1;
                }
            }
            if let Some((top_bin, &top_cnt)) = inner_bins.iter().enumerate().max_by_key(|&(_, c)| *c)
                && top_cnt * 10 >= total_interior * 6
            {
                let mut cluster = Vec::with_capacity(top_cnt);
                for y in y0..y1 {
                    for x in x0..x1 {
                        let c = img[(x, y)].0;
                        if bin_for(c) == top_bin {
                            cluster.push(c);
                        }
                    }
                }
                let dom = median(&cluster);
                let dom_sat = dom[0].max(dom[1]).max(dom[2]) - dom[0].min(dom[1]).min(dom[2]);
                if dom_sat >= 40 && distance(dom, bg) > 9 * 40 * 40 && spread(&cluster) <= 10.0 {
                    bg = dom;
                    pill_bg_recovered = true;
                }
            }
        }
    }
    let mut pixels = vec![];
    let mut hist = [0usize;256];
    for y in y0..y1 {
        for x in x0..x1 {
            let c = img[(x,y)].0;
            let d = distance(c,bg);
            let bin = (d/2295) as usize;
            if complex && !pill_bg_recovered && background_bins[bin_for(c)] * 10 >= ring.len() {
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

    if pill_bg_recovered {
        // Uniform saturated UI pill/badge whose OCR box clipped into surrounding card
        // background: erase only glyph pixels and their immediate anti-aliased fringe
        // inside the pill interior using the recovered pill color so rounded card corners
        // never bleed into diffusion inpainting or get overwritten with card white.
        for (_, _, x, y, _) in &pixels {
            for j in y.saturating_sub(1)..=(y + 1).min(y1.saturating_sub(1)) {
                for i in x.saturating_sub(1).max(x0)..=(x + 1).min(x1.saturating_sub(1)) {
                    let c = img[(i, j)].0;
                    if distance(c, bg) > 9 * 10 * 10 {
                        out[(i, j)] = Rgba(bg);
                    }
                }
            }
        }
    } else if solid {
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
        // Two-stage Harmonic (Laplace) inpainting:
        // 1) Dilate mask by 2-3px (scaled by line height) so anti-aliased fringes and
        //    JPEG ringing rings around thick display glyphs are excluded from `known`.
        // 2) Boundary diffusion initializes the interior (no empty holes), followed by
        //    f32 4-neighbor Laplace Jacobi relaxation with original boundary pixels fixed.
        //    This eliminates sharp 0/45/90-degree faceted Voronoi creases inside thick glyphs.
        // Use 2-3px mask dilation on smooth/noisy photo backgrounds so JPEG ringing rings
        // (e.g. a 10-luma dark halo 2px outside thick white display glyphs) are excluded from
        // `known` boundaries; keep 1px on high-contrast checker/stripes textures (high step energy).
        let is_high_freq_texture = {
            let mut max_adj = 0u8;
            let sx0 = x0.saturating_sub(2);
            let sy0 = y0.saturating_sub(2);
            let sx1 = (x1 + 2).min(w);
            let sy1 = (y1 + 2).min(h);
            let mut big_jumps = 0usize;
            let mut total_pairs = 0usize;
            for y in sy0..sy1 {
                for x in sx0..sx1.saturating_sub(1) {
                    if (x0..x1).contains(&x) && (y0..y1).contains(&y) { continue; }
                    let a = img[(x, y)].0;
                    let b = img[(x + 1, y)].0;
                    let d = a[0].abs_diff(b[0]).max(a[1].abs_diff(b[1])).max(a[2].abs_diff(b[2]));
                    max_adj = max_adj.max(d);
                    if d >= 28 { big_jumps += 1; }
                    total_pairs += 1;
                }
            }
            max_adj >= 40 && total_pairs > 0 && big_jumps * 4 >= total_pairs
        };
        let dilate = if is_high_freq_texture {
            1u32
        } else if r.h >= 24.0 {
            3u32
        } else {
            2u32
        };
        let work_pad = dilate + 1;
        let c_left = x0.saturating_sub(work_pad).max(limit);
        let c_top = y0.saturating_sub(work_pad);
        let c_right = x1.saturating_add(work_pad).min(w);
        let c_bottom = y1.saturating_add(work_pad).min(h);
        let bw = (c_right - c_left) as usize;
        let bh = (c_bottom - c_top) as usize;
        let mut mask = vec![false; bw * bh];
        let d_i = dilate as i32;
        for &(_, _, x, y, _) in &pixels {
            let jy0 = y.saturating_sub(dilate).max(c_top);
            let jy1 = (y + dilate).min(c_bottom.saturating_sub(1));
            let ix0 = x.saturating_sub(dilate).max(c_left);
            let ix1 = (x + dilate).min(c_right.saturating_sub(1));
            for j in jy0..=jy1 {
                let dy = j as i32 - y as i32;
                for i in ix0..=ix1 {
                    let dx = i as i32 - x as i32;
                    if dx * dx + dy * dy <= d_i * d_i + 1 {
                        mask[(j - c_top) as usize * bw + (i - c_left) as usize] = true;
                    }
                }
            }
        }
        let mut known = vec![true; bw * bh];
        let mut buf: Vec<Color> = Vec::with_capacity(bw * bh);
        for j in c_top..c_bottom {
            for i in c_left..c_right {
                buf.push(out[(i, j)].0);
            }
        }
        let mut mask_indices = Vec::new();
        for (k, &m) in mask.iter().enumerate() {
            if m {
                known[k] = false;
                mask_indices.push(k);
            }
        }
        let mut next_buf = buf.clone();
        let mut next_known = known.clone();
        let max_passes = ((bw.min(bh) / 2) + 1).clamp(16, 48);
        for _ in 0..max_passes {
            let mut changed = 0usize;
            for ly in 0..bh {
                for lx in 0..bw {
                    let k = ly * bw + lx;
                    if known[k] {
                        next_buf[k] = buf[k];
                        next_known[k] = true;
                        continue;
                    }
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
                    } else {
                        next_known[k] = false;
                    }
                }
            }
            std::mem::swap(&mut buf, &mut next_buf);
            std::mem::swap(&mut known, &mut next_known);
            if changed == 0 { break; }
        }
        // Stage 2: f32 Laplace Jacobi relaxation strictly inside `mask_indices`.
        let mut fbuf: Vec<[f32; 3]> = buf
            .iter()
            .enumerate()
            .map(|(k, c)| {
                let s = if known[k] { *c } else { bg };
                [s[0] as f32, s[1] as f32, s[2] as f32]
            })
            .collect();
        let mut fnext = fbuf.clone();
        let smooth_iters = 48usize;
        for _ in 0..smooth_iters {
            for &k in &mask_indices {
                let lx = k % bw;
                let ly = k / bw;
                let mut acc = [0.0_f32; 3];
                let mut w_cnt = 0.0_f32;
                if lx > 0 {
                    let c = fbuf[k - 1];
                    acc[0] += c[0]; acc[1] += c[1]; acc[2] += c[2]; w_cnt += 1.0;
                }
                if lx + 1 < bw {
                    let c = fbuf[k + 1];
                    acc[0] += c[0]; acc[1] += c[1]; acc[2] += c[2]; w_cnt += 1.0;
                }
                if ly > 0 {
                    let c = fbuf[k - bw];
                    acc[0] += c[0]; acc[1] += c[1]; acc[2] += c[2]; w_cnt += 1.0;
                }
                if ly + 1 < bh {
                    let c = fbuf[k + bw];
                    acc[0] += c[0]; acc[1] += c[1]; acc[2] += c[2]; w_cnt += 1.0;
                }
                if w_cnt > 0.0 {
                    fnext[k] = [acc[0] / w_cnt, acc[1] / w_cnt, acc[2] / w_cnt];
                }
            }
            for &k in &mask_indices {
                fbuf[k] = fnext[k];
            }
        }
        for &k in &mask_indices {
            let c = fbuf[k];
            let px = c_left + (k % bw) as u32;
            let py = c_top + (k / bw) as u32;
            out[(px, py)] = Rgba([
                c[0].round().clamp(0.0, 255.0) as u8,
                c[1].round().clamp(0.0, 255.0) as u8,
                c[2].round().clamp(0.0, 255.0) as u8,
                255,
            ]);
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

/// Source-over blend matching `image::Rgba::blend` in sRGB byte space.
fn srgb_blend_over(dst: Color, src_rgb: [u8; 3], alpha: f32) -> Color {
    let a = alpha.clamp(0.0, 1.0);
    [
        ((1.0 - a) * dst[0] as f32 + a * src_rgb[0] as f32).round().clamp(0.0, 255.0) as u8,
        ((1.0 - a) * dst[1] as f32 + a * src_rgb[1] as f32).round().clamp(0.0, 255.0) as u8,
        ((1.0 - a) * dst[2] as f32 + a * src_rgb[2] as f32).round().clamp(0.0, 255.0) as u8,
        255,
    ]
}

/// Computes a paragraph-level translucent scrim only when a genuinely busy/complex
/// background fails the WCAG target contrast against `fg`. Uses true sRGB source-over
/// blending to binary-search the minimal alpha that reaches `target_contrast`.
fn compute_paragraph_scrim(
    inpainted: &RgbaImage,
    bbox: RectF,
    fg: Color,
    bg: Color,
    is_single_line: bool,
    target_contrast: f32,
) -> (Option<Color>, bool) {
    let (w, h) = inpainted.dimensions();
    let x0 = (bbox.x.floor().max(0.) as u32).min(w);
    let y0 = (bbox.y.floor().max(0.) as u32).min(h);
    let x1 = (bbox.right().ceil().max(0.) as u32).min(w);
    let y1 = (bbox.bottom().ceil().max(0.) as u32).min(h);
    if x1 <= x0 + 1 || y1 <= y0 + 1 {
        return (None, false);
    }
    let step_x = ((x1 - x0) / 32).max(1);
    let step_y = ((y1 - y0) / 24).max(1);
    let mut samples = Vec::new();
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            samples.push(inpainted[(x, y)].0);
            x += step_x;
        }
        y += step_y;
    }
    if samples.len() < 4 {
        return (None, false);
    }
    // Single-line saturated UI pills/badges (e.g. bright blue toggle or pink/purple CTA)
    // often clip a few rounded background corner pixels inside the OCR bbox; avoid
    // covering a readable uniform pill with an ugly dark-grey scrim rectangle.
    let bg_sat = bg[0].max(bg[1]).max(bg[2]) - bg[0].min(bg[1]).min(bg[2]);
    if is_single_line && bg_sat >= 60 && contrast_ratio(fg, bg) >= 3.0 {
        let near_pill = samples
            .iter()
            .filter(|&&c| distance(c, bg) <= 9 * 36 * 36 || distance(c, fg) <= 9 * 48 * 48)
            .count();
        if near_pill * 10 >= samples.len() * 6 {
            return (None, true);
        }
    }
    samples.sort_by(|&a, &b| luminance(a).total_cmp(&luminance(b)));
    let fg_lum = luminance(fg);
    let worst_color = if fg_lum >= 0.5 {
        samples[(samples.len() * 9) / 10]
    } else {
        samples[samples.len() / 10]
    };
    if contrast_ratio(fg, worst_color) >= target_contrast {
        return (None, true);
    }
    let scrim_rgb: [u8; 3] = if fg_lum >= 0.5 { [18, 20, 26] } else { [248, 249, 252] };
    let (mut lo, mut hi) = (0.05_f32, 0.92_f32);
    for _ in 0..12 {
        let mid = (lo + hi) * 0.5;
        let blended = srgb_blend_over(worst_color, scrim_rgb, mid);
        if contrast_ratio(fg, blended) >= target_contrast {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    (Some([scrim_rgb[0], scrim_rgb[1], scrim_rgb[2], (hi * 255.0).round() as u8]), false)
}

/// Zero-dependency heuristic font-class detector (Sans / Serif / Mono).
/// Uses per-line ink-alpha projection for:
/// - Mono: Rayleigh circular phase concentration of glyph ink centers (Latin/ASCII only).
/// - Serif (Latin): baseline stem-foot flare ratio (without excluding occupied neighbors).
/// - Serif (CJK): horizontal-vs-vertical stroke-width contrast ratio (no CJK bottom-bar spur).
fn detect_font_class(img: &RgbaImage, p: &ParagraphBlock, solid_or_grad: bool) -> FontClass {
    if p.style.is_vertical || !solid_or_grad || p.style.orig_font_size < 9.5 {
        return FontClass::Sans;
    }
    let trimmed = p.source_text.trim();
    let chars = trimmed.chars().count();
    if chars < 4 {
        return FontClass::Sans;
    }
    // Single short line on a saturated colored pill/button stays crisp Sans.
    let bg = p.style.bg_color;
    let fg = p.style.fg_color;
    let max_ch = bg[0].max(bg[1]).max(bg[2]);
    let min_ch = bg[0].min(bg[1]).min(bg[2]);
    if p.source_lines.len() == 1 && chars <= 16 && (max_ch - min_ch) > 40 {
        return FontClass::Sans;
    }
    let (iw, ih) = img.dimensions();
    let dr = fg[0] as f32 - bg[0] as f32;
    let dg = fg[1] as f32 - bg[1] as f32;
    let db = fg[2] as f32 - bg[2] as f32;
    let norm2 = (dr * dr + dg * dg + db * db).max(1.0);
    let ink_alpha = |x: u32, y: u32| -> f32 {
        let c = img[(x, y)].0;
        let t = ((c[0] as f32 - bg[0] as f32) * dr
            + (c[1] as f32 - bg[1] as f32) * dg
            + (c[2] as f32 - bg[2] as f32) * db)
            / norm2;
        t.clamp(0.0, 1.0)
    };
    let has_cjk = trimmed.chars().any(is_cjk_char);

    let mut mono_r_sum = 0.0_f32;
    let mut mono_n = 0usize;
    let mut foot_hits = 0usize;
    let mut foot_checks = 0usize;
    let mut h_runs: Vec<f32> = Vec::new();
    let mut v_runs: Vec<f32> = Vec::new();

    for line in &p.source_lines {
        let r = line.bbox;
        if r.h < 10.0 || r.w < 24.0 {
            continue;
        }
        let x0 = (r.x.floor().max(0.) as u32).min(iw);
        let x1 = (r.right().ceil().max(0.) as u32).min(iw);
        let raw_y0 = (r.y.floor().max(0.) as u32).min(ih);
        let raw_y1 = (r.bottom().ceil().max(0.) as u32).min(ih);
        if x1 <= x0 + 8 || raw_y1 <= raw_y0 + 8 {
            continue;
        }
        let bw = (x1 - x0) as usize;
        // Trim empty top/bottom padding inside the OCR box.
        let mut r_cnts = Vec::with_capacity((raw_y1 - raw_y0) as usize);
        for y in raw_y0..raw_y1 {
            let cnt = (x0..x1).filter(|&x| ink_alpha(x, y) > 0.40).count();
            r_cnts.push(cnt);
        }
        let first_nonempty = r_cnts.iter().position(|&c| c > 0);
        let last_nonempty = r_cnts.iter().rposition(|&c| c > 0);
        let (Some(f_off), Some(l_off)) = (first_nonempty, last_nonempty) else {
            continue;
        };
        let y0 = raw_y0 + f_off as u32;
        let y1 = raw_y0 + l_off as u32 + 1;
        let lh = y1 - y0;
        if lh < 10 {
            continue;
        }
        let line_cnts = &r_cnts[f_off..=l_off];
        // Core body band excludes sparse descenders/ascenders AND stays immune to a single
        // dense baseline/cap serif bar by referencing the 75th percentile of non-empty rows.
        let mut nonempty_cnts: Vec<usize> = line_cnts.iter().copied().filter(|&c| c > 0).collect();
        if nonempty_cnts.is_empty() {
            continue;
        }
        nonempty_cnts.sort_unstable();
        let ref_r = nonempty_cnts[(nonempty_cnts.len() * 3) / 4];
        if ref_r < 3 {
            continue;
        }
        let core_thresh = ((ref_r as f32) * 0.40).ceil() as usize;
        let core_first = line_cnts.iter().position(|&c| c >= core_thresh);
        let core_last = line_cnts.iter().rposition(|&c| c >= core_thresh);
        let (Some(cf), Some(cl)) = (core_first, core_last) else {
            continue;
        };
        let x_top = y0 + cf as u32;
        let mut base_y = y0 + cl as u32;
        let base_ext_thresh = ((ref_r as f32) * 0.25).ceil() as usize;
        while base_y + 1 < y1 && line_cnts[(base_y + 1 - y0) as usize] >= base_ext_thresh {
            base_y += 1;
        }
        let core_h = (base_y - x_top + 1).max(1);
        let mid_y0 = x_top + core_h / 4;
        let mid_y1 = (base_y - core_h / 4).max(mid_y0 + 1);
        let mid_span = (mid_y1 - mid_y0) as usize;

        if !has_cjk {
            // 1) Monospace: per-line Rayleigh circular phase concentration on glyph ink centers.
            let mut col_a = vec![0.0_f32; bw];
            for lx in 0..bw {
                let x = x0 + lx as u32;
                let mut sum = 0.0_f32;
                for y in y0..y1 {
                    sum += ink_alpha(x, y);
                }
                col_a[lx] = sum;
            }
            let mut centers = Vec::new();
            let mut gx = 0usize;
            while gx < bw {
                if col_a[gx] > 0.45 {
                    let gs = gx;
                    let mut ws = 0.0_f32;
                    let mut xs = 0.0_f32;
                    while gx < bw && col_a[gx] > 0.45 {
                        ws += col_a[gx];
                        xs += gx as f32 * col_a[gx];
                        gx += 1;
                    }
                    let gw = (gx - gs) as f32;
                    if gw >= 1.0 && gw <= lh as f32 * 0.95 && ws > 0.0 {
                        centers.push(xs / ws);
                    }
                } else {
                    gx += 1;
                }
            }
            if centers.len() >= 8 {
                let mut best_r = 0.0_f32;
                let mut pc = lh as f32 * 0.42;
                let p_end = lh as f32 * 0.82;
                while pc <= p_end {
                    let tp = std::f32::consts::TAU / pc;
                    let mut sc = 0.0_f32;
                    let mut ss = 0.0_f32;
                    for &c in &centers {
                        let (s, cs) = (c * tp).sin_cos();
                        ss += s;
                        sc += cs;
                    }
                    let r_val = sc.hypot(ss) / centers.len() as f32;
                    if r_val > best_r {
                        best_r = r_val;
                    }
                    pc += 0.25;
                }
                mono_r_sum += best_r * centers.len() as f32;
                mono_n += centers.len();
            }

            // 2) Latin Serif: baseline stem-foot flare detector.
            // Checks contiguous vertical stems and tests whether the immediately adjacent
            // column has a sparse middle band AND a short terminating serif foot at baseline.
            let mut mid_counts = vec![0usize; bw];
            for lx in 0..bw {
                let x = x0 + lx as u32;
                let mut cnt = 0usize;
                for y in mid_y0..mid_y1 {
                    if ink_alpha(x, y) > 0.40 {
                        cnt += 1;
                    }
                }
                mid_counts[lx] = cnt;
            }
            let foot_y0 = base_y.saturating_sub((lh as f32 * 0.14).ceil().max(1.0) as u32).max(mid_y1);
            let foot_y1 = (base_y + 1).min(y1);
            let stem_min = (mid_span as f32 * 0.72).ceil() as usize;
            let adj_max = (mid_span as f32 * 0.25).floor() as usize;
            let max_stem_w = (lh as f32 * 0.45).round().max(6.0) as usize;
            let max_scan = (lh as f32 * 0.35).ceil().max(5.0) as usize;
            let max_flare = (lh as f32 * 0.25).round().max(4.0) as usize;

            let check_side = |edge: usize, step: isize| -> Option<bool> {
                let adj_i = edge as isize + step;
                if adj_i < 0 || adj_i >= bw as isize {
                    return None;
                }
                let adj = adj_i as usize;
                if mid_counts[adj] > adj_max {
                    return None;
                }
                let has_foot = (foot_y0..foot_y1).any(|y| ink_alpha(x0 + adj as u32, y) > 0.40);
                if !has_foot {
                    return Some(false);
                }
                let mut ext = 1usize;
                while ext <= max_scan {
                    let cx_i = edge as isize + step * (1 + ext as isize);
                    if cx_i < 0 || cx_i >= bw as isize {
                        break;
                    }
                    let cx = cx_i as usize;
                    if mid_counts[cx] > adj_max {
                        return None;
                    }
                    if (foot_y0..foot_y1).any(|y| ink_alpha(x0 + cx as u32, y) > 0.40) {
                        ext += 1;
                    } else {
                        break;
                    }
                }
                Some(ext <= max_flare)
            };

            let mut lx = 0usize;
            while lx < bw {
                if mid_counts[lx] >= stem_min {
                    let s = lx;
                    while lx < bw && mid_counts[lx] >= stem_min {
                        lx += 1;
                    }
                    let e = lx - 1;
                    if e - s + 1 > max_stem_w {
                        continue;
                    }
                    if let Some(hit) = check_side(s, -1) {
                        foot_checks += 1;
                        if hit { foot_hits += 1; }
                    }
                    if let Some(hit) = check_side(e, 1) {
                        foot_checks += 1;
                        if hit { foot_hits += 1; }
                    }
                } else {
                    lx += 1;
                }
            }
        } else if p.style.orig_font_size >= 12.5 {
            // 3) CJK Serif (Songti/Mincho): thick vertical stems vs thin horizontal crossbars.
            // Uses alpha-weighted continuous stroke widths to stay immune to Sans CJK boxes.
            let max_run = core_h as f32;
            for y in mid_y0..mid_y1 {
                let mut run = 0.0_f32;
                let mut in_r = false;
                for x in x0..x1 {
                    let a = ink_alpha(x, y);
                    if a > 0.20 {
                        run += a;
                        in_r = true;
                    } else if in_r {
                        if (0.6..=max_run).contains(&run) {
                            h_runs.push(run);
                        }
                        run = 0.0;
                        in_r = false;
                    }
                }
                if in_r && (0.6..=max_run).contains(&run) {
                    h_runs.push(run);
                }
            }
            for x in x0..x1 {
                let mut run = 0.0_f32;
                let mut in_r = false;
                for y in y0..=base_y {
                    let a = ink_alpha(x, y);
                    if a > 0.20 {
                        run += a;
                        in_r = true;
                    } else if in_r {
                        if (0.6..=max_run).contains(&run) {
                            v_runs.push(run);
                        }
                        run = 0.0;
                        in_r = false;
                    }
                }
                if in_r && (0.6..=max_run).contains(&run) {
                    v_runs.push(run);
                }
            }
        }
    }

    if !has_cjk && mono_n >= 10 && mono_r_sum / mono_n as f32 >= 0.80 {
        return FontClass::Mono;
    }
    if !has_cjk && foot_checks >= 8 && foot_hits as f32 / foot_checks as f32 >= 0.35 {
        return FontClass::Serif;
    }
    if has_cjk && h_runs.len() >= 16 && v_runs.len() >= 16 {
        let h_med = median_value(h_runs);
        let v_med = median_value(v_runs);
        if v_med > 0.5 && h_med / v_med >= 1.48 {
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
            let target_cr = if p.style.is_heading || p.style.orig_font_size >= 18.0 {
                3.0
            } else {
                4.5
            };
            let (scrim, _) = compute_paragraph_scrim(
                &out,
                p.source_bbox,
                p.style.fg_color,
                p.style.bg_color,
                p.source_lines.len() == 1,
                target_cr,
            );
            p.style.scrim_color = scrim;
            // Keep scrim and stroke halo mutually exclusive to avoid blurry double outlines.
            if p.style.scrim_color.is_some() {
                p.style.needs_stroke = false;
            }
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

    #[test]
    fn wcag_contrast_rejects_low_contrast_white_on_lum_039_neutral_bg() {
        // Neutral grey [168, 168, 168] has relative luminance ~0.392.
        // White text on it gives CR ~2.38:1 (must NOT be kept!).
        let grey = [168, 168, 168, 255];
        assert!((0.38..=0.40).contains(&luminance(grey)));
        let white = [255, 255, 255, 255];
        let chosen = ensure_wcag_contrast(white, grey);
        assert_eq!(chosen, [0, 0, 0, 255]);
        assert!(contrast_ratio(chosen, grey) >= 4.5);

        // Saturated pastel with luminance ~0.39 and white CR < 3.0 must also flip to black.
        let pastel = [255, 130, 190, 255];
        assert!(contrast_ratio(white, pastel) < 3.0);
        let chosen_pastel = ensure_wcag_contrast(white, pastel);
        assert_eq!(chosen_pastel, [0, 0, 0, 255]);

        // Saturated pink/purple CTA where white CR >= 3.0 keeps crisp white text.
        let purple = [188, 82, 199, 255];
        assert!(contrast_ratio(white, purple) >= 3.0);
        assert_eq!(ensure_wcag_contrast(white, purple), white);
    }

    #[test]
    fn saturated_gradient_cta_and_blue_pill_avoid_dark_scrim() {
        // Horizontal pink-to-purple gradient button spanning ~160px (edge_sp > 24).
        let mut grad = RgbaImage::from_fn(220, 60, |x, _y| {
            let t = (x as f32 / 219.0).clamp(0.0, 1.0);
            let r = (236.0 * (1.0 - t) + 139.0 * t).round() as u8;
            let g = (72.0 * (1.0 - t) + 92.0 * t).round() as u8;
            let b = (153.0 * (1.0 - t) + 246.0 * t).round() as u8;
            Rgba([r, g, b, 255])
        });
        for y in 22..38 {
            for x in 36..180 {
                if (x / 8) % 2 == 0 {
                    grad[(x, y)] = Rgba([255, 255, 255, 255]);
                }
            }
        }
        let mut ps = cluster_lines_to_paragraphs(
            vec![OcrLine { bbox: RectF { x: 30., y: 20., w: 160., h: 20. }, text: "Upgrade".into(), confidence: 1. }],
            &grad,
        );
        analyze_and_inpaint(&grad, &mut ps);
        assert!(ps[0].style.scrim_color.is_none(), "gradient CTA must not get dark scrim: {:?}", ps[0].style.scrim_color);
        assert!(!ps[0].style.needs_stroke, "smooth horizontal gradient must not be classified as complex");

        // Single-line bright blue pill whose OCR box clips white rounded corners on the card.
        let mut pill = RgbaImage::from_pixel(120, 60, Rgba([255, 255, 255, 255]));
        for y in 18..42 {
            for x in 20..100 {
                let in_corner = (x < 24 || x >= 96) && (y < 22 || y >= 38);
                if !in_corner {
                    pill[(x, y)] = Rgba([37, 99, 235, 255]);
                }
            }
        }
        for y in 25..35 {
            for x in 36..84 {
                if x % 8 < 2 {
                    pill[(x, y)] = Rgba([255, 255, 255, 255]);
                }
            }
        }
        let mut pill_ps = cluster_lines_to_paragraphs(
            vec![OcrLine { bbox: RectF { x: 20., y: 20., w: 80., h: 20. }, text: "Enabled".into(), confidence: 1. }],
            &pill,
        );
        analyze_and_inpaint(&pill, &mut pill_ps);
        assert!(pill_ps[0].style.scrim_color.is_none(), "blue pill must not get dark scrim: {:?}", pill_ps[0].style.scrim_color);
    }

    #[test]
    fn complex_photo_scrim_solves_srgb_alpha_and_disables_stroke() {
        // High-contrast noisy black-and-white stripes so neither black nor white reaches 4.5:1.
        let mut img = RgbaImage::from_fn(200, 80, |x, y| {
            let v = if ((x / 5) + (y / 7)) % 2 == 0 { 20 } else { 235 };
            Rgba([v, v, v, 255])
        });
        // Add sparse white text strokes across the center.
        for y in 28..48 {
            for x in 24..176 {
                if x % 12 < 2 {
                    img[(x, y)] = Rgba([255, 255, 255, 255]);
                }
            }
        }
        let mut ps = cluster_lines_to_paragraphs(
            vec![OcrLine { bbox: RectF { x: 20., y: 24., w: 160., h: 26. }, text: "busy photo text".into(), confidence: 1. }],
            &img,
        );
        let out = analyze_and_inpaint(&img, &mut ps);
        let scrim = ps[0].style.scrim_color.expect("unreadable complex bg must emit scrim");
        assert!(!ps[0].style.needs_stroke, "scrim and stroke halo must be mutually exclusive");
        let a = scrim[3] as f32 / 255.0;
        let scrim_rgb = [scrim[0], scrim[1], scrim[2]];
        let fg = ps[0].style.fg_color;
        let mut samples: Vec<Color> = Vec::new();
        for y in (24..50u32).step_by(2) {
            for x in (20..180u32).step_by(5) {
                samples.push(out[(x, y)].0);
            }
        }
        samples.sort_by(|&c1, &c2| luminance(c1).total_cmp(&luminance(c2)));
        let worst = if luminance(fg) >= 0.5 {
            samples[(samples.len() * 9) / 10]
        } else {
            samples[samples.len() / 10]
        };
        let blended = srgb_blend_over(worst, scrim_rgb, a);
        assert!(
            contrast_ratio(fg, blended) >= 4.5 - 0.08,
            "sRGB blended contrast {} below target (scrim={scrim:?}, fg={fg:?}, worst={worst:?})",
            contrast_ratio(fg, blended),
        );
    }

    #[test]
    fn detect_font_class_distinguishes_sans_serif_mono_and_cjk_sans() {
        let make_para = |img: &RgbaImage, text: &str, w: f32, h: f32, fs: f32| -> ParagraphBlock {
            let line = OcrLine {
                bbox: RectF { x: 10., y: 10., w, h },
                text: text.into(),
                confidence: 1.,
            };
            let mut ps = cluster_lines_to_paragraphs(vec![line], img);
            ps[0].style.bg_color = [255, 255, 255, 255];
            ps[0].style.fg_color = [20, 20, 20, 255];
            ps[0].style.orig_font_size = fs;
            ps.remove(0)
        };

        // 1) Synthetic Mono: narrow and wide glyphs centered in a fixed 12px grid (with a space).
        let mut mono = RgbaImage::from_pixel(240, 44, Rgba([255, 255, 255, 255]));
        for slot in [0usize, 1, 2, 3, 4, 5, 7, 8, 9, 10, 11, 12, 13, 14] {
            let cx = 18 + slot * 12;
            let hw = if slot % 3 == 0 { 1 } else if slot % 3 == 1 { 3 } else { 2 };
            for y in 12..30 {
                for x in (cx - hw)..=(cx + hw) {
                    mono[(x as u32, y)] = Rgba([20, 20, 20, 255]);
                }
            }
        }
        let p_mono = make_para(&mono, "fn translate_target(a)", 220., 22., 12.2);
        assert_eq!(detect_font_class(&mono, &p_mono, true), FontClass::Mono);

        // 2) Synthetic Latin Serif: vertical stems with short protruding baseline feet.
        let mut serif = RgbaImage::from_pixel(240, 44, Rgba([255, 255, 255, 255]));
        let mut x = 18u32;
        for step in [11u32, 18, 9, 16, 12, 20, 10, 17, 13, 19, 11, 15] {
            for y in 12..30 {
                serif[(x, y)] = Rgba([20, 20, 20, 255]);
                serif[(x + 1, y)] = Rgba([20, 20, 20, 255]);
            }
            for fx in x.saturating_sub(2)..=(x + 3) {
                serif[(fx, 29)] = Rgba([20, 20, 20, 255]);
            }
            x += step;
        }
        let p_serif = make_para(&serif, "Editorial Serif Headlines", 220., 22., 12.3);
        assert_eq!(detect_font_class(&serif, &p_serif, true), FontClass::Serif);

        // 3) Synthetic Latin Sans: proportional spacing without baseline feet.
        let mut sans = RgbaImage::from_pixel(240, 44, Rgba([255, 255, 255, 255]));
        let mut sx = 18u32;
        for step in [11u32, 18, 9, 16, 12, 20, 10, 17, 13, 19, 11, 15] {
            for y in 12..30 {
                sans[(sx, y)] = Rgba([20, 20, 20, 255]);
                sans[(sx + 1, y)] = Rgba([20, 20, 20, 255]);
            }
            sx += step;
        }
        let p_sans = make_para(&sans, "Clean Sans Interface Text", 220., 22., 14.0);
        assert_eq!(detect_font_class(&sans, &p_sans, true), FontClass::Sans);

        // 4) Synthetic CJK Sans (box glyphs like 口/日 with uniform stroke width): must stay Sans.
        let mut cjk_sans = RgbaImage::from_pixel(240, 44, Rgba([255, 255, 255, 255]));
        for i in 0..8u32 {
            let bx = 18 + i * 24;
            for y in 12..30 {
                for t in 0..3 {
                    cjk_sans[(bx + t, y)] = Rgba([20, 20, 20, 255]);
                    cjk_sans[(bx + 15 + t, y)] = Rgba([20, 20, 20, 255]);
                }
            }
            for x in bx..(bx + 18) {
                for t in 0..3 {
                    cjk_sans[(x, 12 + t)] = Rgba([20, 20, 20, 255]);
                    cjk_sans[(x, 27 + t)] = Rgba([20, 20, 20, 255]);
                }
            }
        }
        let p_cjk_sans = make_para(&cjk_sans, "紧急维护公告测试中文无衬线字体", 220., 22., 16.0);
        assert_eq!(detect_font_class(&cjk_sans, &p_cjk_sans, true), FontClass::Sans);

        // 5) Synthetic CJK Serif (thick vertical stems 4px, thin horizontal bars 2px): must be Serif.
        let mut cjk_serif = RgbaImage::from_pixel(240, 44, Rgba([255, 255, 255, 255]));
        for i in 0..8u32 {
            let bx = 18 + i * 24;
            for y in 12..30 {
                for t in 0..4 {
                    cjk_serif[(bx + t, y)] = Rgba([20, 20, 20, 255]);
                    cjk_serif[(bx + 14 + t, y)] = Rgba([20, 20, 20, 255]);
                }
            }
            for x in bx..(bx + 18) {
                for t in 0..2 {
                    cjk_serif[(x, 12 + t)] = Rgba([20, 20, 20, 255]);
                    cjk_serif[(x, 28 + t)] = Rgba([20, 20, 20, 255]);
                }
            }
        }
        let p_cjk_serif = make_para(&cjk_serif, "多言語レイアウト解析と組版設計", 220., 22., 17.0);
        assert_eq!(detect_font_class(&cjk_serif, &p_cjk_serif, true), FontClass::Serif);
    }

    #[test]
    fn nonlinear_2d_glow_uses_diffusion_not_linear_stripe() {
        // Dual radial-like horizontal glow (bright cyan left, dark valley center, bright purple right)
        let (w, h) = (180u32, 80u32);
        let mut img = RgbaImage::from_fn(w, h, |x, _y| {
            let t = x as f32 / (w - 1) as f32;
            let left_glow = (-(t - 0.1).powi(2) / 0.04).exp();
            let right_glow = (-(t - 0.9).powi(2) / 0.04).exp();
            let r = (12.0 + 20.0 * left_glow + 110.0 * right_glow).clamp(0.0, 255.0) as u8;
            let g = (16.0 + 95.0 * left_glow + 30.0 * right_glow).clamp(0.0, 255.0) as u8;
            let b = (28.0 + 130.0 * left_glow + 150.0 * right_glow).clamp(0.0, 255.0) as u8;
            Rgba([r, g, b, 255])
        });
        for x in 40..140 {
            for y in 36..44 {
                if (x / 6) % 2 == 0 {
                    img[(x, y)] = Rgba([245, 248, 255, 255]);
                }
            }
        }
        let mut out = img.clone();
        let rect = RectF { x: 20., y: 26., w: 140., h: 28. };
        let (_, _, complex, solid) = erase(&img, &mut out, rect, &[], false);
        assert!(complex && !solid, "2D dual-glow must avoid 1D linear stripe interpolation");
        // Center valley pixel between glyphs should stay dark, not bridged brightly between left/right glows.
        assert!(out[(90, 40)].0[0] < 45 && out[(90, 40)].0[2] < 65, "center valley got bridged: {:?}", out[(90, 40)]);
    }

    #[test]
    fn tight_blue_pill_erases_text_cleanly_without_corner_bleed() {
        let mut img = RgbaImage::from_pixel(120, 60, Rgba([255, 255, 255, 255]));
        for y in 18..40 {
            for x in 20..90 {
                img[(x, y)] = Rgba([37, 99, 235, 255]);
            }
        }
        // Carve 4 rounded white corners inside the OCR bbox
        for (cx, cy) in [(20u32, 18u32), (89, 18), (20, 39), (89, 39)] {
            img[(cx, cy)] = Rgba([255, 255, 255, 255]);
        }
        for x in 32..78 {
            for y in 26..32 {
                if (x / 4) % 2 == 0 {
                    img[(x, y)] = Rgba([255, 255, 255, 255]);
                }
            }
        }
        let mut out = img.clone();
        let rect = RectF { x: 20., y: 18., w: 70., h: 22. };
        let (_, bg, _, _) = erase(&img, &mut out, rect, &[], false);
        assert_eq!(bg, [37, 99, 235, 255]);
        // Text strokes inside the pill must be restored cleanly to the blue pill color.
        assert!(distance(out[(36, 28)].0, bg) <= 9 * 10 * 10, "residual white text pixel: {:?}", out[(36, 28)]);
    }

    #[test]
    fn harmonic_inpaint_eliminates_faceted_ringing_and_redundant_halo() {
        // Dark brown smooth backdrop with a thick white block letter + dark JPEG ringing edge.
        let (w, h) = (120u32, 72u32);
        let mut img = RgbaImage::from_fn(w, h, |x, y| {
            let r = (70.0 - x as f32 * 0.25 - y as f32 * 0.1).clamp(0.0, 255.0) as u8;
            let g = (52.0 - x as f32 * 0.22 - y as f32 * 0.08).clamp(0.0, 255.0) as u8;
            let b = (40.0 - x as f32 * 0.18 - y as f32 * 0.05).clamp(0.0, 255.0) as u8;
            Rgba([r, g, b, 255])
        });
        // Add subtle noise so it classifies as complex background (like a real photo).
        for y in 0..h {
            for x in 0..w {
                if (x * 7 + y * 13) % 11 == 0 {
                    let p = &mut img[(x, y)].0;
                    p[0] = p[0].saturating_add(14);
                    p[1] = p[1].saturating_add(10);
                    p[2] = p[2].saturating_add(8);
                }
            }
        }
        // Thick white bar surrounded by a 1px dark JPEG ringing halo.
        for y in 16..54 {
            for x in 42..76 {
                let on_ring = x == 42 || x == 75 || y == 16 || y == 53;
                img[(x, y)] = if on_ring {
                    Rgba([14, 6, 2, 255])
                } else {
                    Rgba([248, 246, 244, 255])
                };
            }
        }
        let mut ps = vec![ParagraphBlock {
            id: 0,
            source_bbox: RectF { x: 40., y: 15., w: 38., h: 40. },
            render_bbox: RectF { x: 40., y: 15., w: 38., h: 40. },
            source_lines: vec![OcrLine {
                bbox: RectF { x: 40., y: 15., w: 38., h: 40. },
                text: "DESIGNED".into(),
                confidence: 1.,
            }],
            source_text: "DESIGNED".into(),
            translated_text: "设计".into(),
            glyph_hitboxes: vec![],
            style: ParagraphStyle {
                orig_font_size: 28.,
                is_heading: true,
                ..Default::default()
            },
        }];
        let out = analyze_and_inpaint(&img, &mut ps);
        // Interior must be smoothly reconstructed near dark brown (no ringing dark pit or bright ridge).
        let center = out[(58, 35)].0;
        assert!(center[0] >= 35 && center[0] <= 75, "center got ringing/pit: {center:?}");
        // Scrim must stay off because white text on dark brown already exceeds WCAG 3.0.
        assert!(ps[0].style.scrim_color.is_none(), "high-contrast white heading must not get scrim");
    }
}
