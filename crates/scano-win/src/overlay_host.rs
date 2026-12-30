//! Unified single-HWND native Win32 screenshot selector + translation overlay host.
//!
//! Keeps region selection, loading feedback, in-place translated image display,
//! original comparison, engine switching, and toolbar actions inside ONE Win32
//! `CreateDIBSection` + `BitBlt` window so releasing the mouse after selection
//! never creates or swaps an HWND or DX12 swapchain.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc, Arc, Once,
};
use std::time::Instant;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmFlush, DwmSetWindowAttribute, DWMWA_CLOAK, DWMWA_TRANSITIONS_FORCEDISABLED,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject,
    DrawTextW, EndPaint, InvalidateRect, SelectObject, SetBkMode, SetTextColor, UpdateWindow,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DIB_RGB_COLORS, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FF_SWISS,
    FW_BOLD, FW_NORMAL, HBITMAP, HDC, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_RETURN,
    VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetMessageW, GetWindowLongPtrW, KillTimer, LoadCursorW, PostMessageW,
    PostQuitMessage, RegisterClassW, SetCursor, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    ShowWindow, TrackPopupMenuEx, TranslateMessage, CS_DBLCLKS, GWLP_USERDATA, IDC_ARROW,
    IDC_CROSS, IDC_HAND, MF_CHECKED, MF_STRING, MSG, SW_HIDE, SW_SHOW, TPM_LEFTALIGN,
    TPM_RETURNCMD, TPM_TOPALIGN, WM_APP, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WNDCLASSW,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::color::dim_bgra;
use crate::geometry::PhysicalRect;
use crate::ui_paint::{
    draw_sdf_capsule_bgra, draw_sdf_shadow_rect_bgra, paint_lumine_selection_bgra,
    place_size_label, ToolbarAnimState, ACCENT_SOFT_RGB, DANGER_SOFT_RGB, FLOAT_BG_RGB,
    FLOAT_BORDER_RGB, FLOAT_DIVIDER_RGB, FLOAT_HOVER_RGB,
};

const CLASS_NAME: PCWSTR = w!("Scano.Win32OverlayHost");
const WM_SCANO_CMD: u32 = WM_APP + 2;
const ANIM_TIMER_ID: usize = 1;
const ANIM_INTERVAL_MS: u32 = 10;

static REGISTER_ONCE: Once = Once::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayAction {
    ToggleCompare,
    Pin,
    ToPopup,
    SwitchEngine,
    SelectEngine(usize),
    SwitchTargetLang,
    SelectTargetLang(usize),
    CopyText,
    CopySource,
    CopyImage,
    Save,
    Close,
}

#[derive(Debug, Clone)]
pub enum OverlayEvent {
    Selected { region: [u32; 4] },
    Action(OverlayAction),
    Closed,
}

#[derive(Debug, Clone)]
pub enum OverlayCommand {
    SetLoading(String),
    SetRendered {
        bgra: Vec<u8>,
        width: u32,
        height: u32,
        engine_label: String,
        engines: Vec<(String, bool)>,
        target_label: String,
        target_langs: Vec<(String, bool)>,
    },
    SetError(String),
    SetStatus(String),
    Close,
}

/// Owning handle to the single-HWND Win32 screenshot + translation overlay.
/// Dropping this handle closes the native overlay cleanly without animation.
pub struct WinOverlayHost {
    cmd_tx: mpsc::Sender<OverlayCommand>,
    hwnd_raw: Arc<AtomicUsize>,
}

impl WinOverlayHost {
    pub fn send(&self, cmd: OverlayCommand) {
        let _ = self.cmd_tx.send(cmd);
        let raw = self.hwnd_raw.load(Ordering::Acquire);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(HWND(raw as *mut c_void), WM_SCANO_CMD, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn close(&self) {
        self.send(OverlayCommand::Close);
    }
}

impl Drop for WinOverlayHost {
    fn drop(&mut self) {
        self.close();
    }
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

#[derive(Clone)]
struct ToolButton {
    rect: PhysicalRect,
    label: String,
    action: OverlayAction,
    active: bool,
}

#[derive(Clone, Copy, Debug)]
struct PinHotkey {
    vk: u16,
    ctrl: bool,
    alt: bool,
    shift: bool,
}

impl PinHotkey {
    fn parse(spec: &str) -> Option<Self> {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return None;
        }
        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut key_tok: Option<String> = None;
        for part in trimmed.split('+').map(str::trim).filter(|s| !s.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => ctrl = true,
                "alt" => alt = true,
                "shift" => shift = true,
                other => key_tok = Some(other.to_owned()),
            }
        }
        let key = key_tok?;
        let vk = match key.as_str() {
            "enter" | "return" => VK_RETURN.0,
            "space" => VK_SPACE.0,
            s if s.len() == 1 => {
                let b = s.as_bytes()[0].to_ascii_uppercase();
                if b.is_ascii_alphanumeric() {
                    b as u16
                } else {
                    return None;
                }
            }
            s if s.starts_with('f') => {
                let n: u16 = s[1..].parse().ok()?;
                if (1..=12).contains(&n) {
                    0x70 + (n - 1)
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        Some(Self { vk, ctrl, alt, shift })
    }

    fn matches(&self, vk: u16) -> bool {
        if self.vk != vk {
            return false;
        }
        unsafe {
            let down = |k: u16| (GetKeyState(k as i32) as u16 & 0x8000) != 0;
            down(VK_CONTROL.0) == self.ctrl
                && down(VK_MENU.0) == self.alt
                && down(VK_SHIFT.0) == self.shift
        }
    }
}

enum Stage {
    Selecting,
    Loading(String),
    Ready {
        translated_bgra: Vec<u8>,
        width: u32,
        height: u32,
        show_original: bool,
        engine_label: String,
        engines: Vec<(String, bool)>,
        target_label: String,
        target_langs: Vec<(String, bool)>,
        status: Option<String>,
    },
    Error(String),
}

struct HostState {
    orig: Vec<u8>,
    dim: Vec<u8>,
    buf: BackBuffer,
    origin_x: i32,
    origin_y: i32,
    width: u32,
    height: u32,
    scale: f32,
    loading_label: String,
    pin_hotkey: Option<PinHotkey>,
    to_popup_hotkey: Option<PinHotkey>,
    anchor: Option<(i32, i32)>,
    current: Option<(i32, i32)>,
    prev_rect: Option<PhysicalRect>,
    prev_label: Option<PhysicalRect>,
    selected_rect: Option<PhysicalRect>,
    stage: Stage,
    buttons: Vec<ToolButton>,
    separators: Vec<i32>,
    hovered_btn: Option<usize>,
    bar_rect: Option<PhysicalRect>,
    bar_anim: ToolbarAnimState,
    anim_last_tick: Option<Instant>,
    anim_timer_active: bool,
    bar_below: bool,
    font_regular: HFONT,
    font_bold: HFONT,
    event_tx: mpsc::Sender<OverlayEvent>,
    cmd_rx: mpsc::Receiver<OverlayCommand>,
    closed_emitted: bool,
}

impl Drop for HostState {
    fn drop(&mut self) {
        unsafe {
            if !self.font_regular.is_invalid() {
                let _ = DeleteObject(self.font_regular);
            }
            if !self.font_bold.is_invalid() {
                let _ = DeleteObject(self.font_bold);
            }
        }
    }
}

fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}

fn create_ui_font(px: i32, bold: bool) -> HFONT {
    unsafe {
        CreateFontW(
            -px,
            0,
            0,
            0,
            if bold { FW_BOLD.0 as i32 } else { FW_NORMAL.0 as i32 },
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
            w!("Microsoft YaHei UI"),
        )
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

fn blit_region_bgra(
    dst: &mut [u8],
    dst_stride: usize,
    dst_w: i32,
    dst_h: i32,
    dest_rect: PhysicalRect,
    src: &[u8],
    src_w: u32,
    src_h: u32,
) {
    let copy_w = dest_rect.width.min(src_w) as i32;
    let copy_h = dest_rect.height.min(src_h) as i32;
    let src_stride = src_w as usize * 4;
    for dy in 0..copy_h {
        let ty = dest_rect.y + dy;
        if ty < 0 || ty >= dst_h {
            continue;
        }
        let max_dx = (dst_w - dest_rect.x).min(copy_w).max(0) as usize;
        if max_dx == 0 {
            continue;
        }
        let dst_off = ty as usize * dst_stride + dest_rect.x.max(0) as usize * 4;
        let src_off = dy as usize * src_stride;
        dst[dst_off..dst_off + max_dx * 4].copy_from_slice(&src[src_off..src_off + max_dx * 4]);
    }
}

fn draw_centered_text(hdc: HDC, font: HFONT, r: PhysicalRect, text: &str, color: COLORREF) {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let mut rc = RECT {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    };
    unsafe {
        let old_f = SelectObject(hdc, font);
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, color);
        let _ = DrawTextW(
            hdc,
            &mut wide,
            &mut rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(hdc, old_f);
    }
}

fn copy_region_snapshot(src: &[u8], buf_w: u32, buf_h: u32, rect: PhysicalRect) -> (PhysicalRect, Vec<u8>) {
    let full = PhysicalRect::from_ltrb(0, 0, buf_w as i32, buf_h as i32);
    let r = rect.intersect(&full).unwrap_or(full);
    let stride = buf_w as usize * 4;
    let row_bytes = r.width as usize * 4;
    let mut out = vec![0u8; row_bytes * r.height as usize];
    for dy in 0..r.height as usize {
        let s_off = (r.y as usize + dy) * stride + r.x as usize * 4;
        let d_off = dy * row_bytes;
        out[d_off..d_off + row_bytes].copy_from_slice(&src[s_off..s_off + row_bytes]);
    }
    (r, out)
}

fn blend_snapshot_opacity(
    dst: &mut [u8],
    snap_rect: PhysicalRect,
    snap: &[u8],
    buf_w: u32,
    buf_h: u32,
    opacity: f32,
) {
    let a = opacity.clamp(0.0, 1.0);
    if a >= 0.998 {
        return;
    }
    let _ = buf_h;
    let stride = buf_w as usize * 4;
    let snap_stride = snap_rect.width as usize * 4;
    if a <= 0.002 {
        for dy in 0..snap_rect.height as usize {
            let d_off = (snap_rect.y as usize + dy) * stride + snap_rect.x as usize * 4;
            let s_off = dy * snap_stride;
            dst[d_off..d_off + snap_stride].copy_from_slice(&snap[s_off..s_off + snap_stride]);
        }
        return;
    }
    let inv = 1.0 - a;
    for dy in 0..snap_rect.height as usize {
        let d_row = (snap_rect.y as usize + dy) * stride + snap_rect.x as usize * 4;
        let s_row = dy * snap_stride;
        for dx in 0..snap_rect.width as usize {
            let d = d_row + dx * 4;
            let s = s_row + dx * 4;
            dst[d] = (dst[d] as f32 * a + snap[s] as f32 * inv).round() as u8;
            dst[d + 1] = (dst[d + 1] as f32 * a + snap[s + 1] as f32 * inv).round() as u8;
            dst[d + 2] = (dst[d + 2] as f32 * a + snap[s + 2] as f32 * inv).round() as u8;
            dst[d + 3] = 255;
        }
    }
}

impl HostState {
    fn sp(&self, logical: f32) -> i32 {
        (logical * self.scale).round().max(1.0) as i32
    }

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

    fn update_selection_dirty(&mut self, hwnd: HWND) {
        let curr = self.current_rect();
        let curr_label = if self.anchor.is_some() {
            curr.map(|r| {
                let text = format!("{} × {}", r.width, r.height);
                let pill_w = self.sp((text.chars().count() as f32 * 7.6 + 18.0).max(72.0));
                let pill_h = self.sp(26.0);
                let gap = self.sp(6.0);
                (
                    place_size_label(r, self.width as i32, self.height as i32, pill_w, pill_h, gap),
                    text,
                )
            })
        } else {
            None
        };

        let pad = self.sp(18.0);
        let mut dirty: Option<PhysicalRect> = None;
        let mut merge = |r: PhysicalRect| {
            let expanded = r.expand_clamped(pad, self.width, self.height);
            dirty = Some(match dirty {
                Some(d) => d.union(&expanded),
                None => expanded,
            });
        };
        if let Some(p) = self.prev_rect {
            merge(p);
        }
        if let Some(c) = curr {
            merge(c);
        }
        if let Some(pl) = self.prev_label {
            merge(pl);
        }
        if let Some((cl, _)) = curr_label.as_ref() {
            merge(*cl);
        }

        if let Some(d) = dirty {
            let stride = self.width as usize * 4;
            {
                let dst = self.buf.pixels_mut();
                blit_bgra(dst, &self.dim, stride, d);
                if let Some(r) = curr {
                    if let Some(inter) = r.intersect(&d) {
                        blit_bgra(dst, &self.orig, stride, inter);
                    }
                    paint_lumine_selection_bgra(
                        dst,
                        &self.dim,
                        self.width,
                        self.height,
                        r,
                        d,
                        self.scale,
                        true,
                    );
                }
                if let Some((pill, _)) = curr_label.as_ref() {
                    let r = (8.0 * self.scale).min(pill.height as f32 * 0.5);
                    draw_sdf_shadow_rect_bgra(
                        dst,
                        self.width,
                        self.height,
                        *pill,
                        r,
                        2.0 * self.scale,
                        6.0 * self.scale,
                        0.14,
                    );
                    draw_sdf_capsule_bgra(
                        dst,
                        self.width,
                        self.height,
                        *pill,
                        r,
                        FLOAT_BG_RGB,
                        0.96,
                        Some((FLOAT_BORDER_RGB, 0.10)),
                    );
                }
            }
            if let Some((pill, ref text)) = curr_label {
                draw_centered_text(self.buf.mem_dc, self.font_regular, pill, text, rgb(0x1F, 0x23, 0x29));
            }
            self.prev_rect = curr;
            self.prev_label = curr_label.as_ref().map(|(r, _)| *r);
            self.present_dirty(hwnd, d);
        } else {
            self.prev_rect = curr;
            self.prev_label = None;
        }
    }

    fn present_dirty(&self, hwnd: HWND, dirty: PhysicalRect) {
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

    fn ensure_anim_timer(&mut self, hwnd: HWND) {
        let need = self.bar_anim.is_animating();
        if need && !self.anim_timer_active {
            self.anim_last_tick = Some(Instant::now());
            unsafe {
                SetTimer(hwnd, ANIM_TIMER_ID, ANIM_INTERVAL_MS, None);
            }
            self.anim_timer_active = true;
        } else if !need && self.anim_timer_active {
            unsafe {
                let _ = KillTimer(hwnd, ANIM_TIMER_ID);
            }
            self.anim_timer_active = false;
            self.anim_last_tick = None;
        }
    }

    fn trigger_bar_anim(&mut self, hwnd: HWND, initial: bool) {
        if let Some(bar) = self.bar_rect {
            let offset = if self.bar_below {
                -self.sp(if initial { 14.0 } else { 6.0 }) as f32
            } else {
                self.sp(if initial { 14.0 } else { 6.0 }) as f32
            };
            if initial {
                self.bar_anim
                    .start_emergence(bar.x as f32, bar.y as f32, offset);
            } else {
                self.bar_anim
                    .retarget_glide(bar.x as f32, bar.y as f32, 0.38, offset);
            }
            self.ensure_anim_timer(hwnd);
        }
    }

    fn place_bar_rect(&mut self, sel: PhysicalRect, total_w: i32, bar_h: i32) -> (i32, i32) {
        let margin = self.sp(8.0);
        let sel_cx = sel.x + sel.width as i32 / 2;
        let x = (sel_cx - total_w / 2)
            .clamp(margin, (self.width as i32 - total_w - margin).max(margin));
        let (y, below) = if sel.bottom() + bar_h + margin <= self.height as i32 {
            (sel.bottom() + margin, true)
        } else if sel.y >= bar_h + margin {
            (sel.y - bar_h - margin, false)
        } else {
            (
                (sel.bottom() - bar_h - self.sp(12.0))
                    .clamp(margin, (self.height as i32 - bar_h - margin).max(margin)),
                false,
            )
        };
        self.bar_below = below;
        (x, y)
    }

    fn recompute_bar(&mut self, sel: PhysicalRect) {
        self.buttons.clear();
        self.separators.clear();
        self.bar_rect = None;
        let pad_x = self.sp(8.0);
        let pad_y = self.sp(5.0);
        let gap = self.sp(4.0);
        let sep_w = self.sp(9.0);
        let btn_h = self.sp(28.0);
        let bar_h = btn_h + pad_y * 2;

        match &self.stage {
            Stage::Selecting => {}
            Stage::Loading(msg) => {
                let w = self
                    .sp((msg.chars().count().max(4) as f32) * 14.0 + 36.0)
                    .min(self.width as i32 - self.sp(16.0));
                let (x, y) = self.place_bar_rect(sel, w, bar_h);
                self.bar_rect = Some(PhysicalRect::from_ltrb(x, y, x + w, y + bar_h));
            }
            Stage::Error(_) => {
                let specs: [(&str, OverlayAction, bool, f32); 2] = [
                    ("换源重试", OverlayAction::SwitchEngine, false, 78.0),
                    ("关闭", OverlayAction::Close, false, 52.0),
                ];
                let total_w = pad_x * 2
                    + specs.iter().map(|s| self.sp(s.3)).sum::<i32>()
                    + gap * (specs.len() as i32 - 1);
                let (x, y) = self.place_bar_rect(sel, total_w, bar_h);
                self.bar_rect = Some(PhysicalRect::from_ltrb(x, y, x + total_w, y + bar_h));
                let mut cx = x + pad_x;
                for (label, action, active, w_log) in specs {
                    let bw = self.sp(w_log);
                    self.buttons.push(ToolButton {
                        rect: PhysicalRect::from_ltrb(cx, y + pad_y, cx + bw, y + pad_y + btn_h),
                        label: label.to_string(),
                        action,
                        active,
                    });
                    cx += bw + gap;
                }
            }
            Stage::Ready {
                show_original,
                engine_label,
                target_label,
                ..
            } => {
                let switch_label = if engine_label.is_empty() {
                    "换源 ▾".to_string()
                } else {
                    format!("{engine_label} ▾")
                };
                let lang_label = if target_label.is_empty() {
                    "简中 ▾".to_string()
                } else {
                    format!("{target_label} ▾")
                };
                let compare_label = if *show_original {
                    "查看译文"
                } else {
                    "查看原文"
                };
                let switch_w = (switch_label.chars().count() as f32 * 11.5 + 24.0).clamp(66.0, 140.0);
                let lang_w = (lang_label.chars().count() as f32 * 11.5 + 22.0).clamp(58.0, 96.0);
                enum Item {
                    Btn(String, OverlayAction, bool, f32),
                    Sep,
                }
                let items = vec![
                    Item::Btn(compare_label.into(), OverlayAction::ToggleCompare, *show_original, 68.0),
                    Item::Btn(switch_label, OverlayAction::SwitchEngine, false, switch_w),
                    Item::Btn(lang_label, OverlayAction::SwitchTargetLang, false, lang_w),
                    Item::Sep,
                    Item::Btn("复制译文".into(), OverlayAction::CopyText, false, 68.0),
                    Item::Btn("复制原文".into(), OverlayAction::CopySource, false, 68.0),
                    Item::Btn("保存图片".into(), OverlayAction::Save, false, 68.0),
                    Item::Sep,
                    Item::Btn("贴图".into(), OverlayAction::Pin, false, 48.0),
                    Item::Btn("窗口".into(), OverlayAction::ToPopup, false, 48.0),
                    Item::Sep,
                    Item::Btn("×".into(), OverlayAction::Close, false, 30.0),
                ];
                let mut total_w = pad_x * 2;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        total_w += gap;
                    }
                    match item {
                        Item::Btn(_, _, _, w_log) => total_w += self.sp(*w_log),
                        Item::Sep => total_w += sep_w,
                    }
                }
                let (x, y) = self.place_bar_rect(sel, total_w, bar_h);
                self.bar_rect = Some(PhysicalRect::from_ltrb(x, y, x + total_w, y + bar_h));
                let mut cx = x + pad_x;
                for (i, item) in items.into_iter().enumerate() {
                    if i > 0 {
                        cx += gap;
                    }
                    match item {
                        Item::Btn(label, action, active, w_log) => {
                            let bw = self.sp(w_log);
                            self.buttons.push(ToolButton {
                                rect: PhysicalRect::from_ltrb(cx, y + pad_y, cx + bw, y + pad_y + btn_h),
                                label,
                                action,
                                active,
                            });
                            cx += bw;
                        }
                        Item::Sep => {
                            self.separators.push(cx + sep_w / 2);
                            cx += sep_w;
                        }
                    }
                }
            }
        }
    }

    fn redraw_stage(&mut self, hwnd: HWND, trigger_anim: Option<bool>) {
        let Some(sel) = self.selected_rect else {
            return;
        };
        let old_bar = self.bar_rect;
        let old_render_pad = self.sp(48.0);
        self.recompute_bar(sel);
        if let Some(initial) = trigger_anim {
            self.trigger_bar_anim(hwnd, initial);
        }

        let full = PhysicalRect::from_ltrb(0, 0, self.width as i32, self.height as i32);
        let mut dirty = sel.expand_clamped(self.sp(20.0), self.width, self.height);
        if let Some(pl) = self.prev_label {
            dirty = dirty.union(&pl.expand_clamped(self.sp(12.0), self.width, self.height));
            self.prev_label = None;
        }
        if let Some(b) = old_bar {
            dirty = dirty.union(&b.expand_clamped(old_render_pad, self.width, self.height));
        }
        if let Some(b) = self.bar_rect {
            dirty = dirty.union(&b.expand_clamped(old_render_pad, self.width, self.height));
        }
        dirty = dirty.intersect(&full).unwrap_or(full);

        let stride = self.width as usize * 4;
        {
            let dst = self.buf.pixels_mut();
            blit_bgra(dst, &self.dim, stride, dirty);
            match &self.stage {
                Stage::Ready {
                    translated_bgra,
                    width,
                    height,
                    show_original: false,
                    ..
                } => {
                    blit_region_bgra(
                        dst,
                        stride,
                        self.width as i32,
                        self.height as i32,
                        sel,
                        translated_bgra,
                        *width,
                        *height,
                    );
                }
                _ => {
                    if let Some(inter) = sel.intersect(&dirty) {
                        blit_bgra(dst, &self.orig, stride, inter);
                    }
                }
            }
            paint_lumine_selection_bgra(
                dst,
                &self.dim,
                self.width,
                self.height,
                sel,
                dirty,
                self.scale,
                false,
            );
        }

        // Paint Miuix Light floating capsule onto DIB before single BitBlt.
        let text_ink = rgb(0x1F, 0x23, 0x29);
        let text_active = rgb(0x34, 0x82, 0xFF);
        let text_danger = rgb(0xE9, 0x46, 0x34);
        let text_glyph = rgb(0x4E, 0x59, 0x69);

        if let Some(target_bar) = self.bar_rect {
            let dy = if self.bar_anim.initialized {
                (self.bar_anim.render_y - self.bar_anim.target_y).round() as i32
            } else {
                0
            };
            let opacity = if self.bar_anim.initialized {
                self.bar_anim.opacity
            } else {
                1.0
            };
            let bar = PhysicalRect::from_ltrb(
                target_bar.x,
                target_bar.y + dy,
                target_bar.right(),
                target_bar.bottom() + dy,
            );
            let bar_r = (12.0 * self.scale).min(bar.height as f32 * 0.5);
            let snap_pad = self.sp(18.0);
            let snap_bounds = bar.expand_clamped(snap_pad, self.width, self.height);
            let (snap_rc, snap_buf) = if opacity < 0.998 {
                copy_region_snapshot(self.buf.pixels_mut(), self.width, self.height, snap_bounds)
            } else {
                (snap_bounds, Vec::new())
            };

            let sep_h = self.sp(14.0);
            {
                let dst = self.buf.pixels_mut();
                draw_sdf_shadow_rect_bgra(
                    dst,
                    self.width,
                    self.height,
                    bar,
                    bar_r,
                    3.0 * self.scale,
                    10.0 * self.scale,
                    0.14,
                );
                draw_sdf_capsule_bgra(
                    dst,
                    self.width,
                    self.height,
                    bar,
                    bar_r,
                    FLOAT_BG_RGB,
                    0.97,
                    Some((FLOAT_BORDER_RGB, 0.09)),
                );
                if matches!(self.stage, Stage::Ready { .. }) {
                    let sep_y = bar.y + (bar.height as i32 - sep_h) / 2;
                    for &sx in &self.separators {
                        let sep_rc = PhysicalRect::from_ltrb(sx, sep_y, sx + 1, sep_y + sep_h);
                        draw_sdf_capsule_bgra(
                            dst,
                            self.width,
                            self.height,
                            sep_rc,
                            0.0,
                            FLOAT_DIVIDER_RGB,
                            1.0,
                            None,
                        );
                    }
                }
                for (idx, btn) in self.buttons.iter().enumerate() {
                    let brc = PhysicalRect::from_ltrb(
                        btn.rect.x,
                        btn.rect.y + dy,
                        btn.rect.right(),
                        btn.rect.bottom() + dy,
                    );
                    let br = (8.0 * self.scale).min(brc.height as f32 * 0.5);
                    let is_close = matches!(btn.action, OverlayAction::Close);
                    if btn.active {
                        draw_sdf_capsule_bgra(
                            dst,
                            self.width,
                            self.height,
                            brc,
                            br,
                            ACCENT_SOFT_RGB,
                            1.0,
                            None,
                        );
                    } else if self.hovered_btn == Some(idx) {
                        let fill = if is_close { DANGER_SOFT_RGB } else { FLOAT_HOVER_RGB };
                        draw_sdf_capsule_bgra(
                            dst,
                            self.width,
                            self.height,
                            brc,
                            br,
                            fill,
                            1.0,
                            None,
                        );
                    }
                }
            }

            let hdc = self.buf.mem_dc;
            match &self.stage {
                Stage::Loading(msg) => {
                    draw_centered_text(hdc, self.font_regular, bar, msg, text_ink);
                }
                Stage::Ready { status, .. } => {
                    for (idx, btn) in self.buttons.iter().enumerate() {
                        let brc = PhysicalRect::from_ltrb(
                            btn.rect.x,
                            btn.rect.y + dy,
                            btn.rect.right(),
                            btn.rect.bottom() + dy,
                        );
                        let is_close = matches!(btn.action, OverlayAction::Close);
                        let color = if btn.active {
                            text_active
                        } else if is_close && self.hovered_btn == Some(idx) {
                            text_danger
                        } else if is_close {
                            text_glyph
                        } else {
                            text_ink
                        };
                        let font = if btn.active { self.font_bold } else { self.font_regular };
                        draw_centered_text(hdc, font, brc, &btn.label, color);
                    }
                    if let Some(st) = status {
                        let st_h = self.sp(26.0);
                        let st_w = self.sp((st.chars().count().max(4) as f32) * 12.0 + 24.0);
                        let st_y = if target_bar.y > st_h + self.sp(8.0) {
                            target_bar.y - st_h - self.sp(8.0)
                        } else {
                            target_bar.bottom() + self.sp(8.0)
                        };
                        let st_rc = PhysicalRect::from_ltrb(
                            target_bar.x,
                            st_y,
                            (target_bar.x + st_w).min(self.width as i32 - 8),
                            st_y + st_h,
                        );
                        let dst = self.buf.pixels_mut();
                        let sr = (8.0 * self.scale).min(st_rc.height as f32 * 0.5);
                        draw_sdf_shadow_rect_bgra(dst, self.width, self.height, st_rc, sr, 2.0 * self.scale, 8.0 * self.scale, 0.14);
                        draw_sdf_capsule_bgra(dst, self.width, self.height, st_rc, sr, FLOAT_BG_RGB, 0.97, Some((FLOAT_BORDER_RGB, 0.09)));
                        draw_centered_text(hdc, self.font_regular, st_rc, st, text_ink);
                    }
                }
                Stage::Error(err) => {
                    for btn in &self.buttons {
                        let brc = PhysicalRect::from_ltrb(
                            btn.rect.x,
                            btn.rect.y + dy,
                            btn.rect.right(),
                            btn.rect.bottom() + dy,
                        );
                        draw_centered_text(hdc, self.font_regular, brc, &btn.label, text_ink);
                    }
                    let msg: String = err.chars().take(48).collect();
                    let err_h = self.sp(28.0);
                    let err_w = self
                        .sp((msg.chars().count().max(6) as f32) * 11.0 + 28.0)
                        .min(self.width as i32 - 16);
                    let err_y = if target_bar.y > err_h + self.sp(8.0) {
                        target_bar.y - err_h - self.sp(8.0)
                    } else {
                        target_bar.bottom() + self.sp(8.0)
                    };
                    let err_rc = PhysicalRect::from_ltrb(
                        target_bar.x,
                        err_y,
                        (target_bar.x + err_w).min(self.width as i32 - 8),
                        err_y + err_h,
                    );
                    let dst = self.buf.pixels_mut();
                    let er = (8.0 * self.scale).min(err_rc.height as f32 * 0.5);
                    draw_sdf_shadow_rect_bgra(dst, self.width, self.height, err_rc, er, 2.0 * self.scale, 8.0 * self.scale, 0.14);
                    draw_sdf_capsule_bgra(dst, self.width, self.height, err_rc, er, FLOAT_BG_RGB, 0.97, Some((FLOAT_BORDER_RGB, 0.09)));
                    draw_centered_text(hdc, self.font_regular, err_rc, &msg, text_danger);
                }
                Stage::Selecting => {}
            }

            if !snap_buf.is_empty() {
                blend_snapshot_opacity(
                    self.buf.pixels_mut(),
                    snap_rc,
                    &snap_buf,
                    self.width,
                    self.height,
                    opacity,
                );
            }
        }

        self.present_dirty(hwnd, dirty);
    }

    fn hit_button(&self, x: i32, y: i32) -> Option<usize> {
        self.buttons.iter().position(|b| {
            x >= b.rect.x && x < b.rect.right() && y >= b.rect.y && y < b.rect.bottom()
        })
    }

    fn emit_close(&mut self, hwnd: HWND) {
        if self.anim_timer_active {
            unsafe {
                let _ = KillTimer(hwnd, ANIM_TIMER_ID);
            }
            self.anim_timer_active = false;
        }
        if !self.closed_emitted {
            self.closed_emitted = true;
            let _ = self.event_tx.send(OverlayEvent::Closed);
        }
        hide_and_destroy(hwnd);
    }

    fn process_commands(&mut self, hwnd: HWND) {
        let mut need_redraw = false;
        let mut trigger_anim: Option<bool> = None;
        while let Ok(cmd) = self.cmd_rx.try_recv() {
            match cmd {
                OverlayCommand::SetLoading(msg) => {
                    let initial = matches!(self.stage, Stage::Selecting);
                    self.stage = Stage::Loading(msg);
                    self.hovered_btn = None;
                    trigger_anim = Some(initial);
                    need_redraw = true;
                }
                OverlayCommand::SetRendered {
                    bgra,
                    width,
                    height,
                    engine_label,
                    engines,
                    target_label,
                    target_langs,
                } => {
                    let was_ready = matches!(self.stage, Stage::Ready { .. });
                    self.stage = Stage::Ready {
                        translated_bgra: bgra,
                        width,
                        height,
                        show_original: false,
                        engine_label,
                        engines,
                        target_label,
                        target_langs,
                        status: None,
                    };
                    self.hovered_btn = None;
                    if !was_ready {
                        trigger_anim = Some(false);
                    }
                    need_redraw = true;
                }
                OverlayCommand::SetError(err) => {
                    self.stage = Stage::Error(err);
                    self.hovered_btn = None;
                    trigger_anim = Some(false);
                    need_redraw = true;
                }
                OverlayCommand::SetStatus(msg) => {
                    if let Stage::Ready { status, .. } = &mut self.stage {
                        *status = Some(msg);
                        need_redraw = true;
                    }
                }
                OverlayCommand::Close => {
                    self.emit_close(hwnd);
                    return;
                }
            }
        }
        if need_redraw {
            self.redraw_stage(hwnd, trigger_anim);
        }
    }
}

fn set_cloaked(hwnd: HWND, cloaked: bool) {
    let val = BOOL::from(cloaked);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &val as *const BOOL as *const c_void,
            size_of::<BOOL>() as u32,
        );
    }
}

fn hide_and_destroy(hwnd: HWND) {
    set_cloaked(hwnd, true);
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
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HostState;
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return LRESULT(0);
    }
    let Some(state) = ptr.as_mut() else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };

    match msg {
        WM_TIMER if wparam.0 == ANIM_TIMER_ID => {
            let now = Instant::now();
            let dt = state
                .anim_last_tick
                .map_or(0.016, |t| now.duration_since(t).as_secs_f32());
            state.anim_last_tick = Some(now);
            let moved = state.bar_anim.step(dt);
            if moved {
                state.redraw_stage(hwnd, None);
            }
            if !state.bar_anim.is_animating() {
                state.ensure_anim_timer(hwnd);
            }
            LRESULT(0)
        }
        WM_SCANO_CMD => {
            state.process_commands(hwnd);
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let cursor = match state.stage {
                Stage::Selecting => IDC_CROSS,
                _ if state.hovered_btn.is_some() => IDC_HAND,
                _ => IDC_ARROW,
            };
            if let Ok(h) = LoadCursorW(None, cursor) {
                SetCursor(h);
            }
            LRESULT(1)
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
        WM_LBUTTONDOWN => {
            let pt = cursor_xy(lparam);
            if matches!(state.stage, Stage::Selecting) {
                state.anchor = Some(pt);
                state.current = Some(pt);
                SetCapture(hwnd);
                state.update_selection_dirty(hwnd);
            } else if let Some(idx) = state.hit_button(pt.0, pt.1) {
                let action = state.buttons[idx].action;
                match action {
                    OverlayAction::ToggleCompare => {
                        if let Stage::Ready { show_original, .. } = &mut state.stage {
                            *show_original = !*show_original;
                            state.redraw_stage(hwnd, None);
                        }
                        let _ = state.event_tx.send(OverlayEvent::Action(action));
                    }
                    OverlayAction::SwitchEngine => {
                        let popup_engines = match &state.stage {
                            Stage::Ready { engines, .. } if engines.len() > 1 => Some(engines.clone()),
                            _ => None,
                        };
                        if let Some(engines) = popup_engines {
                            let btn_rc = state.buttons[idx].rect;
                            let screen_x = state.origin_x + btn_rc.x;
                            let screen_y = state.origin_y + btn_rc.bottom() + 4;
                            if let Ok(menu) = CreatePopupMenu() {
                                for (i, (label, active)) in engines.iter().enumerate() {
                                    let wide: Vec<u16> =
                                        label.encode_utf16().chain(std::iter::once(0)).collect();
                                    let flags = if *active {
                                        MF_STRING | MF_CHECKED
                                    } else {
                                        MF_STRING
                                    };
                                    let _ = AppendMenuW(
                                        menu,
                                        flags,
                                        i + 1,
                                        PCWSTR(wide.as_ptr()),
                                    );
                                }
                                let chosen = TrackPopupMenuEx(
                                    menu,
                                    (TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN).0,
                                    screen_x,
                                    screen_y,
                                    hwnd,
                                    None,
                                );
                                let _ = DestroyMenu(menu);
                                if chosen.0 > 0 {
                                    let sel = (chosen.0 - 1) as usize;
                                    let _ = state.event_tx.send(OverlayEvent::Action(
                                        OverlayAction::SelectEngine(sel),
                                    ));
                                }
                            }
                        } else {
                            let _ = state.event_tx.send(OverlayEvent::Action(action));
                        }
                    }
                    OverlayAction::SwitchTargetLang => {
                        let popup_langs = match &state.stage {
                            Stage::Ready { target_langs, .. } if !target_langs.is_empty() => {
                                Some(target_langs.clone())
                            }
                            _ => None,
                        };
                        if let Some(langs) = popup_langs {
                            let btn_rc = state.buttons[idx].rect;
                            let screen_x = state.origin_x + btn_rc.x;
                            let screen_y = state.origin_y + btn_rc.bottom() + 4;
                            if let Ok(menu) = CreatePopupMenu() {
                                for (i, (label, active)) in langs.iter().enumerate() {
                                    let wide: Vec<u16> =
                                        label.encode_utf16().chain(std::iter::once(0)).collect();
                                    let flags = if *active {
                                        MF_STRING | MF_CHECKED
                                    } else {
                                        MF_STRING
                                    };
                                    let _ = AppendMenuW(
                                        menu,
                                        flags,
                                        i + 1,
                                        PCWSTR(wide.as_ptr()),
                                    );
                                }
                                let chosen = TrackPopupMenuEx(
                                    menu,
                                    (TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN).0,
                                    screen_x,
                                    screen_y,
                                    hwnd,
                                    None,
                                );
                                let _ = DestroyMenu(menu);
                                if chosen.0 > 0 {
                                    let sel = (chosen.0 - 1) as usize;
                                    let _ = state.event_tx.send(OverlayEvent::Action(
                                        OverlayAction::SelectTargetLang(sel),
                                    ));
                                }
                            }
                        }
                    }
                    OverlayAction::Close => {
                        let _ = state.event_tx.send(OverlayEvent::Action(OverlayAction::Close));
                        state.emit_close(hwnd);
                    }
                    other => {
                        let _ = state.event_tx.send(OverlayEvent::Action(other));
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let pt = cursor_xy(lparam);
            if matches!(state.stage, Stage::Selecting) && state.anchor.is_some() {
                if state.current != Some(pt) {
                    state.current = Some(pt);
                    state.update_selection_dirty(hwnd);
                }
            } else if !matches!(state.stage, Stage::Selecting) {
                let next_hover = state.hit_button(pt.0, pt.1);
                if next_hover != state.hovered_btn {
                    state.hovered_btn = next_hover;
                    state.redraw_stage(hwnd, None);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP if matches!(state.stage, Stage::Selecting) => {
            let _ = ReleaseCapture();
            state.current = Some(cursor_xy(lparam));
            let rect = state.current_rect();
            if let Some(r) = rect.filter(|r| r.width >= 4 && r.height >= 4) {
                state.selected_rect = Some(r);
                state.stage = Stage::Loading(state.loading_label.clone());
                state.redraw_stage(hwnd, Some(true));
                let _ = state.event_tx.send(OverlayEvent::Selected {
                    region: [r.x as u32, r.y as u32, r.width, r.height],
                });
            } else {
                state.anchor = None;
                state.current = None;
                state.update_selection_dirty(hwnd);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let _ = state.event_tx.send(OverlayEvent::Action(OverlayAction::Close));
            state.emit_close(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            let _ = state.event_tx.send(OverlayEvent::Action(OverlayAction::Close));
            state.emit_close(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_SPACE.0 => {
            if let Stage::Ready { show_original, .. } = &mut state.stage {
                *show_original = !*show_original;
                state.redraw_stage(hwnd, None);
                let _ = state
                    .event_tx
                    .send(OverlayEvent::Action(OverlayAction::ToggleCompare));
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if matches!(state.stage, Stage::Ready { .. }) {
                if let Some(hk) = state.pin_hotkey {
                    if hk.matches(wparam.0 as u16) {
                        let _ = state.event_tx.send(OverlayEvent::Action(OverlayAction::Pin));
                        return LRESULT(0);
                    }
                }
                if let Some(hk) = state.to_popup_hotkey {
                    if hk.matches(wparam.0 as u16) {
                        let _ = state
                            .event_tx
                            .send(OverlayEvent::Action(OverlayAction::ToPopup));
                        return LRESULT(0);
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Launch the single-HWND Win32 selector + translation overlay host on a dedicated thread.
pub fn launch_overlay(
    bgra: Vec<u8>,
    bounds: PhysicalRect,
    scale_factor: f32,
    loading_label: String,
    pin_hotkey: String,
    to_popup_hotkey: String,
) -> Result<(WinOverlayHost, mpsc::Receiver<OverlayEvent>), String> {
    let expected = (bounds.width as usize)
        .checked_mul(bounds.height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "overlay dimensions overflow".to_string())?;
    if bgra.len() != expected {
        return Err("overlay BGRA buffer length mismatch".to_string());
    }

    let (event_tx, event_rx) = mpsc::channel();
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();
    let hwnd_raw = Arc::new(AtomicUsize::new(0));
    let hwnd_slot = hwnd_raw.clone();

    std::thread::Builder::new()
        .name("scano-win-overlay".to_string())
        .spawn(move || {
            let res = run_host_thread(
                bgra,
                bounds,
                scale_factor.max(0.5),
                loading_label,
                PinHotkey::parse(&pin_hotkey),
                PinHotkey::parse(&to_popup_hotkey),
                event_tx.clone(),
                cmd_rx,
                hwnd_slot.clone(),
                init_tx,
            );
            hwnd_slot.store(0, Ordering::Release);
            if res.is_err() {
                let _ = event_tx.send(OverlayEvent::Closed);
            }
        })
        .map_err(|e| format!("spawn overlay thread: {e}"))?;

    init_rx
        .recv()
        .map_err(|_| "overlay thread exited before init".to_string())??;

    Ok((WinOverlayHost { cmd_tx, hwnd_raw }, event_rx))
}

#[allow(clippy::too_many_arguments)]
fn run_host_thread(
    orig: Vec<u8>,
    bounds: PhysicalRect,
    scale: f32,
    loading_label: String,
    pin_hotkey: Option<PinHotkey>,
    to_popup_hotkey: Option<PinHotkey>,
    event_tx: mpsc::Sender<OverlayEvent>,
    cmd_rx: mpsc::Receiver<OverlayCommand>,
    hwnd_slot: Arc<AtomicUsize>,
    init_tx: mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let hinstance = match unsafe { GetModuleHandleW(None) } {
        Ok(h) => h,
        Err(e) => {
            let msg = format!("GetModuleHandleW: {e}");
            let _ = init_tx.send(Err(msg.clone()));
            return Err(msg);
        }
    };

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
    let mut buf = match BackBuffer::new(bounds.width, bounds.height) {
        Ok(b) => b,
        Err(e) => {
            let _ = init_tx.send(Err(e.clone()));
            return Err(e);
        }
    };
    buf.pixels_mut().copy_from_slice(&dim);

    let font_px = (13.0 * scale).round().max(11.0) as i32;
    let mut state = Box::new(HostState {
        orig,
        dim,
        buf,
        origin_x: bounds.x,
        origin_y: bounds.y,
        width: bounds.width,
        height: bounds.height,
        scale,
        loading_label,
        pin_hotkey,
        to_popup_hotkey,
        anchor: None,
        current: None,
        prev_rect: None,
        prev_label: None,
        selected_rect: None,
        stage: Stage::Selecting,
        buttons: Vec::new(),
        separators: Vec::new(),
        hovered_btn: None,
        bar_rect: None,
        bar_anim: ToolbarAnimState::default(),
        anim_last_tick: None,
        anim_timer_active: false,
        bar_below: true,
        font_regular: create_ui_font(font_px, false),
        font_bold: create_ui_font(font_px, true),
        event_tx,
        cmd_rx,
        closed_emitted: false,
    });

    let hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            CLASS_NAME,
            w!("Scano Overlay"),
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
    } {
        Ok(h) => h,
        Err(e) => {
            let msg = format!("CreateWindowExW: {e}");
            let _ = init_tx.send(Err(msg.clone()));
            return Err(msg);
        }
    };

    hwnd_slot.store(hwnd.0 as usize, Ordering::Release);
    let state_ptr = &mut *state as *mut HostState as isize;
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr);
        let disable = BOOL(1);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            &disable as *const BOOL as *const c_void,
            size_of::<BOOL>() as u32,
        );
        set_cloaked(hwnd, true);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
        let _ = DwmFlush();
        set_cloaked(hwnd, false);
        let _ = DwmFlush();
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);
        let _ = init_tx.send(Ok(()));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
    Ok(())
}
