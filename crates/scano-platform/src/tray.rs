use crate::PlatformError;
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    CaptureTranslate,
    CaptureOcr,
    ToggleTextPopup,
    OpenSettings,
    Quit,
}

const APP_ICON_ICO: &[u8] = include_bytes!("../../../assets/scano.ico");

/// Decodes and caches the canonical application icon (`assets/scano.ico`) into RGBA pixels
/// at the requested square size so exe, taskbar preview, and tray icons stay identical
/// without repeating ICO decoding + Lanczos3 resizing on every window open.
pub fn app_icon_rgba(size: u32) -> Option<(Vec<u8>, u32, u32)> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<u32, (Vec<u8>, u32, u32)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(hit) = guard.get(&size)
    {
        return Some(hit.clone());
    }
    let img = image::load_from_memory_with_format(APP_ICON_ICO, image::ImageFormat::Ico).ok()?;
    let resized = if img.width() == size && img.height() == size {
        img.to_rgba8()
    } else {
        image::imageops::resize(&img.to_rgba8(), size, size, image::imageops::FilterType::Lanczos3)
    };
    let entry = (resized.width(), resized.height());
    let value = (resized.into_raw(), entry.0, entry.1);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(size, value.clone());
    }
    Some(value)
}

#[cfg(target_os = "linux")]
pub struct ScanoTray {
    tx: UnboundedSender<TrayAction>,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for ScanoTray {
    const MENU_ON_ACTIVATE: bool = false;
    fn id(&self) -> String { "scano".into() }
    fn title(&self) -> String { "Scano".into() }
    fn icon_name(&self) -> String { "scano".into() }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let Some((rgba, w, h)) = app_icon_rgba(32) else {
            return Vec::new();
        };
        let mut data = Vec::with_capacity(rgba.len());
        for px in rgba.chunks_exact(4) {
            data.extend_from_slice(&[px[3], px[0], px[1], px[2]]);
        }
        vec![ksni::Icon {
            width: w as i32,
            height: h as i32,
            data,
        }]
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send(TrayAction::ToggleTextPopup);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use TrayAction::*;
        [
            ("截图翻译", CaptureTranslate),
            ("截图识字", CaptureOcr),
            ("切换文本翻译窗口", ToggleTextPopup),
            ("设置", OpenSettings),
            ("退出", Quit),
        ].into_iter().map(|(label, action)| ksni::menu::StandardItem {
            label: label.into(),
            activate: Box::new(move |tray: &mut Self| {
                let _ = tray.tx.send(action);
            }),
            ..Default::default()
        }.into()).collect()
    }
}

#[cfg(target_os = "linux")]
pub async fn spawn_tray(tx: UnboundedSender<TrayAction>) -> Result<ksni::Handle<ScanoTray>, PlatformError> {
    use ksni::TrayMethods;
    // Stay subscribed to StatusNotifierWatcher even when started during screen lock
    // or before GNOME finishes enabling AppIndicator on login.
    ScanoTray { tx }
        .assume_sni_available(true)
        .spawn()
        .await
        .map_err(|e| PlatformError::Tray(e.to_string()))
}

#[cfg(windows)]
pub struct WindowsTrayHandle {
    _icon: tray_icon::TrayIcon,
}

/// Initializes the Windows tray icon on the caller's thread.
///
/// Must be called on the thread running the Win32 message loop (e.g. the
/// `winit`/`iced` main thread) after `EventLoop` creation; otherwise the
/// hidden `HWND` owned by `tray-icon` never dispatches click or menu messages.
#[cfg(windows)]
pub fn init_tray(tx: UnboundedSender<TrayAction>) -> Result<WindowsTrayHandle, PlatformError> {
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuItem},
    };

    let (rgba, w, h) = app_icon_rgba(32)
        .ok_or_else(|| PlatformError::Tray("无法解码应用图标".into()))?;
    let icon = Icon::from_rgba(rgba, w, h)
        .map_err(|e| PlatformError::Tray(e.to_string()))?;
    let menu = Menu::new();
    for (id, label) in [
        ("capture", "截图翻译"),
        ("ocr", "截图识字"),
        ("popup", "切换文本翻译窗口"),
        ("settings", "设置"),
        ("quit", "退出"),
    ] {
        let item = MenuItem::with_id(id, label, true, None);
        menu.append(&item)
            .map_err(|e| PlatformError::Tray(e.to_string()))?;
    }

    let menu_tx = tx.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let action = match event.id().0.as_str() {
            "capture" => TrayAction::CaptureTranslate,
            "ocr" => TrayAction::CaptureOcr,
            "popup" => TrayAction::ToggleTextPopup,
            "settings" => TrayAction::OpenSettings,
            "quit" => TrayAction::Quit,
            _ => return,
        };
        let _ = menu_tx.send(action);
    }));

    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            let _ = tx.send(TrayAction::ToggleTextPopup);
        }
    }));

    let tray_icon = TrayIconBuilder::new()
        .with_tooltip("Scano")
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .map_err(|e| PlatformError::Tray(e.to_string()))?;

    Ok(WindowsTrayHandle { _icon: tray_icon })
}

#[cfg(not(any(target_os = "linux", windows)))]
pub async fn spawn_tray(_: UnboundedSender<TrayAction>) -> Result<(), PlatformError> {
    Err(PlatformError::Unsupported)
}
