//! Pure-Rust SDF anti-aliased painting primitives, LumineCapture-style selection
//! chrome, and toolbar emergence animation math for the native Win32 overlay.
//!
//! Kept platform-independent (no `#[cfg(windows)]`) so every helper is unit-tested
//! on Linux CI as well as Windows. STRICTLY Rust edition 2021 (no `let-chains`).

use crate::geometry::PhysicalRect;

pub const ACCENT_RGB: (u8, u8, u8) = (0x34, 0x82, 0xFF);
pub const FLOAT_BG_RGB: (u8, u8, u8) = (0xFF, 0xFF, 0xFF);
pub const FLOAT_BORDER_RGB: (u8, u8, u8) = (0x0F, 0x17, 0x2A);
pub const FLOAT_DIVIDER_RGB: (u8, u8, u8) = (0xE5, 0xE7, 0xEB);
pub const FLOAT_HOVER_RGB: (u8, u8, u8) = (0xF0, 0xF2, 0xF5);
pub const ACCENT_SOFT_RGB: (u8, u8, u8) = (0xEA, 0xF2, 0xFF);
pub const DANGER_SOFT_RGB: (u8, u8, u8) = (0xFD, 0xF2, 0xF0);
pub const SIZE_TEXT_BGRA: [u8; 4] = [0x29, 0x23, 0x1F, 0xFF];

/// Animation state replicating LumineCapture's floating toolbar emergence & slide.
#[derive(Clone, Copy, Debug)]
pub struct ToolbarAnimState {
    pub opacity: f32,
    pub render_x: f32,
    pub render_y: f32,
    pub target_x: f32,
    pub target_y: f32,
    pub initialized: bool,
}

impl Default for ToolbarAnimState {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            render_x: 0.0,
            render_y: 0.0,
            target_x: 0.0,
            target_y: 0.0,
            initialized: false,
        }
    }
}

impl ToolbarAnimState {
    /// Start a fresh emergence from towards the selection (`offset_y` is added to target_y).
    pub fn start_emergence(&mut self, target_x: f32, target_y: f32, offset_y: f32) {
        self.opacity = 0.0;
        self.target_x = target_x;
        self.target_y = target_y;
        self.render_x = target_x;
        self.render_y = target_y + offset_y;
        self.initialized = true;
    }

    /// Glide smoothly from the current rendered position toward a new target rect
    /// (used when transitioning Loading -> Ready / Error).
    pub fn retarget_glide(&mut self, target_x: f32, target_y: f32, from_opacity: f32, offset_y: f32) {
        if !self.initialized {
            self.start_emergence(target_x, target_y, offset_y);
            return;
        }
        self.target_x = target_x;
        self.target_y = target_y;
        self.render_x = target_x;
        self.render_y = target_y + offset_y;
        self.opacity = self.opacity.min(from_opacity).clamp(0.0, 1.0);
    }

    pub fn is_animating(&self) -> bool {
        self.opacity < 0.995
            || (self.render_x - self.target_x).abs() > 0.35
            || (self.render_y - self.target_y).abs() > 0.35
    }

    /// Advance animation by `dt` seconds. Returns `true` if a redraw is needed.
    pub fn step(&mut self, dt: f32) -> bool {
        if !self.is_animating() {
            self.opacity = 1.0;
            self.render_x = self.target_x;
            self.render_y = self.target_y;
            return false;
        }
        let dt = dt.clamp(0.001, 0.05);
        self.opacity = (self.opacity + 5.5 * dt).min(1.0);
        let k = 1.0 - (-14.0 * dt).exp();
        self.render_x += (self.target_x - self.render_x) * k;
        self.render_y += (self.target_y - self.render_y) * k;
        if self.opacity >= 0.995 {
            self.opacity = 1.0;
        }
        if (self.render_x - self.target_x).abs() <= 0.35 {
            self.render_x = self.target_x;
        }
        if (self.render_y - self.target_y).abs() <= 0.35 {
            self.render_y = self.target_y;
        }
        true
    }
}

#[inline]
fn blend_bgra_px(dst: &mut [u8], rgb: (u8, u8, u8), alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.002 {
        return;
    }
    if a >= 0.998 {
        dst[0] = rgb.2;
        dst[1] = rgb.1;
        dst[2] = rgb.0;
        dst[3] = 255;
        return;
    }
    let inv = 1.0 - a;
    dst[0] = (rgb.2 as f32 * a + dst[0] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[1] = (rgb.1 as f32 * a + dst[1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[2] = (rgb.0 as f32 * a + dst[2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[3] = 255;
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

/// Draw soft drop shadow under a rounded rectangle onto a 32-bit BGRA buffer.
pub fn draw_sdf_shadow_rect_bgra(
    dst: &mut [u8],
    buf_w: u32,
    buf_h: u32,
    r: PhysicalRect,
    radius: f32,
    offset_y: f32,
    blur: f32,
    alpha: f32,
) {
    let pad = (blur.ceil() as i32 + 2).max(2);
    let x0_i = (r.x - pad).max(0);
    let y0_i = (r.y + offset_y.floor() as i32 - pad).max(0);
    let x1_i = (r.right() + pad).min(buf_w as i32);
    let y1_i = (r.bottom() + offset_y.ceil() as i32 + pad).min(buf_h as i32);
    if x1_i <= x0_i || y1_i <= y0_i {
        return;
    }
    let rx0 = r.x as f32;
    let ry0 = r.y as f32;
    let rx1 = r.right() as f32;
    let ry1 = r.bottom() as f32;
    let stride = buf_w as usize * 4;
    let denom = blur.max(1.0);

    for y in y0_i..y1_i {
        let py = y as f32 + 0.5 - offset_y;
        let row = y as usize * stride;
        for x in x0_i..x1_i {
            let px = x as f32 + 0.5;
            let d = rounded_rect_sdf(px, py, rx0, ry0, rx1, ry1, radius);
            if d > denom {
                continue;
            }
            let norm = ((d + 1.0) / (denom + 1.0)).clamp(0.0, 1.0);
            let falloff = (1.0 - norm) * (1.0 - norm);
            let a = falloff * alpha;
            if a > 0.002 {
                let off = row + x as usize * 4;
                blend_bgra_px(&mut dst[off..off + 4], FLOAT_BORDER_RGB, a);
            }
        }
    }
}

/// Draw an anti-aliased rounded capsule fill + optional 1px inner border.
pub fn draw_sdf_capsule_bgra(
    dst: &mut [u8],
    buf_w: u32,
    buf_h: u32,
    r: PhysicalRect,
    radius: f32,
    fill_rgb: (u8, u8, u8),
    fill_alpha: f32,
    border: Option<((u8, u8, u8), f32)>,
) {
    let x0_i = (r.x - 1).max(0);
    let y0_i = (r.y - 1).max(0);
    let x1_i = (r.right() + 1).min(buf_w as i32);
    let y1_i = (r.bottom() + 1).min(buf_h as i32);
    if x1_i <= x0_i || y1_i <= y0_i {
        return;
    }
    let rx0 = r.x as f32;
    let ry0 = r.y as f32;
    let rx1 = r.right() as f32;
    let ry1 = r.bottom() as f32;
    let stride = buf_w as usize * 4;

    for y in y0_i..y1_i {
        let py = y as f32 + 0.5;
        let row = y as usize * stride;
        for x in x0_i..x1_i {
            let px = x as f32 + 0.5;
            let d = rounded_rect_sdf(px, py, rx0, ry0, rx1, ry1, radius);
            if d > 1.0 {
                continue;
            }
            let off = row + x as usize * 4;
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov > 0.004 && fill_alpha > 0.002 {
                blend_bgra_px(&mut dst[off..off + 4], fill_rgb, cov * fill_alpha);
            }
            if let Some((brgb, balpha)) = border {
                let b_cov = (0.5 - (d + 0.5).abs()).clamp(0.0, 1.0);
                if b_cov > 0.004 && balpha > 0.002 {
                    blend_bgra_px(&mut dst[off..off + 4], brgb, b_cov * balpha);
                }
            }
        }
    }
}

/// Draw LumineCapture-style rounded bright cutout corners, anti-aliased `#3482FF` border,
/// and four white-filled / blue-ringed circular corner anchors.
pub fn paint_lumine_selection_bgra(
    dst: &mut [u8],
    dim: &[u8],
    buf_w: u32,
    buf_h: u32,
    r: PhysicalRect,
    clip: PhysicalRect,
    scale: f32,
    show_handles: bool,
) {
    let x0 = r.x as f32;
    let y0 = r.y as f32;
    let x1 = r.right() as f32;
    let y1 = r.bottom() as f32;
    let rw = x1 - x0;
    let rh = y1 - y0;
    let border_w = (2.0 * scale).max(1.5);
    let radius = (8.0 * scale).min(rw * 0.5).min(rh * 0.5);
    let inner_r = (radius - border_w * 0.5).max(0.0);
    let stride = buf_w as usize * 4;

    if inner_r > 0.5 {
        let side = inner_r.ceil() as i32 + 1;
        let corners = [
            PhysicalRect::from_ltrb(r.x, r.y, (r.x + side).min(r.right()), (r.y + side).min(r.bottom())),
            PhysicalRect::from_ltrb((r.right() - side).max(r.x), r.y, r.right(), (r.y + side).min(r.bottom())),
            PhysicalRect::from_ltrb(r.x, (r.bottom() - side).max(r.y), (r.x + side).min(r.right()), r.bottom()),
            PhysicalRect::from_ltrb((r.right() - side).max(r.x), (r.bottom() - side).max(r.y), r.right(), r.bottom()),
        ];
        for corner in &corners {
            if let Some(c) = corner.intersect(&clip) {
                for y in c.y..c.bottom() {
                    let row = y as usize * stride;
                    for x in c.x..c.right() {
                        let d = rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, x0, y0, x1, y1, inner_r);
                        if d > -0.5 {
                            let a = (d + 0.5).clamp(0.0, 1.0);
                            let off = row + x as usize * 4;
                            let rgb = (dim[off + 2], dim[off + 1], dim[off]);
                            blend_bgra_px(&mut dst[off..off + 4], rgb, a);
                        }
                    }
                }
            }
        }
    }

    let half_w = border_w * 0.5;
    let stroke_box = r.expand_clamped(border_w.ceil() as i32 + 1, buf_w, buf_h);
    if let Some(c) = stroke_box.intersect(&clip) {
        let bx0 = x0 - half_w;
        let by0 = y0 - half_w;
        let bx1 = x1 + half_w;
        let by1 = y1 + half_w;
        for y in c.y..c.bottom() {
            let py = y as f32 + 0.5;
            let row = y as usize * stride;
            let in_vert_band = py < y0 + radius + 3.0 || py > y1 - radius - 3.0;
            for x in c.x..c.right() {
                let px = x as f32 + 0.5;
                if !in_vert_band && px > x0 + 3.0 && px < x1 - 3.0 {
                    continue;
                }
                let d_outer = rounded_rect_sdf(px, py, bx0, by0, bx1, by1, radius);
                let dist_center = (d_outer + half_w).abs();
                let cov = (half_w + 0.5 - dist_center).clamp(0.0, 1.0);
                if cov > 0.004 {
                    let off = row + x as usize * 4;
                    blend_bgra_px(&mut dst[off..off + 4], ACCENT_RGB, cov);
                }
            }
        }
    }

    if show_handles && rw >= 16.0 * scale && rh >= 16.0 * scale {
        let handle_r = 4.0 * scale;
        let ring_w = (1.8 * scale).max(1.2);
        let outer_r = handle_r + ring_w * 0.5;
        let inner_fill_r = (handle_r - ring_w * 0.5).max(0.5);
        let pad = outer_r.ceil() as i32 + 1;
        let pts = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
        for &(hx, hy) in &pts {
            let hbox = PhysicalRect::from_ltrb(
                (hx.floor() as i32 - pad).max(0),
                (hy.floor() as i32 - pad).max(0),
                (hx.ceil() as i32 + pad).min(buf_w as i32),
                (hy.ceil() as i32 + pad).min(buf_h as i32),
            );
            if let Some(c) = hbox.intersect(&clip) {
                for y in c.y..c.bottom() {
                    let dy = (y as f32 + 0.5) - hy;
                    let row = y as usize * stride;
                    for x in c.x..c.right() {
                        let dx = (x as f32 + 0.5) - hx;
                        let dist = (dx * dx + dy * dy).sqrt();
                        let ring_cov = (outer_r + 0.5 - dist).clamp(0.0, 1.0);
                        if ring_cov > 0.004 {
                            let off = row + x as usize * 4;
                            blend_bgra_px(&mut dst[off..off + 4], ACCENT_RGB, ring_cov);
                            if dist < inner_fill_r + 0.5 {
                                let fill_a = (inner_fill_r + 0.5 - dist).clamp(0.0, 1.0);
                                blend_bgra_px(&mut dst[off..off + 4], (255, 255, 255), fill_a);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Replicate LumineCapture's `size_label::place`:
/// prefer below-left, flip above-left near bottom, tuck inside bottom-left on fullscreen.
pub fn place_size_label(
    sel: PhysicalRect,
    screen_w: i32,
    screen_h: i32,
    pill_w: i32,
    pill_h: i32,
    gap: i32,
) -> PhysicalRect {
    let margin = 4;
    let below_y = sel.bottom() + gap;
    let above_y = sel.y - gap - pill_h;
    let (cx, y) = if below_y + pill_h + margin <= screen_h {
        (sel.x, below_y)
    } else if sel.y >= gap + pill_h + margin {
        (sel.x, above_y)
    } else {
        (sel.x + gap, sel.bottom() - gap - pill_h)
    };
    let max_x = (screen_w - pill_w - margin).max(margin);
    let max_y = (screen_h - pill_h - margin).max(margin);
    let x = cx.clamp(margin, max_x);
    let y = y.clamp(margin, max_y);
    PhysicalRect::from_ltrb(x, y, x + pill_w, y + pill_h)
}

/// Linearly blend a rendered region in `dst` back toward `bg_snapshot` by `opacity` (0..=1).
/// Allows GDI ClearType text drawn into `dst` to fade in smoothly with its SDF capsule.
pub fn blend_rect_opacity_bgra(
    dst: &mut [u8],
    bg_snapshot: &[u8],
    buf_w: u32,
    buf_h: u32,
    rect: PhysicalRect,
    opacity: f32,
) {
    let a = opacity.clamp(0.0, 1.0);
    if a >= 0.998 {
        return;
    }
    let full = PhysicalRect::from_ltrb(0, 0, buf_w as i32, buf_h as i32);
    let clipped = match rect.intersect(&full) {
        Some(r) => r,
        None => return,
    };
    let stride = buf_w as usize * 4;
    if a <= 0.002 {
        let len = clipped.width as usize * 4;
        for y in clipped.y as usize..clipped.bottom() as usize {
            let off = y * stride + clipped.x as usize * 4;
            dst[off..off + len].copy_from_slice(&bg_snapshot[off..off + len]);
        }
        return;
    }
    let inv = 1.0 - a;
    for y in clipped.y as usize..clipped.bottom() as usize {
        let row = y * stride;
        for x in clipped.x as usize..clipped.right() as usize {
            let off = row + x * 4;
            dst[off] = (dst[off] as f32 * a + bg_snapshot[off] as f32 * inv).round() as u8;
            dst[off + 1] =
                (dst[off + 1] as f32 * a + bg_snapshot[off + 1] as f32 * inv).round() as u8;
            dst[off + 2] =
                (dst[off + 2] as f32 * a + bg_snapshot[off + 2] as f32 * inv).round() as u8;
            dst[off + 3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_anim_converges_cleanly() {
        let mut anim = ToolbarAnimState::default();
        anim.start_emergence(200.0, 300.0, -14.0);
        assert!(anim.is_animating());
        for _ in 0..24 {
            anim.step(0.016);
        }
        assert!(!anim.is_animating());
        assert_eq!(anim.opacity, 1.0);
        assert_eq!(anim.render_y, 300.0);
    }

    #[test]
    fn size_label_placement_flips_cleanly() {
        let normal = place_size_label(PhysicalRect::from_ltrb(100, 100, 400, 300), 800, 600, 80, 26, 6);
        assert_eq!((normal.x, normal.y), (100, 306));

        let bottom = place_size_label(PhysicalRect::from_ltrb(100, 300, 400, 595), 800, 600, 80, 26, 6);
        assert_eq!((bottom.x, bottom.y), (100, 268));

        let full = place_size_label(PhysicalRect::from_ltrb(0, 0, 800, 600), 800, 600, 80, 26, 6);
        assert_eq!((full.x, full.y), (6, 568));
    }

    #[test]
    fn sdf_capsule_and_opacity_blend_stay_in_bounds() {
        let mut buf = vec![0u8; 100 * 60 * 4];
        let snap = buf.clone();
        let rc = PhysicalRect::from_ltrb(10, 10, 90, 46);
        draw_sdf_shadow_rect_bgra(&mut buf, 100, 60, rc, 18.0, 3.0, 10.0, 0.14);
        draw_sdf_capsule_bgra(&mut buf, 100, 60, rc, 18.0, FLOAT_BG_RGB, 0.97, Some((FLOAT_BORDER_RGB, 0.09)));
        assert!(buf[(28 * 100 + 50) * 4 + 2] > 240);
        blend_rect_opacity_bgra(&mut buf, &snap, 100, 60, rc, 0.5);
        let mid = buf[(28 * 100 + 50) * 4 + 2];
        assert!(mid > 110 && mid < 140);
    }
}
