//! Zero-flicker native Win32 region selector (`CreateDIBSection` + dirty-rect `BitBlt`,
//! `DWMWA_TRANSITIONS_FORCEDISABLED`, optional 90ms ease-out layered fade-in, and
//! `ShowWindow(SW_HIDE)` -> `DestroyWindow` on close).
//!
//! Runs on a dedicated Win32 message-loop thread so there is zero subprocess spawn,
//! zero temp-file I/O, and zero `wgpu` swapchain delay. Window creation and DIB
//! patterns follow `just4pepsi/RustPin` (MIT).

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
use std::sync::{mpsc, Once};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EndPaint,
    InvalidateRect, SelectObject, UpdateWindow, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, GetWindowLongW, KillTimer, LoadCursorW, PostMessageW, PostQuitMessage,
    RegisterClassW, SetCursor, SetForegroundWindow, SetLayeredWindowAttributes, SetTimer,
    SetWindowLongPtrW, SetWindowLongW, ShowWindow, TranslateMessage, CS_DBLCLKS, GWLP_USERDATA,
    GWL_EXSTYLE, IDC_ARROW, IDC_CROSS, LWA_ALPHA, MSG, SW_HIDE, SW_SHOW, WM_APP, WM_DESTROY,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP,
    WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::color::dim_bgra;
use crate::geometry::PhysicalRect;

const CLASS_NAME: PCWSTR = w!("Scano.Win32Selector");
const WM_SCANO_CLOSE: u32 = WM_APP + 1;
const FADE_TIMER_ID: usize = 1;
const FADE_STEPS: u8 = 6;
const FADE_INTERVAL_MS: u32 = 15;
const BORDER_W: i32 = 2;
/// Selection border color in BGRA (`#2563EB`).
const BORDER_BGRA: [u8; 4] = [0xEB, 0x63, 0x25, 0xFF];

static REGISTER_ONCE: Once = Once::new();

/// Dropping this handle closes the frozen Win32 selector window cleanly without animation.
pub struct SelectorHold {
    _tx: Option<mpsc::Sender<()>>,
}

struct BackBuffer {
    mem_dc: HDC,
    bitmap: HBITMAP,
    prev: HGDIOBJ,
    bits: *mut u8,
    byte_len: usize,
}

impl BackBuffer {
    fn new(width: u32, height: u32) -> Result<Self, String> {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mem_dc = CreateCompatibleDC(HDC::default());
            if mem_dc.is_invalid() {
                return Err("CreateCompatibleDC failed".to_string());
            }
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| {
                    let _ = DeleteDC(mem_dc);
                    format!("CreateDIBSection failed: {e}")
                })?;
            let prev = SelectObject(mem_dc, bitmap);
            Ok(Self {
                mem_dc,
                bitmap,
                prev,
                bits: bits as *mut u8,
                byte_len: (width as usize) * (height as usize) * 4,
            })
        }
    }

    fn pixels_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.byte_len) }
    }
}

impl Drop for BackBuffer {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem_dc, self.prev);
            let _ = DeleteObject(self.bitmap);
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

struct SelectorState {
    orig: Vec<u8>,
    dim: Vec<u8>,
    buf: BackBuffer,
    width: u32,
    height: u32,
    anchor: Option<(i32, i32)>,
    current: Option<(i32, i32)>,
    prev_rect: Option<PhysicalRect>,
    frozen: bool,
    fade_step: u8,
    layered: bool,
    result_tx: Option<mpsc::Sender<Option<[u32; 4]>>>,
    release_rx: Option<mpsc::Receiver<()>>,
}

impl SelectorState {
    fn current_rect(&self) -> Option<PhysicalRect> {
        let (a, b) = (self.anchor?, self.current?);
        let x0 = a.0.min(b.0).clamp(0, self.width as i32);
        let y0 = a.1.min(b.1).clamp(0, self.height as i32);
        let x1 = a.0.max(b.0).clamp(0, self.width as i32);
        let y1 = a.1.max(b.1).clamp(0, self.height as i32);
        if x1 > x0 && y1 > y0 {
            Some(PhysicalRect::from_ltrb(x0, y0, x1, y1))
        } else {
            None
        }
    }

    fn update_dirty(&mut self, hwnd: HWND) {
        let curr = self.current_rect();
        let dirty = match (self.prev_rect, curr) {
            (None, None) => return,
            (Some(p), None) => p,
            (None, Some(c)) => c,
            (Some(p), Some(c)) => p.union(&c),
        }
        .expand_clamped(BORDER_W + 2, self.width, self.height);

        let stride = self.width as usize * 4;
        let dst = self.buf.pixels_mut();
        blit_bgra(dst, &self.dim, stride, dirty);
        if let Some(r) = curr {
            if let Some(inter) = r.intersect(&dirty) {
                blit_bgra(dst, &self.orig, stride, inter);
            }
            stroke_bgra(dst, stride, self.height as i32, self.width as i32, r, dirty);
        }
        self.prev_rect = curr;

        let rc = RECT {
            left: dirty.x,
            top: dirty.y,
            right: dirty.right(),
            bottom: dirty.bottom(),
        };
        unsafe {
            let _ = InvalidateRect(hwnd, Some(&rc), false);
            let _ = UpdateWindow(hwnd);
        }
    }

    fn finish_fade(&mut self, hwnd: HWND) {
        if self.layered {
            self.layered = false;
            unsafe {
                let _ = KillTimer(hwnd, FADE_TIMER_ID);
                let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
                SetWindowLongW(hwnd, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as i32));
                let _ = InvalidateRect(hwnd, None, false);
            }
        }
    }

    fn emit_cancel(&mut self, hwnd: HWND) {
        if let Some(tx) = self.result_tx.take() {
            let _ = tx.send(None);
        }
        hide_and_destroy(hwnd);
    }

    fn emit_selection(&mut self, hwnd: HWND, rect: [u32; 4]) {
        self.frozen = true;
        self.finish_fade(hwnd);
        if let Some(tx) = self.result_tx.take() {
            let _ = tx.send(Some(rect));
        }
        if let Some(rx) = self.release_rx.take() {
            let raw_hwnd = hwnd.0 as usize;
            std::thread::spawn(move || {
                let _ = rx.recv();
                let target = HWND(raw_hwnd as *mut c_void);
                unsafe {
                    let _ = PostMessageW(target, WM_SCANO_CLOSE, WPARAM(0), LPARAM(0));
                }
            });
        } else {
            hide_and_destroy(hwnd);
        }
    }
}

fn blit_bgra(dst: &mut [u8], src: &[u8], stride: usize, r: PhysicalRect) {
    let x0 = r.x as usize * 4;
    let len = r.width as usize * 4;
    for y in r.y as usize..r.bottom() as usize {
        let off = y * stride + x0;
        dst[off..off + len].copy_from_slice(&src[off..off + len]);
    }
}

fn stroke_bgra(
    dst: &mut [u8],
    stride: usize,
    max_h: i32,
    max_w: i32,
    r: PhysicalRect,
    clip: PhysicalRect,
) {
    let mut fill = |x0: i32, y0: i32, x1: i32, y1: i32| {
        let band = PhysicalRect::from_ltrb(
            x0.clamp(0, max_w),
            y0.clamp(0, max_h),
            x1.clamp(0, max_w),
            y1.clamp(0, max_h),
        );
        if let Some(c) = band.intersect(&clip) {
            for y in c.y as usize..c.bottom() as usize {
                let row = y * stride;
                for x in c.x as usize..c.right() as usize {
                    let off = row + x * 4;
                    dst[off..off + 4].copy_from_slice(&BORDER_BGRA);
                }
            }
        }
    };
    let x0 = r.x - BORDER_W;
    let y0 = r.y - BORDER_W;
    let x1 = r.right() + BORDER_W;
    let y1 = r.bottom() + BORDER_W;
    fill(x0, y0, x1, r.y);
    fill(x0, r.bottom(), x1, y1);
    fill(x0, r.y, r.x, r.bottom());
    fill(r.right(), r.y, x1, r.bottom());
}

fn hide_and_destroy(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
        let _ = DestroyWindow(hwnd);
    }
}

fn cursor_xy(lparam: LPARAM) -> (i32, i32) {
    (
        (lparam.0 & 0xFFFF) as i16 as i32,
        ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
    )
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SelectorState;
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    if msg == WM_SCANO_CLOSE {
        hide_and_destroy(hwnd);
        return LRESULT(0);
    }
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return LRESULT(0);
    }
    let Some(state) = ptr.as_mut() else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };

    match msg {
        WM_SETCURSOR => {
            let cursor = if state.frozen { IDC_ARROW } else { IDC_CROSS };
            if let Ok(h) = LoadCursorW(None, cursor) {
                SetCursor(h);
            }
            LRESULT(1)
        }
        WM_TIMER if wparam.0 == FADE_TIMER_ID => {
            state.fade_step = state.fade_step.saturating_add(1);
            if state.fade_step >= FADE_STEPS {
                state.finish_fade(hwnd);
            } else {
                let t = state.fade_step as f32 / FADE_STEPS as f32;
                let eased = 1.0 - (1.0 - t) * (1.0 - t);
                let alpha = (eased * 255.0).round().clamp(1.0, 254.0) as u8;
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let r = ps.rcPaint;
            let w = (r.right - r.left).max(0);
            let h = (r.bottom - r.top).max(0);
            if w > 0 && h > 0 {
                let _ = BitBlt(
                    hdc,
                    r.left,
                    r.top,
                    w,
                    h,
                    state.buf.mem_dc,
                    r.left,
                    r.top,
                    SRCCOPY,
                );
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_LBUTTONDOWN if !state.frozen => {
            state.finish_fade(hwnd);
            let pt = cursor_xy(lparam);
            state.anchor = Some(pt);
            state.current = Some(pt);
            SetCapture(hwnd);
            state.update_dirty(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE if !state.frozen && state.anchor.is_some() => {
            let pt = cursor_xy(lparam);
            if state.current != Some(pt) {
                state.current = Some(pt);
                state.update_dirty(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP if !state.frozen => {
            let _ = ReleaseCapture();
            state.current = Some(cursor_xy(lparam));
            let rect = state.current_rect();
            if let Some(r) = rect.filter(|r| r.width >= 4 && r.height >= 4) {
                state.update_dirty(hwnd);
                state.emit_selection(hwnd, [r.x as u32, r.y as u32, r.width, r.height]);
            } else {
                state.anchor = None;
                state.current = None;
                state.update_dirty(hwnd);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            state.emit_cancel(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            state.emit_cancel(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Show the native Win32 selector for `bgra` covering `bounds`.
///
/// Blocks the calling thread only until the user finishes or cancels the selection.
/// When `Some(rect)` is returned, the selector stays frozen on screen until the
/// returned [`SelectorHold`] is dropped (so the caller can open its translated
/// overlay seamlessly with zero flash).
pub fn select_region(
    bgra: Vec<u8>,
    bounds: PhysicalRect,
) -> Result<(Option<[u32; 4]>, SelectorHold), String> {
    let expected = (bounds.width as usize)
        .checked_mul(bounds.height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "selector dimensions overflow".to_string())?;
    if bgra.len() != expected {
        return Err("selector BGRA buffer length mismatch".to_string());
    }

    let (result_tx, result_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();

    std::thread::Builder::new()
        .name("scano-win-selector".to_string())
        .spawn(move || {
            if run_selector_thread(bgra, bounds, result_tx.clone(), release_rx).is_err() {
                let _ = result_tx.send(None);
            }
        })
        .map_err(|e| format!("spawn selector thread: {e}"))?;

    let region = result_rx.recv().unwrap_or(None);
    let hold = if region.is_some() {
        SelectorHold {
            _tx: Some(release_tx),
        }
    } else {
        SelectorHold { _tx: None }
    };
    Ok((region, hold))
}

fn run_selector_thread(
    orig: Vec<u8>,
    bounds: PhysicalRect,
    result_tx: mpsc::Sender<Option<[u32; 4]>>,
    release_rx: mpsc::Receiver<()>,
) -> Result<(), String> {
    let hinstance =
        unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW: {e}"))?;

    REGISTER_ONCE.call_once(|| unsafe {
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    });

    let dim = dim_bgra(&orig);
    let mut buf = BackBuffer::new(bounds.width, bounds.height)?;
    buf.pixels_mut().copy_from_slice(&dim);

    let mut state = Box::new(SelectorState {
        orig,
        dim,
        buf,
        width: bounds.width,
        height: bounds.height,
        anchor: None,
        current: None,
        prev_rect: None,
        frozen: false,
        fade_step: 0,
        layered: true,
        result_tx: Some(result_tx),
        release_rx: Some(release_rx),
    });

    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            CLASS_NAME,
            w!("Scano Selector"),
            WS_POPUP,
            bounds.x,
            bounds.y,
            bounds.width as i32,
            bounds.height as i32,
            None,
            None,
            hinstance,
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW: {e}"))?;

    let state_ptr = &mut *state as *mut SelectorState as isize;
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr);
        let disable = BOOL(1);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            &disable as *const BOOL as *const c_void,
            size_of::<BOOL>() as u32,
        );
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);
        let _ = UpdateWindow(hwnd);
        if SetTimer(hwnd, FADE_TIMER_ID, FADE_INTERVAL_MS, None) == 0 {
            state.finish_fade(hwnd);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
    Ok(())
}
