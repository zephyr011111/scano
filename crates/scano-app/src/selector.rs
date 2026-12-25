use softbuffer::{Context, Rect, Surface};
use std::{
    error::Error,
    io::{Read, Write},
    num::NonZeroU32,
    path::Path,
    sync::Arc,
};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, KeyEvent, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{Key, NamedKey},
    window::{CursorIcon, Fullscreen, Window, WindowId, WindowLevel},
};

const BORDER_W: f32 = 2.0;
const CORNER_R: f32 = 8.0;
const HANDLE_R: f32 = 4.0;
const HANDLE_RING_W: f32 = 1.8;
const DIM_SCALE: u32 = 120;
const LABEL_H: u32 = 26;
const LABEL_GAP: u32 = 6;
const LABEL_PAD_X: u32 = 9;
const LABEL_MAX_W: u32 = 160;
const DIRTY_PAD: u32 = 48;

#[inline]
fn blend_px(dst: u32, r: u32, g: u32, b: u32, alpha: f32) -> u32 {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.002 {
        return dst;
    }
    if a >= 0.998 {
        return (r << 16) | (g << 8) | b;
    }
    let dr = (dst >> 16) & 0xFF;
    let dg = (dst >> 8) & 0xFF;
    let db = dst & 0xFF;
    let inv = 1.0 - a;
    let nr = (r as f32 * a + dr as f32 * inv).round().clamp(0.0, 255.0) as u32;
    let ng = (g as f32 * a + dg as f32 * inv).round().clamp(0.0, 255.0) as u32;
    let nb = (b as f32 * a + db as f32 * inv).round().clamp(0.0, 255.0) as u32;
    (nr << 16) | (ng << 8) | nb
}

#[inline]
fn rounded_rect_sdf(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let cx = (x0 + x1) * 0.5;
    let cy = (y0 + y1) * 0.5;
    let hw = (x1 - x0) * 0.5;
    let hh = (y1 - y0) * 0.5;
    let r = r.min(hw).min(hh).max(0.0);
    let qx = (px - cx).abs() - (hw - r);
    let qy = (py - cy).abs() - (hh - r);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BoxRect {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

impl BoxRect {
    fn from_points(a: (i32, i32), b: (i32, i32), w: u32, h: u32) -> Option<Self> {
        let x0 = a.0.min(b.0).clamp(0, w as i32) as u32;
        let x1 = a.0.max(b.0).clamp(0, w as i32) as u32;
        let y0 = a.1.min(b.1).clamp(0, h as i32) as u32;
        let y1 = a.1.max(b.1).clamp(0, h as i32) as u32;
        (x1 > x0 && y1 > y0).then_some(Self { x0, y0, x1, y1 })
    }

    fn expand(self, pad: u32, w: u32, h: u32) -> Self {
        Self {
            x0: self.x0.saturating_sub(pad),
            y0: self.y0.saturating_sub(pad),
            x1: (self.x1 + pad).min(w),
            y1: (self.y1 + pad).min(h),
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    fn intersect(self, other: Self) -> Option<Self> {
        let x0 = self.x0.max(other.x0);
        let y0 = self.y0.max(other.y0);
        let x1 = self.x1.min(other.x1);
        let y1 = self.y1.min(other.y1);
        (x1 > x0 && y1 > y0).then_some(Self { x0, y0, x1, y1 })
    }

    fn to_softbuffer(self) -> Option<Rect> {
        let width = NonZeroU32::new(self.x1.saturating_sub(self.x0))?;
        let height = NonZeroU32::new(self.y1.saturating_sub(self.y0))?;
        Some(Rect {
            x: self.x0,
            y: self.y0,
            width,
            height,
        })
    }
}

pub fn map_region_to_image(
    rect: [i32; 4],
    win: (u32, u32),
    img: (u32, u32),
) -> Option<[u32; 4]> {
    if win.0 == 0 || win.1 == 0 || img.0 == 0 || img.1 == 0 {
        return None;
    }
    let b = BoxRect::from_points((rect[0], rect[1]), (rect[2], rect[3]), win.0, win.1)?;
    if b.x1 - b.x0 < 4 || b.y1 - b.y0 < 4 {
        return None;
    }
    let sx = img.0 as f64 / win.0 as f64;
    let sy = img.1 as f64 / win.1 as f64;
    let x0 = ((b.x0 as f64 * sx).floor() as u32).min(img.0.saturating_sub(1));
    let y0 = ((b.y0 as f64 * sy).floor() as u32).min(img.1.saturating_sub(1));
    let x1 = ((b.x1 as f64 * sx).ceil() as u32).clamp(x0 + 1, img.0);
    let y1 = ((b.y1 as f64 * sy).ceil() as u32).clamp(y0 + 1, img.1);
    Some([x0, y0, x1 - x0, y1 - y0])
}

fn build_buffers(rgba: &[u8], iw: u32, ih: u32, ww: u32, wh: u32) -> (Vec<u32>, Vec<u32>) {
    let len = (ww as usize) * (wh as usize);
    let mut orig = vec![0u32; len];
    let mut dim = vec![0u32; len];
    if iw == ww && ih == wh {
        for (i, px) in rgba.chunks_exact(4).take(len).enumerate() {
            let (r, g, b) = (px[0] as u32, px[1] as u32, px[2] as u32);
            orig[i] = (r << 16) | (g << 8) | b;
            let (dr, dg, db) = ((r * DIM_SCALE) >> 8, (g * DIM_SCALE) >> 8, (b * DIM_SCALE) >> 8);
            dim[i] = (dr << 16) | (dg << 8) | db;
        }
    } else {
        for y in 0..wh {
            let sy = ((y as u64 * ih as u64) / wh as u64) as usize;
            let dst_row = y as usize * ww as usize;
            let src_row = sy * iw as usize;
            for x in 0..ww {
                let sx = ((x as u64 * iw as u64) / ww as u64) as usize;
                let off = (src_row + sx) * 4;
                let (r, g, b) = (rgba[off] as u32, rgba[off + 1] as u32, rgba[off + 2] as u32);
                orig[dst_row + x as usize] = (r << 16) | (g << 8) | b;
                let (dr, dg, db) = ((r * DIM_SCALE) >> 8, (g * DIM_SCALE) >> 8, (b * DIM_SCALE) >> 8);
                dim[dst_row + x as usize] = (dr << 16) | (dg << 8) | db;
            }
        }
    }
    (orig, dim)
}

fn blit_rect(dst: &mut [u32], src: &[u32], stride: u32, r: BoxRect) {
    let s = stride as usize;
    let x0 = r.x0 as usize;
    let x1 = r.x1 as usize;
    for y in r.y0 as usize..r.y1 as usize {
        let row = y * s;
        dst[row + x0..row + x1].copy_from_slice(&src[row + x0..row + x1]);
    }
}

/// Draw LumineCapture-style rounded bright cutout corners, anti-aliased `#3482FF` border,
/// and crisp white-filled / blue-ringed corner anchors during active drag selection.
fn paint_selection_chrome(
    dst: &mut [u32],
    dim: &[u32],
    w: u32,
    h: u32,
    r: BoxRect,
    clip: BoxRect,
    show_handles: bool,
) {
    let s = w as usize;
    let x0 = r.x0 as f32;
    let y0 = r.y0 as f32;
    let x1 = r.x1 as f32;
    let y1 = r.y1 as f32;
    let rw = x1 - x0;
    let rh = y1 - y0;
    let radius = CORNER_R.min(rw * 0.5).min(rh * 0.5);
    let inner_r = (radius - BORDER_W * 0.5).max(0.0);

    // 1. Round the bright cutout corners (matching LumineCapture dim_hole_corners).
    if inner_r > 0.5 {
        let side = inner_r.ceil() as u32 + 1;
        let corners = [
            (r.x0, r.y0, (r.x0 + side).min(r.x1), (r.y0 + side).min(r.y1)),
            (r.x1.saturating_sub(side).max(r.x0), r.y0, r.x1, (r.y0 + side).min(r.y1)),
            (r.x0, r.y1.saturating_sub(side).max(r.y0), (r.x0 + side).min(r.x1), r.y1),
            (r.x1.saturating_sub(side).max(r.x0), r.y1.saturating_sub(side).max(r.y0), r.x1, r.y1),
        ];
        for (cx0, cy0, cx1, cy1) in corners {
            let box_c = BoxRect { x0: cx0, y0: cy0, x1: cx1, y1: cy1 };
            if let Some(c) = box_c.intersect(clip) {
                for y in c.y0..c.y1 {
                    let row = y as usize * s;
                    for x in c.x0..c.x1 {
                        let d = rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, x0, y0, x1, y1, inner_r);
                        if d > -0.5 {
                            let a = (d + 0.5).clamp(0.0, 1.0);
                            let idx = row + x as usize;
                            let dm = dim[idx];
                            dst[idx] = blend_px(dst[idx], (dm >> 16) & 0xFF, (dm >> 8) & 0xFF, dm & 0xFF, a);
                        }
                    }
                }
            }
        }
    }

    // 2. Anti-aliased `#3482FF` rounded border straddling the selection edge.
    let half_w = BORDER_W * 0.5;
    let bx0 = x0 - half_w;
    let by0 = y0 - half_w;
    let bx1 = x1 + half_w;
    let by1 = y1 + half_w;
    let stroke_box = r.expand(BORDER_W.ceil() as u32 + 1, w, h);
    if let Some(c) = stroke_box.intersect(clip) {
        let mid_r = radius;
        for y in c.y0..c.y1 {
            let py = y as f32 + 0.5;
            let row = y as usize * s;
            let in_vert_band = py < y0 + radius + 3.0 || py > y1 - radius - 3.0;
            for x in c.x0..c.x1 {
                let px = x as f32 + 0.5;
                if !in_vert_band && px > x0 + 3.0 && px < x1 - 3.0 {
                    continue;
                }
                let d_outer = rounded_rect_sdf(px, py, bx0, by0, bx1, by1, mid_r);
                let dist_center = (d_outer + half_w).abs();
                let cov = (half_w + 0.5 - dist_center).clamp(0.0, 1.0);
                if cov > 0.004 {
                    dst[row + x as usize] = blend_px(dst[row + x as usize], 0x34, 0x82, 0xFF, cov);
                }
            }
        }
    }

    // 3. Four corner anchor circles (white fill + `#3482FF` ring) when box is large enough.
    if show_handles && rw >= 16.0 && rh >= 16.0 {
        let pts = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
        let outer_r = HANDLE_R + HANDLE_RING_W * 0.5;
        let inner_fill_r = HANDLE_R - HANDLE_RING_W * 0.5;
        let pad = outer_r.ceil() as i32 + 1;
        for (hx, hy) in pts {
            let hbox = BoxRect {
                x0: (hx.floor() as i32 - pad).max(0) as u32,
                y0: (hy.floor() as i32 - pad).max(0) as u32,
                x1: (hx.ceil() as i32 + pad).min(w as i32).max(0) as u32,
                y1: (hy.ceil() as i32 + pad).min(h as i32).max(0) as u32,
            };
            if let Some(c) = hbox.intersect(clip) {
                for y in c.y0..c.y1 {
                    let dy = (y as f32 + 0.5) - hy;
                    let row = y as usize * s;
                    for x in c.x0..c.x1 {
                        let dx = (x as f32 + 0.5) - hx;
                        let dist = (dx * dx + dy * dy).sqrt();
                        let ring_cov = (outer_r + 0.5 - dist).clamp(0.0, 1.0);
                        if ring_cov > 0.004 {
                            let idx = row + x as usize;
                            if dist < inner_fill_r + 0.5 {
                                let fill_a = (inner_fill_r + 0.5 - dist).clamp(0.0, 1.0);
                                let with_ring = blend_px(dst[idx], 0x34, 0x82, 0xFF, ring_cov);
                                dst[idx] = blend_px(with_ring, 0xFF, 0xFF, 0xFF, fill_a);
                            } else {
                                dst[idx] = blend_px(dst[idx], 0x34, 0x82, 0xFF, ring_cov);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        '×' => [0b00000, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b00000],
        _ => [0; 7],
    }
}

fn size_label_rect(sel: BoxRect, win_w: u32, win_h: u32, text: &str) -> BoxRect {
    let char_count = text.chars().count() as u32;
    let glyph_step = 7u32;
    let pill_w = (char_count * glyph_step + LABEL_PAD_X * 2 + 2).min(LABEL_MAX_W).min(win_w.saturating_sub(8));
    let x_max = win_w.saturating_sub(pill_w + 4);
    let below_y = sel.y1 + LABEL_GAP;
    let above_y = sel.y0.saturating_sub(LABEL_GAP + LABEL_H);
    let (cx, y) = if below_y + LABEL_H + 4 <= win_h {
        (sel.x0, below_y)
    } else if sel.y0 >= LABEL_GAP + LABEL_H + 4 {
        (sel.x0, above_y)
    } else {
        (sel.x0 + LABEL_GAP, sel.y1.saturating_sub(LABEL_GAP + LABEL_H))
    };
    let x = cx.clamp(4, x_max.max(4));
    BoxRect {
        x0: x,
        y0: y.clamp(4, win_h.saturating_sub(LABEL_H + 4).max(4)),
        x1: (x + pill_w).min(win_w),
        y1: (y.clamp(4, win_h.saturating_sub(LABEL_H + 4).max(4)) + LABEL_H).min(win_h),
    }
}

fn draw_size_pill(dst: &mut [u32], w: u32, h: u32, pill: BoxRect, text: &str, clip: BoxRect) {
    let s = w as usize;
    let x0 = pill.x0 as f32;
    let y0 = pill.y0 as f32;
    let x1 = pill.x1 as f32;
    let y1 = pill.y1 as f32;
    let radius = 8.0_f32.min((y1 - y0) * 0.5);
    let shadow_area = pill.expand(8, w, h);
    if let Some(c) = shadow_area.intersect(clip) {
        for y in c.y0..c.y1 {
            let py = y as f32 + 0.5;
            let row = y as usize * s;
            for x in c.x0..c.x1 {
                let px = x as f32 + 0.5;
                let ds = rounded_rect_sdf(px, py - 2.0, x0, y0, x1, y1, radius);
                let idx = row + x as usize;
                if ds > -0.5 && ds < 6.0 {
                    let sh = ((1.0 - (ds + 0.5) / 6.5).max(0.0)).powi(2) * 0.14;
                    dst[idx] = blend_px(dst[idx], 0x0F, 0x17, 0x2A, sh);
                }
                let d = rounded_rect_sdf(px, py, x0, y0, x1, y1, radius);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.004 {
                    dst[idx] = blend_px(dst[idx], 0xFF, 0xFF, 0xFF, cov * 0.96);
                }
                let b_cov = (0.5 - (d + 0.5).abs()).clamp(0.0, 1.0);
                if b_cov > 0.004 {
                    dst[idx] = blend_px(dst[idx], 0x0F, 0x17, 0x2A, b_cov * 0.10);
                }
            }
        }
    }
    let char_count = text.chars().count() as u32;
    let text_w = char_count * 7;
    let mut tx = pill.x0 + (pill.x1.saturating_sub(pill.x0).saturating_sub(text_w)) / 2 + 1;
    let ty = pill.y0 + (pill.y1.saturating_sub(pill.y0).saturating_sub(7)) / 2;
    for ch in text.chars() {
        let rows = glyph_5x7(ch);
        for (ry, bits) in rows.iter().enumerate() {
            let py = ty + ry as u32;
            if py < clip.y0 || py >= clip.y1 || py >= h {
                continue;
            }
            for rx in 0..5u32 {
                if (bits & (1 << (4 - rx))) != 0 {
                    let px = tx + rx;
                    if px >= clip.x0 && px < clip.x1 && px < w {
                        dst[py as usize * s + px as usize] = 0x001F_2329;
                    }
                }
            }
        }
        tx += 7;
    }
}

struct SelectorApp {
    rgba: Vec<u8>,
    img_w: u32,
    img_h: u32,
    window: Option<Arc<Window>>,
    _ctx: Option<Context<Arc<Window>>>,
    surface: Option<Surface<Arc<Window>, Arc<Window>>>,
    win_w: u32,
    win_h: u32,
    orig: Vec<u32>,
    dim: Vec<u32>,
    anchor: Option<(i32, i32)>,
    current: Option<(i32, i32)>,
    frozen: Option<BoxRect>,
    history: [Option<BoxRect>; 2],
    needs_full: bool,
    proxy: EventLoopProxy<()>,
}

impl SelectorApp {
    fn ensure_size(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 || (self.win_w == w && self.win_h == h) {
            return;
        }
        self.win_w = w;
        self.win_h = h;
        let (orig, dim) = build_buffers(&self.rgba, self.img_w, self.img_h, w, h);
        self.orig = orig;
        self.dim = dim;
        if let Some(surface) = &mut self.surface
            && let (Some(nw), Some(nh)) = (NonZeroU32::new(w), NonZeroU32::new(h))
        {
            let _ = surface.resize(nw, nh);
        }
        self.history = [None, None];
        self.needs_full = true;
    }

    fn paint(&mut self) {
        let Some(window) = &self.window else { return };
        let sz = window.inner_size();
        self.ensure_size(sz.width, sz.height);
        if self.win_w == 0 || self.win_h == 0 {
            return;
        }
        let Some(surface) = &mut self.surface else { return };
        let Ok(mut buf) = surface.buffer_mut() else { return };
        if buf.len() != self.dim.len() {
            return;
        }
        let curr = self.frozen.or_else(|| {
            self.anchor
                .zip(self.current)
                .and_then(|(a, b)| BoxRect::from_points(a, b, self.win_w, self.win_h))
        });
        let label_info = if self.frozen.is_none() && self.anchor.is_some() {
            curr.map(|r| {
                let txt = format!(
                    "{}×{}",
                    r.x1.saturating_sub(r.x0),
                    r.y1.saturating_sub(r.y0)
                );
                let pill = size_label_rect(r, self.win_w, self.win_h, &txt);
                (pill, txt)
            })
        } else {
            None
        };
        let whole = BoxRect {
            x0: 0,
            y0: 0,
            x1: self.win_w,
            y1: self.win_h,
        };
        let age = buf.age();
        let full = self.needs_full || age == 0 || age > 2;
        if full {
            buf.copy_from_slice(&self.dim);
            if let Some(r) = curr {
                blit_rect(&mut buf, &self.orig, self.win_w, r);
                paint_selection_chrome(&mut buf, &self.dim, self.win_w, self.win_h, r, whole, self.frozen.is_none());
            }
            if let Some((pill, ref txt)) = label_info {
                draw_size_pill(&mut buf, self.win_w, self.win_h, pill, txt, whole);
            }
            self.needs_full = false;
            self.history = [curr, self.history[0]];
            let _ = buf.present();
            return;
        }
        let mut dirty = curr;
        if let Some((pill, _)) = &label_info {
            dirty = Some(dirty.map_or(*pill, |d| d.union(*pill)));
        }
        for past in self.history.iter().take(age as usize).flatten().copied() {
            dirty = Some(dirty.map_or(past, |d| d.union(past)));
        }
        let Some(dirty) = dirty.map(|d| d.expand(DIRTY_PAD, self.win_w, self.win_h)) else {
            return;
        };
        if self.history[0] == curr && age == 1 {
            return;
        }
        blit_rect(&mut buf, &self.dim, self.win_w, dirty);
        if let Some(r) = curr {
            if let Some(inter) = r.intersect(dirty) {
                blit_rect(&mut buf, &self.orig, self.win_w, inter);
            }
            paint_selection_chrome(&mut buf, &self.dim, self.win_w, self.win_h, r, dirty, self.frozen.is_none());
        }
        if let Some((pill, ref txt)) = label_info {
            draw_size_pill(&mut buf, self.win_w, self.win_h, pill, txt, dirty);
        }
        self.history = [curr, self.history[0]];
        if let Some(rect) = dirty.to_softbuffer() {
            let _ = buf.present_with_damage(&[rect]);
        } else {
            let _ = buf.present();
        }
    }
}

impl ApplicationHandler<()> for SelectorApp {
    fn user_event(&mut self, event_loop: &ActiveEventLoop, (): ()) {
        event_loop.exit();
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        #[allow(unused_mut)]
        let mut attrs = Window::default_attributes()
            .with_title("Scano")
            .with_decorations(false)
            .with_fullscreen(Some(Fullscreen::Borderless(None)))
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_cursor(CursorIcon::Crosshair);
        #[cfg(target_os = "linux")]
        {
            use winit::platform::wayland::WindowAttributesExtWayland;
            attrs = attrs.with_name("scano", "scano");
        }
        let Ok(win) = event_loop.create_window(attrs) else {
            event_loop.exit();
            return;
        };
        let win = Arc::new(win);
        let Ok(ctx) = Context::new(win.clone()) else {
            event_loop.exit();
            return;
        };
        let Ok(surface) = Surface::new(&ctx, win.clone()) else {
            event_loop.exit();
            return;
        };
        let sz = win.inner_size();
        self._ctx = Some(ctx);
        self.surface = Some(surface);
        self.window = Some(win.clone());
        self.ensure_size(sz.width, sz.height);
        win.request_redraw();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::Resized(sz) => {
                self.ensure_size(sz.width, sz.height);
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } if self.frozen.is_none() => {
                let pt = (position.x.round() as i32, position.y.round() as i32);
                if self.current != Some(pt) {
                    self.current = Some(pt);
                    if self.anchor.is_some()
                        && let Some(w) = &self.window
                    {
                        w.request_redraw();
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } if self.frozen.is_none() => {
                if self.current.is_some() {
                    self.anchor = self.current;
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } if self.frozen.is_none() => {
                if let (Some(a), Some(b)) = (self.anchor.take(), self.current) {
                    if let Some([x, y, rw, rh]) =
                        map_region_to_image([a.0, a.1, b.0, b.1], (self.win_w, self.win_h), (self.img_w, self.img_h))
                    {
                        // Emit coordinates immediately and keep the dimmed overlay alive
                        // until the parent closes stdin (after its own overlay is visible)
                        // so the desktop does not flash between windows.
                        println!("{x} {y} {rw} {rh}");
                        let _ = std::io::stdout().flush();
                        self.frozen = BoxRect::from_points(a, b, self.win_w, self.win_h);
                        if let Some(w) = &self.window {
                            w.set_cursor(CursorIcon::Default);
                            w.request_redraw();
                        }
                        let proxy = self.proxy.clone();
                        std::thread::spawn(move || {
                            let mut buf = [0u8; 1];
                            let _ = std::io::stdin().read(&mut buf);
                            let _ = proxy.send_event(());
                        });
                    } else if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Right,
                ..
            } => {
                event_loop.exit();
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key: Key::Named(NamedKey::Escape),
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => {
                event_loop.exit();
            }
            WindowEvent::RedrawRequested => self.paint(),
            _ => {}
        }
    }
}

pub fn run(path: &Path, img_w: u32, img_h: u32) -> Result<(), Box<dyn Error>> {
    let expected = (img_w as usize)
        .checked_mul(img_h as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or("image dimensions overflow")?;
    let rgba = std::fs::read(path)?;
    if rgba.len() != expected {
        return Err("raw rgba length mismatch".into());
    }
    let event_loop = EventLoop::<()>::with_user_event().build()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();
    let mut app = SelectorApp {
        rgba,
        img_w,
        img_h,
        window: None,
        _ctx: None,
        surface: None,
        win_w: 0,
        win_h: 0,
        orig: Vec::new(),
        dim: Vec::new(),
        anchor: None,
        current: None,
        frozen: None,
        history: [None, None],
        needs_full: true,
        proxy,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_reverse_and_hidpi_regions() {
        assert_eq!(
            map_region_to_image([200, 100, 100, 50], (1000, 500), (2000, 1000)),
            Some([200, 100, 200, 100])
        );
        assert_eq!(
            map_region_to_image([0, 0, 2, 2], (1000, 500), (1000, 500)),
            None
        );
        assert_eq!(
            map_region_to_image([-20, 490, 50, 520], (1000, 500), (1000, 500)),
            Some([0, 490, 50, 10])
        );
    }
}
