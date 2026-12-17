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
    if contrast_ratio(fg,bg)>=4.5 { return fg; }
    let black = [0,0,0,255];
    if contrast_ratio(black,bg)>contrast_ratio([255;4],bg) { black } else { [255;4] }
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

fn erase(img:&RgbaImage,out:&mut RgbaImage,r:RectF) -> (Color,Color,bool) {
    let (w,h) = img.dimensions();
    let (x0,y0) = (r.x as u32,r.y as u32);
    let (x1,y1) = ((r.right().ceil() as u32).min(w),(r.bottom().ceil() as u32).min(h));
    if x0>=x1 || y0>=y1 { return ([0;4],[255;4],false); }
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
    let near = ring.iter().filter(|c| (0..3).all(|i| c[i].abs_diff(bg[i])<=8)).count();
    let sigma = spread(&ring);
    let solid = sigma<=6. && near*10>=ring.len()*9;
    let gradient = sigma>6. && edges.chunks_exact(2).any(|pair|
        pair.iter().all(|e| !e.is_empty() && spread(e)<=5.));
    let complex = !solid && !gradient;

    let mut pixels = vec![];
    let mut hist = [0usize;256];
    for y in y0..y1 {
        for x in x0..x1 {
            let c = img[(x,y)].0;
            let d = distance(c,bg);
            let bin = (d/2295) as usize;
            hist[bin]+=1;
            pixels.push((d,bin,x,y,c));
        }
    }
    let threshold = otsu(&hist);
    pixels.retain(|p| p.1>threshold);
    let half = pixels.len().div_ceil(2);
    if half<pixels.len() { pixels.select_nth_unstable_by(half,|a,b| b.0.cmp(&a.0)); }
    let fg = median(&pixels[..half].iter().map(|p| p.4).collect::<Vec<_>>());

    if complex {
        // Dilate the stroke mask, seed with background and diffuse only inside it.
        let mut mask = vec![false; ((right-left)*(bottom-top)) as usize];
        for (_,_,x,y,_) in pixels {
            for j in y.saturating_sub(1)..=(y+1).min(h-1) {
                for i in x.saturating_sub(1)..=(x+1).min(w-1) {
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
                    for i in x.saturating_sub(1)..=(x+1).min(w-1) {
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
            for x in left..right {
                out[(x,y)] = Rgba(if solid { bg } else {
                    let u = (x-l) as f32/(end_x-l).max(1) as f32;
                    let v = (y-t) as f32/(end_y-t).max(1) as f32;
                    mix(mix(img[(l,t)].0,img[(end_x,t)].0,u),
                        mix(img[(l,end_y)].0,img[(end_x,end_y)].0,u),v)
                });
            }
        }
    }
    (fg,bg,complex)
}

pub fn analyze_and_inpaint(img:&RgbaImage, paragraphs:&mut [ParagraphBlock]) -> RgbaImage {
    let mut out = img.clone();
    for p in paragraphs {
        paint_block(img, &mut out, p);
    }
    out
}

pub(super) fn paint_block(img: &RgbaImage, out: &mut RgbaImage, p: &mut ParagraphBlock) {
    let (mut foreground,mut background) = (vec![],vec![]);
    p.style.needs_stroke=false;
    for line in &p.source_lines {
        let (fg,bg,complex) = erase(img,out,line.bbox);
        foreground.push(fg);
        background.push(bg);
        p.style.needs_stroke |= complex;
    }
    p.style.bg_color=median(&background);
    p.style.fg_color=ensure_wcag_contrast(median(&foreground),p.style.bg_color);
}
