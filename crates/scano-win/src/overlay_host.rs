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

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmFlush, DwmSetWindowAttribute, DWMWA_CLOAK, DWMWA_TRANSITIONS_FORCEDISABLED,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, InvalidateRect, RoundRect,
    SelectObject, SetBkMode, SetTextColor, UpdateWindow, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS,
    DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FF_SWISS, FW_BOLD, FW_NORMAL, HBITMAP,
    HBRUSH, HDC, HFONT, HGDIOBJ, HPEN, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_RETURN,
    VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetMessageW, GetWindowLongPtrW, LoadCursorW, PostMessageW, PostQuitMessage,
    RegisterClassW, SetCursor, SetForegroundWindow, SetWindowLongPtrW, ShowWindow,
    TrackPopupMenuEx, TranslateMessage, CS_DBLCLKS, GWLP_USERDATA, IDC_ARROW, IDC_CROSS, IDC_HAND,
    MF_CHECKED, MF_STRING, MSG, SW_HIDE, SW_SHOW, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN,
    WM_APP, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::color::dim_bgra;
use crate::geometry::PhysicalRect;

const CLASS_NAME: PCWSTR = w!("Scano.Win32OverlayHost");
const WM_SCANO_CMD: u32 = WM_APP + 2;
const BORDER_W: i32 = 2;
/// Selection border color in BGRA (`#2563EB`).
const BORDER_BGRA: [u8; 4] = [0xEB, 0x63, 0x25, 0xFF];

static REGISTER_ONCE: Once = Once::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayAction {
    ToggleCompare,
    Pin,
    ToPopup,
    SwitchEngine,
    SelectEngine(usize),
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
    selected_rect: Option<PhysicalRect>,
    stage: Stage,
    buttons: Vec<ToolButton>,
    hovered_btn: Option<usize>,
    bar_rect: Option<PhysicalRect>,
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

fn draw_round_box(
    hdc: HDC,
    r: PhysicalRect,
    radius: i32,
    fill: COLORREF,
    border: COLORREF,
) {
    unsafe {
        let brush: HBRUSH = CreateSolidBrush(fill);
        let pen: HPEN = CreatePen(PS_SOLID, 1, border);
        let old_b = SelectObject(hdc, brush);
        let old_p = SelectObject(hdc, pen);
        let _ = RoundRect(hdc, r.x, r.y, r.right(), r.bottom(), radius, radius);
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(brush);
        let _ = DeleteObject(pen);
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

        self.present_dirty(hwnd, dirty);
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

    fn recompute_bar(&mut self, sel: PhysicalRect) {
        self.buttons.clear();
        self.bar_rect = None;
        let pad_x = self.sp(8.0);
        let pad_y = self.sp(5.0);
        let gap = self.sp(4.0);
        let btn_h = self.sp(28.0);
        let bar_h = btn_h + pad_y * 2;
        let margin = self.sp(8.0);

        match &self.stage {
            Stage::Selecting => {}
            Stage::Loading(msg) => {
                let w = self.sp((msg.chars().count().max(4) as f32) * 14.0 + 36.0)
                    .min(self.width as i32 - margin * 2);
                let x = (sel.x + (sel.width as i32 - w) / 2)
                    .clamp(margin, (self.width as i32 - w - margin).max(margin));
                let y = if sel.bottom() + bar_h + margin <= self.height as i32 {
                    sel.bottom() + margin
                } else if sel.y >= bar_h + margin {
                    sel.y - bar_h - margin
                } else {
                    (sel.y + (sel.height as i32 - bar_h) / 2).clamp(margin, self.height as i32 - bar_h - margin)
                };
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
                let x = sel
                    .x
                    .clamp(margin, (self.width as i32 - total_w - margin).max(margin));
                let y = if sel.bottom() + bar_h + margin <= self.height as i32 {
                    sel.bottom() + margin
                } else {
                    (sel.y - bar_h - margin).max(margin)
                };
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
                ..
            } => {
                let switch_label = if engine_label.is_empty() {
                    "换源 ▾".to_string()
                } else {
                    format!("{engine_label} ▾")
                };
                let compare_label = if *show_original {
                    "查看译文"
                } else {
                    "查看原文"
                };
                let switch_w = (switch_label.chars().count() as f32 * 11.5 + 24.0).clamp(66.0, 140.0);
                let specs: Vec<(String, OverlayAction, bool, f32)> = vec![
                    (compare_label.into(), OverlayAction::ToggleCompare, *show_original, 68.0),
                    (switch_label, OverlayAction::SwitchEngine, false, switch_w),
                    ("复制译文".into(), OverlayAction::CopyText, false, 68.0),
                    ("复制原文".into(), OverlayAction::CopySource, false, 68.0),
                    ("保存图片".into(), OverlayAction::Save, false, 68.0),
                    ("贴图".into(), OverlayAction::Pin, false, 48.0),
                    ("窗口".into(), OverlayAction::ToPopup, false, 48.0),
                    ("×".into(), OverlayAction::Close, false, 34.0),
                ];
                let total_w = pad_x * 2
                    + specs.iter().map(|s| self.sp(s.3)).sum::<i32>()
                    + gap * (specs.len() as i32 - 1);
                let x = sel
                    .x
                    .clamp(margin, (self.width as i32 - total_w - margin).max(margin));
                let y = if sel.bottom() + bar_h + margin <= self.height as i32 {
                    sel.bottom() + margin
                } else {
                    (sel.y - bar_h - margin).max(margin)
                };
                self.bar_rect = Some(PhysicalRect::from_ltrb(x, y, x + total_w, y + bar_h));
                let mut cx = x + pad_x;
                for (label, action, active, w_log) in specs {
                    let bw = self.sp(w_log);
                    self.buttons.push(ToolButton {
                        rect: PhysicalRect::from_ltrb(cx, y + pad_y, cx + bw, y + pad_y + btn_h),
                        label,
                        action,
                        active,
                    });
                    cx += bw + gap;
                }
            }
        }
    }

    fn redraw_stage(&mut self, hwnd: HWND) {
        let Some(sel) = self.selected_rect else {
            return;
        };
        let old_bar = self.bar_rect;
        self.recompute_bar(sel);

        let full = PhysicalRect::from_ltrb(0, 0, self.width as i32, self.height as i32);
        let mut dirty = sel.expand_clamped(BORDER_W + 2, self.width, self.height);
        if let Some(b) = old_bar {
            dirty = dirty.union(&b.expand_clamped(self.sp(40.0), self.width, self.height));
        }
        if let Some(b) = self.bar_rect {
            dirty = dirty.union(&b.expand_clamped(self.sp(40.0), self.width, self.height));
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
            stroke_bgra(dst, stride, self.height as i32, self.width as i32, sel, dirty);
        }

        // Paint Ivory Tide floating bar onto the offscreen DIB DC before single BitBlt.
        let hdc = self.buf.mem_dc;
        let radius = self.sp(14.0);
        let btn_radius = self.sp(10.0);
        let bar_bg = rgb(0x1F, 0x1E, 0x1B);
        let bar_border = rgb(0x3D, 0x3A, 0x34);
        let btn_hover = rgb(0x33, 0x31, 0x2C);
        let btn_active = rgb(0xFA, 0xF8, 0xF3);
        let text_light = rgb(0xFA, 0xF8, 0xF3);
        let text_dark = rgb(0x1F, 0x1E, 0x1B);
        let err_text = rgb(0xFC, 0xA5, 0xA5);

        if let Some(bar) = self.bar_rect {
            draw_round_box(hdc, bar, radius, bar_bg, bar_border);
            match &self.stage {
                Stage::Loading(msg) => {
                    draw_centered_text(hdc, self.font_bold, bar, msg, text_light);
                }
                Stage::Ready { status, .. } => {
                    for (idx, btn) in self.buttons.iter().enumerate() {
                        if btn.active {
                            draw_round_box(hdc, btn.rect, btn_radius, btn_active, btn_active);
                            draw_centered_text(hdc, self.font_bold, btn.rect, &btn.label, text_dark);
                        } else {
                            if self.hovered_btn == Some(idx) {
                                draw_round_box(hdc, btn.rect, btn_radius, btn_hover, btn_hover);
                            }
                            draw_centered_text(hdc, self.font_regular, btn.rect, &btn.label, text_light);
                        }
                    }
                    if let Some(st) = status {
                        let st_h = self.sp(26.0);
                        let st_w = self.sp((st.chars().count().max(4) as f32) * 12.0 + 24.0);
                        let st_y = if bar.y > st_h + self.sp(6.0) {
                            bar.y - st_h - self.sp(6.0)
                        } else {
                            bar.bottom() + self.sp(6.0)
                        };
                        let st_rc = PhysicalRect::from_ltrb(bar.x, st_y, (bar.x + st_w).min(self.width as i32 - 8), st_y + st_h);
                        draw_round_box(hdc, st_rc, self.sp(10.0), bar_bg, bar_border);
                        draw_centered_text(hdc, self.font_regular, st_rc, st, text_light);
                    }
                }
                Stage::Error(err) => {
                    for (idx, btn) in self.buttons.iter().enumerate() {
                        if self.hovered_btn == Some(idx) {
                            draw_round_box(hdc, btn.rect, btn_radius, btn_hover, btn_hover);
                        }
                        draw_centered_text(hdc, self.font_regular, btn.rect, &btn.label, text_light);
                    }
                    let msg: String = err.chars().take(48).collect();
                    let err_h = self.sp(28.0);
                    let err_w = self.sp((msg.chars().count().max(6) as f32) * 11.0 + 28.0)
                        .min(self.width as i32 - 16);
                    let err_y = if bar.y > err_h + self.sp(6.0) {
                        bar.y - err_h - self.sp(6.0)
                    } else {
                        bar.bottom() + self.sp(6.0)
                    };
                    let err_rc = PhysicalRect::from_ltrb(
                        bar.x,
                        err_y,
                        (bar.x + err_w).min(self.width as i32 - 8),
                        err_y + err_h,
                    );
                    draw_round_box(hdc, err_rc, self.sp(10.0), bar_bg, bar_border);
                    draw_centered_text(hdc, self.font_regular, err_rc, &msg, err_text);
                }
                Stage::Selecting => {}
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
        if !self.closed_emitted {
            self.closed_emitted = true;
            let _ = self.event_tx.send(OverlayEvent::Closed);
        }
        hide_and_destroy(hwnd);
    }

    fn process_commands(&mut self, hwnd: HWND) {
        let mut need_redraw = false;
        while let Ok(cmd) = self.cmd_rx.try_recv() {
            match cmd {
                OverlayCommand::SetLoading(msg) => {
                    self.stage = Stage::Loading(msg);
                    self.hovered_btn = None;
                    need_redraw = true;
                }
                OverlayCommand::SetRendered {
                    bgra,
                    width,
                    height,
                    engine_label,
                    engines,
                } => {
                    self.stage = Stage::Ready {
                        translated_bgra: bgra,
                        width,
                        height,
                        show_original: false,
                        engine_label,
                        engines,
                        status: None,
                    };
                    self.hovered_btn = None;
                    need_redraw = true;
                }
                OverlayCommand::SetError(err) => {
                    self.stage = Stage::Error(err);
                    self.hovered_btn = None;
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
            self.redraw_stage(hwnd);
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
                            state.redraw_stage(hwnd);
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
                    state.redraw_stage(hwnd);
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
                state.redraw_stage(hwnd);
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
                state.redraw_stage(hwnd);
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
        selected_rect: None,
        stage: Stage::Selecting,
        buttons: Vec::new(),
        hovered_btn: None,
        bar_rect: None,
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
