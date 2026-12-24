use crate::PlatformError;
use image::RgbaImage;

pub struct CapturedScreen {
    pub image: RgbaImage,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
}

impl CapturedScreen {
    fn new(image: RgbaImage, scale_factor: f32) -> Self {
        let (width, height) = image.dimensions();
        Self { image, width, height, scale_factor }
    }
}

fn capture_error(error: impl std::fmt::Display) -> PlatformError {
    PlatformError::Capture(error.to_string())
}

#[cfg(target_os = "linux")]
fn file_path(uri: &str) -> Result<std::path::PathBuf, PlatformError> {
    let url = url::Url::parse(uri).map_err(capture_error)?;
    if url.scheme() != "file" {
        return Err(capture_error("expected a local file URI"));
    }
    url.to_file_path().map_err(|_| capture_error("invalid local screenshot path"))
}

#[cfg(target_os = "linux")]
async fn portal_capture() -> Result<CapturedScreen, PlatformError> {
    use std::time::Duration;
    // Guard against xdg-desktop-portal-gnome occasionally stalling a non-interactive
    // Screenshot request (leaving the top-bar screen-sharing icon stuck and blocking
    // subsequent hotkey triggers). Explicitly close the D-Bus request on timeout so
    // GNOME immediately clears the indicator.
    let timeout = Duration::from_secs(6);
    let request = tokio::time::timeout(
        timeout,
        ashpd::desktop::screenshot::Screenshot::request()
            .interactive(false)
            .modal(false)
            .send(),
    )
    .await
    .map_err(|_| capture_error("Wayland 截图门户请求超时，请重试"))?
    .map_err(capture_error)?;

    let response = match request.response() {
        Ok(resp) => resp,
        Err(e) => {
            let _ = request.close().await;
            return Err(capture_error(e));
        }
    };
    let path = file_path(response.uri().as_str())?;
    tokio::task::spawn_blocking(move || {
        let decoded = image::open(&path);
        let cleanup = std::fs::remove_file(path);
        let image = decoded?.into_rgba8();
        cleanup?;
        // Portal screenshots may span outputs with different scales.
        Ok(CapturedScreen::new(image, 1.0))
    }).await?
}

#[cfg(target_os = "linux")]
fn x11_capture() -> Result<CapturedScreen, PlatformError> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt, ImageFormat, ImageOrder};

    let (conn, index) = x11rb::connect(None).map_err(capture_error)?;
    let setup = conn.setup();
    let screen = setup.roots.get(index).ok_or_else(|| capture_error("no X11 screen"))?;
    let (width, height) = (screen.width_in_pixels, screen.height_in_pixels);
    let reply = conn
        .get_image(ImageFormat::Z_PIXMAP, screen.root, 0, 0, width, height, !0)
        .map_err(capture_error)?
        .reply()
        .map_err(capture_error)?;
    let visual = screen.allowed_depths.iter()
        .flat_map(|depth| &depth.visuals)
        .find(|visual| visual.visual_id == reply.visual)
        .ok_or_else(|| capture_error("unknown X11 visual"))?;
    let format = setup.pixmap_formats.iter()
        .find(|format| format.depth == reply.depth)
        .ok_or_else(|| capture_error("unknown X11 pixmap format"))?;
    let masks = [visual.red_mask, visual.green_mask, visual.blue_mask];
    if masks.contains(&0) || !matches!(format.bits_per_pixel, 8 | 16 | 24 | 32)
        || !matches!(format.scanline_pad, 8 | 16 | 32)
    {
        return Err(capture_error("unsupported X11 pixel format"));
    }

    // ZPixmap rows are padded independently, even for packed 24-bit pixels.
    let bytes = usize::from(format.bits_per_pixel / 8);
    let pad = usize::from(format.scanline_pad / 8);
    let stride = (usize::from(width) * bytes).next_multiple_of(pad);
    let size = stride.checked_mul(usize::from(height))
        .ok_or_else(|| capture_error("X11 image too large"))?;
    if reply.data.len() < size {
        return Err(capture_error("truncated X11 image"));
    }
    let little_endian = setup.image_byte_order == ImageOrder::LSB_FIRST;
    let image = RgbaImage::from_fn(width.into(), height.into(), |x, y| {
        let offset = y as usize * stride + x as usize * bytes;
        let mut raw = [0; 4];
        raw[..bytes].copy_from_slice(&reply.data[offset..offset + bytes]);
        if !little_endian {
            raw[..bytes].reverse();
        }
        let pixel = u32::from_le_bytes(raw);
        let [r, g, b] = masks.map(|mask| {
            let shift = mask.trailing_zeros();
            let max = mask >> shift;
            let value = (pixel & mask) >> shift;
            ((u64::from(value) * 255 + u64::from(max / 2)) / u64::from(max)) as u8
        });
        image::Rgba([r, g, b, 255])
    });
    Ok(CapturedScreen::new(image, 1.0))
}

pub async fn capture_screen() -> Result<CapturedScreen, PlatformError> {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return portal_capture().await;
    }
    #[cfg(target_os = "linux")]
    return tokio::task::spawn_blocking(x11_capture).await?;
    #[cfg(windows)]
    return tokio::task::spawn_blocking(|| {
        let screen = scano_win::capture::capture_primary().map_err(capture_error)?;
        let image = RgbaImage::from_raw(screen.width, screen.height, screen.rgba)
            .ok_or_else(|| capture_error("captured RGBA buffer size mismatch"))?;
        Ok(CapturedScreen::new(image, screen.scale_factor))
    })
    .await?;
    #[cfg(not(any(target_os = "linux", windows)))]
    Err(PlatformError::Unsupported)
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn portal_paths() {
    use std::path::Path;
    assert_eq!(file_path("file:///tmp/a%20%E4%B8%AD%E6%96%87%23.png").unwrap(),
        Path::new("/tmp/a 中文#.png"));
    assert!(file_path("https://example.org/a.png").is_err());
    assert!(file_path("file://remote/tmp/a.png").is_err());
}
