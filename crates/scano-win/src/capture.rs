//! Native Windows screen capture (DXGI Desktop Duplication with SDR fast path,
//! HDR FP16 ACES tone-mapping, black-frame probe, and automatic GDI `BitBlt` fallback).
//! Adapted from `just4pepsi/RustPin` (MIT).

use std::mem::size_of;
use std::ptr::null_mut;

use windows::core::Interface;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709, DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020,
    DXGI_COLOR_SPACE_RGB_STUDIO_G2084_NONE_P2020, DXGI_COLOR_SPACE_TYPE,
    DXGI_COLOR_SPACE_YCBCR_FULL_GHLG_TOPLEFT_P2020, DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020,
    DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_TOPLEFT_P2020,
    DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020, DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_MODE_ROTATION_IDENTITY,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1, IDXGIOutput, IDXGIOutput1, IDXGIOutput5,
    IDXGIOutput6, IDXGIOutputDuplication, IDXGIResource, DXGI_ERROR_NOT_FOUND,
    DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors,
    GetDC, GetMonitorInfoW, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    CAPTUREBLT, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, HMONITOR, MONITORINFO, MONITORINFOEXW,
    SRCCOPY,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

use crate::color::{bgra_to_rgba, f16_hdr_to_srgb_u8};
use crate::geometry::{MonitorInfo, PhysicalRect};

const SDR_FORMATS: &[DXGI_FORMAT] = &[DXGI_FORMAT_B8G8R8A8_UNORM];
const HDR_FORMATS: &[DXGI_FORMAT] = &[DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT];
const HDR_COLOR_SPACES: &[DXGI_COLOR_SPACE_TYPE] = &[
    DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709,
    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020,
    DXGI_COLOR_SPACE_RGB_STUDIO_G2084_NONE_P2020,
    DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020,
    DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_TOPLEFT_P2020,
    DXGI_COLOR_SPACE_YCBCR_FULL_GHLG_TOPLEFT_P2020,
    DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020,
];

/// Captured primary monitor frame in top-down 32-bit BGRA (ready for Win32 DIB `BitBlt`).
#[derive(Clone)]
pub struct WinFrameBgra {
    pub bounds: PhysicalRect,
    pub bgra: Vec<u8>,
    pub scale_factor: f32,
}

/// Captured primary monitor frame in tightly packed RGBA (ready for `image::RgbaImage`).
pub struct WinScreen {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
}

pub fn enable_per_monitor_v2() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn primary_monitor() -> Result<MonitorInfo, String> {
    let mut monitors: Vec<MonitorInfo> = Vec::new();
    let ptr = &mut monitors as *mut Vec<MonitorInfo> as isize;
    unsafe {
        EnumDisplayMonitors(HDC::default(), None, Some(monitor_enum_proc), LPARAM(ptr))
            .ok()
            .map_err(|e| format!("EnumDisplayMonitors failed: {e}"))?;
    }
    monitors
        .into_iter()
        .find(|m| m.is_primary)
        .ok_or_else(|| "no primary monitor".to_string())
}

unsafe extern "system" fn monitor_enum_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _clip: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let monitors = &mut *(data.0 as *mut Vec<MonitorInfo>);
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !GetMonitorInfoW(
        hmonitor,
        &mut info as *mut MONITORINFOEXW as *mut MONITORINFO,
    )
    .as_bool()
    {
        return BOOL(1);
    }
    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    let _ = GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
    let r = info.monitorInfo.rcMonitor;
    monitors.push(MonitorInfo {
        bounds: PhysicalRect::from_ltrb(r.left, r.top, r.right, r.bottom),
        dpi: dpi_x.max(96),
        is_primary: (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0,
    });
    BOOL(1)
}

/// Capture the primary monitor in native BGRA, trying DXGI first and falling back to GDI.
pub fn capture_primary_bgra() -> Result<WinFrameBgra, String> {
    enable_per_monitor_v2();
    let mon = primary_monitor()?;
    let bounds = mon.bounds;
    if bounds.is_empty() {
        return Err("primary monitor has empty bounds".to_string());
    }
    let bgra = match capture_dxgi(bounds) {
        Ok(buf) if !is_likely_black_frame(&buf) => buf,
        _ => capture_gdi(bounds)?,
    };
    Ok(WinFrameBgra {
        bounds,
        bgra,
        scale_factor: mon.scale_factor(),
    })
}

/// Capture the primary monitor in RGBA format.
pub fn capture_primary() -> Result<WinScreen, String> {
    let frame = capture_primary_bgra()?;
    Ok(WinScreen {
        rgba: bgra_to_rgba(&frame.bgra),
        width: frame.bounds.width,
        height: frame.bounds.height,
        scale_factor: frame.scale_factor,
    })
}

fn is_likely_black_frame(bgra: &[u8]) -> bool {
    let count = bgra.len() / 4;
    if count == 0 {
        return true;
    }
    let step = (count / 64).max(1);
    bgra.chunks_exact(4)
        .step_by(step)
        .all(|px| px[0] == 0 && px[1] == 0 && px[2] == 0)
}

struct ScreenDc(HDC);
impl Drop for ScreenDc {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseDC(HWND::default(), self.0);
        }
    }
}

struct MemoryDc(HDC);
impl Drop for MemoryDc {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.0);
        }
    }
}

struct OwnedBitmap(HBITMAP);
impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0);
        }
    }
}

fn capture_gdi(bounds: PhysicalRect) -> Result<Vec<u8>, String> {
    let screen_dc = unsafe { GetDC(HWND::default()) };
    if screen_dc.is_invalid() {
        return Err("GetDC failed".to_string());
    }
    let screen_dc = ScreenDc(screen_dc);

    let mem_dc = unsafe { CreateCompatibleDC(screen_dc.0) };
    if mem_dc.is_invalid() {
        return Err("CreateCompatibleDC failed".to_string());
    }
    let mem_dc = MemoryDc(mem_dc);

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bounds.width as i32,
            biHeight: -(bounds.height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bits = null_mut();
    let dib = unsafe { CreateDIBSection(mem_dc.0, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) }
        .map_err(|e| format!("CreateDIBSection failed: {e}"))?;
    let dib = OwnedBitmap(dib);

    let prev: HGDIOBJ = unsafe { SelectObject(mem_dc.0, dib.0) };
    let blit = unsafe {
        BitBlt(
            mem_dc.0,
            0,
            0,
            bounds.width as i32,
            bounds.height as i32,
            screen_dc.0,
            bounds.x,
            bounds.y,
            SRCCOPY | CAPTUREBLT,
        )
    };
    unsafe {
        SelectObject(mem_dc.0, prev);
    }
    blit.map_err(|e| format!("BitBlt failed: {e}"))?;

    let byte_len = (bounds.width as usize) * (bounds.height as usize) * 4;
    let mut bgra = vec![0u8; byte_len];
    unsafe {
        std::ptr::copy_nonoverlapping(bits as *const u8, bgra.as_mut_ptr(), byte_len);
    }
    Ok(bgra)
}

struct FrameReleaseGuard<'a>(&'a IDXGIOutputDuplication);
impl Drop for FrameReleaseGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.ReleaseFrame();
        }
    }
}

fn capture_dxgi(target_bounds: PhysicalRect) -> Result<Vec<u8>, String> {
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory1() }.map_err(|e| format!("CreateDXGIFactory1: {e}"))?;
    let mut canvas = vec![0u8; (target_bounds.width as usize) * (target_bounds.height as usize) * 4];
    let mut captured_outputs = 0usize;

    let mut adapter_idx = 0u32;
    loop {
        let adapter = match unsafe { factory.EnumAdapters1(adapter_idx) } {
            Ok(a) => a,
            Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(e) => return Err(format!("EnumAdapters1: {e}")),
        };
        adapter_idx += 1;

        let mut output_idx = 0u32;
        let mut device_pair: Option<(ID3D11Device, ID3D11DeviceContext)> = None;
        loop {
            let output = match unsafe { adapter.EnumOutputs(output_idx) } {
                Ok(o) => o,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(e) => return Err(format!("EnumOutputs: {e}")),
            };
            output_idx += 1;

            let desc = unsafe { output.GetDesc() }.map_err(|e| format!("GetDesc: {e}"))?;
            if !desc.AttachedToDesktop.as_bool() {
                continue;
            }
            let r = desc.DesktopCoordinates;
            let output_rect = PhysicalRect::from_ltrb(r.left, r.top, r.right, r.bottom);
            if output_rect.intersect(&target_bounds).is_none() {
                continue;
            }
            if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY {
                return Err("rotated display uses GDI fallback".to_string());
            }

            let (device, context) = match &device_pair {
                Some(pair) => pair,
                None => {
                    let base: IDXGIAdapter = adapter.cast().map_err(|e| e.to_string())?;
                    device_pair = Some(create_d3d11_device(&base)?);
                    device_pair.as_ref().unwrap()
                }
            };

            let duplication = create_duplication(&output, device)?;
            capture_output_into(
                device,
                context,
                &duplication,
                output_rect,
                target_bounds,
                &mut canvas,
            )?;
            captured_outputs += 1;
        }
    }

    if captured_outputs == 0 {
        return Err("no DXGI output captured".to_string());
    }
    Ok(canvas)
}

fn create_d3d11_device(
    adapter: &IDXGIAdapter,
) -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let feature_levels = [D3D_FEATURE_LEVEL_11_0];
    let mut device = None;
    let mut context = None;
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            None,
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&feature_levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .map_err(|e| format!("D3D11CreateDevice: {e}"))?;
    }
    match (device, context) {
        (Some(d), Some(c)) => Ok((d, c)),
        _ => Err("D3D11CreateDevice returned null".to_string()),
    }
}

fn create_duplication(
    output: &IDXGIOutput,
    device: &ID3D11Device,
) -> Result<IDXGIOutputDuplication, String> {
    let formats = if output_supports_hdr(output) {
        HDR_FORMATS
    } else {
        SDR_FORMATS
    };
    if let Ok(output5) = output.cast::<IDXGIOutput5>() {
        if let Ok(dupl) = unsafe { output5.DuplicateOutput1(device, 0, formats) } {
            return Ok(dupl);
        }
    }
    let output1: IDXGIOutput1 = output.cast().map_err(|e| e.to_string())?;
    unsafe { output1.DuplicateOutput(device) }.map_err(|e| format!("DuplicateOutput: {e}"))
}

fn output_supports_hdr(output: &IDXGIOutput) -> bool {
    let Ok(output6) = output.cast::<IDXGIOutput6>() else {
        return false;
    };
    let Ok(desc) = (unsafe { output6.GetDesc1() }) else {
        return false;
    };
    HDR_COLOR_SPACES.contains(&desc.ColorSpace)
}

fn capture_output_into(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    duplication: &IDXGIOutputDuplication,
    output_rect: PhysicalRect,
    target_bounds: PhysicalRect,
    dst_bgra: &mut [u8],
) -> Result<(), String> {
    for _ in 0..3 {
        let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        match unsafe { duplication.AcquireNextFrame(30, &mut frame_info, &mut resource) } {
            Ok(()) => {
                let _release = FrameReleaseGuard(duplication);
                if frame_info.AccumulatedFrames == 0 || frame_info.LastPresentTime == 0 {
                    continue;
                }
                let Some(res) = resource else {
                    continue;
                };
                let gpu_tex: ID3D11Texture2D = res.cast().map_err(|e| e.to_string())?;
                copy_texture_into(
                    device,
                    context,
                    &gpu_tex,
                    output_rect,
                    target_bounds,
                    dst_bgra,
                )?;
                return Ok(());
            }
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => continue,
            Err(e) => return Err(format!("AcquireNextFrame: {e}")),
        }
    }
    Err("timed out acquiring DXGI frame".to_string())
}

fn copy_texture_into(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    gpu_tex: &ID3D11Texture2D,
    output_rect: PhysicalRect,
    target_bounds: PhysicalRect,
    dst_bgra: &mut [u8],
) -> Result<(), String> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { gpu_tex.GetDesc(&mut desc) };
    let staging_desc = D3D11_TEXTURE2D_DESC {
        Width: desc.Width,
        Height: desc.Height,
        MipLevels: 1,
        ArraySize: 1,
        Format: desc.Format,
        SampleDesc: desc.SampleDesc,
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };
    let mut staging: Option<ID3D11Texture2D> = None;
    unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging)) }
        .map_err(|e| format!("CreateTexture2D: {e}"))?;
    let staging = staging.ok_or_else(|| "CreateTexture2D returned null".to_string())?;
    unsafe { context.CopyResource(&staging, gpu_tex) };

    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }
        .map_err(|e| format!("Map staging texture: {e}"))?;

    let copy_result = blit_mapped(
        &mapped,
        desc.Format,
        desc.Width,
        desc.Height,
        output_rect,
        target_bounds,
        dst_bgra,
    );
    unsafe { context.Unmap(&staging, 0) };
    copy_result
}

fn blit_mapped(
    mapped: &D3D11_MAPPED_SUBRESOURCE,
    format: DXGI_FORMAT,
    tex_w: u32,
    tex_h: u32,
    output_rect: PhysicalRect,
    target_bounds: PhysicalRect,
    dst_bgra: &mut [u8],
) -> Result<(), String> {
    let Some(clipped) = output_rect.intersect(&target_bounds) else {
        return Ok(());
    };
    let src_x0 = (clipped.x - output_rect.x) as usize;
    let src_y0 = (clipped.y - output_rect.y) as usize;
    let dst_x0 = (clipped.x - target_bounds.x) as usize;
    let dst_y0 = (clipped.y - target_bounds.y) as usize;
    let copy_w = (clipped.width as usize).min(tex_w.saturating_sub(src_x0 as u32) as usize);
    let copy_h = (clipped.height as usize).min(tex_h.saturating_sub(src_y0 as u32) as usize);
    let dst_stride = target_bounds.width as usize * 4;
    let src_pitch = mapped.RowPitch as usize;

    match format {
        DXGI_FORMAT_B8G8R8A8_UNORM => {
            for row in 0..copy_h {
                let src_row = unsafe {
                    std::slice::from_raw_parts(
                        (mapped.pData as *const u8).add((src_y0 + row) * src_pitch + src_x0 * 4),
                        copy_w * 4,
                    )
                };
                let dst_start = (dst_y0 + row) * dst_stride + dst_x0 * 4;
                dst_bgra[dst_start..dst_start + copy_w * 4].copy_from_slice(src_row);
            }
            Ok(())
        }
        DXGI_FORMAT_R16G16B16A16_FLOAT => {
            for row in 0..copy_h {
                let src_row = unsafe {
                    std::slice::from_raw_parts(
                        (mapped.pData as *const u8).add((src_y0 + row) * src_pitch + src_x0 * 8),
                        copy_w * 8,
                    )
                };
                let dst_start = (dst_y0 + row) * dst_stride + dst_x0 * 4;
                let dst_row = &mut dst_bgra[dst_start..dst_start + copy_w * 4];
                for (s, d) in src_row.chunks_exact(8).zip(dst_row.chunks_exact_mut(4)) {
                    let r = u16::from_le_bytes([s[0], s[1]]);
                    let g = u16::from_le_bytes([s[2], s[3]]);
                    let b = u16::from_le_bytes([s[4], s[5]]);
                    d[0] = f16_hdr_to_srgb_u8(b);
                    d[1] = f16_hdr_to_srgb_u8(g);
                    d[2] = f16_hdr_to_srgb_u8(r);
                    d[3] = 255;
                }
            }
            Ok(())
        }
        other => Err(format!("unsupported DXGI format: {}", other.0)),
    }
}
