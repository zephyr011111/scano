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

const BORDER_COLOR: u32 = 0x0025_63EB;
const BORDER_W: u32 = 2;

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
            let (dr, dg, db) = ((r * 133) >> 8, (g * 133) >> 8, (b * 133) >> 8);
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
                let (dr, dg, db) = ((r * 133) >> 8, (g * 133) >> 8, (b * 133) >> 8);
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

fn stroke_rect(dst: &mut [u32], stride: u32, h: u32, r: BoxRect, clip: BoxRect) {
    let s = stride as usize;
    let paint = |dst: &mut [u32], bx0: u32, by0: u32, bx1: u32, by1: u32| {
        let band = BoxRect {
            x0: bx0.min(stride),
            y0: by0.min(h),
            x1: bx1.min(stride),
            y1: by1.min(h),
        };
        if let Some(c) = band.intersect(clip) {
            for y in c.y0 as usize..c.y1 as usize {
                dst[y * s + c.x0 as usize..y * s + c.x1 as usize].fill(BORDER_COLOR);
            }
        }
    };
    let x0 = r.x0.saturating_sub(BORDER_W);
    let y0 = r.y0.saturating_sub(BORDER_W);
    let x1 = (r.x1 + BORDER_W).min(stride);
    let y1 = (r.y1 + BORDER_W).min(h);
    paint(dst, x0, y0, x1, r.y0);
    paint(dst, x0, r.y1, x1, y1);
    paint(dst, x0, r.y0, r.x0, r.y1);
    paint(dst, r.x1, r.y0, x1, r.y1);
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
    shown: bool,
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
        let age = buf.age();
        let full = self.needs_full || age == 0 || age > 2;
        if full {
            buf.copy_from_slice(&self.dim);
            if let Some(r) = curr {
                let whole = BoxRect {
                    x0: 0,
                    y0: 0,
                    x1: self.win_w,
                    y1: self.win_h,
                };
                blit_rect(&mut buf, &self.orig, self.win_w, r);
                stroke_rect(&mut buf, self.win_w, self.win_h, r, whole);
            }
            self.needs_full = false;
            self.history = [curr, self.history[0]];
            let _ = buf.present();
            if !self.shown && let Some(window) = &self.window {
                window.set_visible(true);
                self.shown = true;
            }
            return;
        }
        let mut dirty = curr;
        for past in self.history.iter().take(age as usize).flatten().copied() {
            dirty = Some(dirty.map_or(past, |d| d.union(past)));
        }
        let Some(dirty) = dirty.map(|d| d.expand(BORDER_W + 2, self.win_w, self.win_h)) else {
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
            stroke_rect(&mut buf, self.win_w, self.win_h, r, dirty);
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
        #[cfg(windows)]
        {
            // Keep hidden until the first dimmed frame is presented to avoid
            // Win32 flashing an unpainted white rectangle before the overlay draws.
            attrs = attrs.with_visible(false);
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
        #[cfg(windows)]
        {
            self.paint();
            if !self.shown {
                win.request_redraw();
            }
        }
        #[cfg(not(windows))]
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
        shown: !cfg!(windows),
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
