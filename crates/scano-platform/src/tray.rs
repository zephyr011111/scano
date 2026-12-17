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

#[cfg(any(target_os = "linux", windows))]
fn render_tray_rgba(size: usize) -> Vec<u8> {
    let mut rgba = vec![0u8; size * size * 4];
    if size == 0 {
        return rgba;
    }
    let scale = 24.0 / size as f32;
    let half = 11.5_f32;
    let radius = 5.0_f32;
    for y in 0..size {
        let py = (y as f32 + 0.5) * scale;
        let dy = (py - 12.0).abs() - (half - radius);
        for x in 0..size {
            let px = (x as f32 + 0.5) * scale;
            let dx = (px - 12.0).abs() - (half - radius);
            let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
            let inside = dx.max(dy).min(0.0);
            let dist = outside + inside - radius;
            let alpha = ((0.5 - dist).clamp(0.0, 1.0) * 255.0).round() as u8;
            if alpha == 0 {
                continue;
            }
            let in_corner_h = ((4.0..=6.0).contains(&py) || (18.0..=20.0).contains(&py))
                && ((4.0..=9.0).contains(&px) || (15.0..=20.0).contains(&px));
            let in_corner_v = ((4.0..=6.0).contains(&px) || (18.0..=20.0).contains(&px))
                && ((4.0..=9.0).contains(&py) || (15.0..=20.0).contains(&py));
            let in_top_bar = (8.0..=16.0).contains(&px) && (8.0..=10.0).contains(&py);
            let in_mid_bar = (7.0..=17.0).contains(&px) && (11.0..=13.0).contains(&py);
            let in_bot_bar = (9.0..=15.0).contains(&px) && (14.0..=16.0).contains(&py);

            let [r, g, b] = if in_top_bar || in_mid_bar || in_bot_bar {
                [255, 255, 255]
            } else if in_corner_h || in_corner_v {
                [56, 189, 248]
            } else if dist > -1.0 {
                [51, 65, 85]
            } else {
                [30, 41, 59]
            };
            let idx = (y * size + x) * 4;
            rgba[idx..idx + 4].copy_from_slice(&[r, g, b, alpha]);
        }
    }
    rgba
}

#[cfg(target_os = "linux")]
pub struct ScanoTray {
    tx: UnboundedSender<TrayAction>,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for ScanoTray {
    const MENU_ON_ACTIVATE: bool = true;
    fn id(&self) -> String { "scano".into() }
    fn title(&self) -> String { "Scano".into() }
    fn icon_name(&self) -> String { "scano".into() }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        const SIZE: usize = 24;
        let rgba = render_tray_rgba(SIZE);
        let mut data = Vec::with_capacity(rgba.len());
        for px in rgba.chunks_exact(4) {
            data.extend_from_slice(&[px[3], px[0], px[1], px[2]]);
        }
        vec![ksni::Icon {
            width: SIZE as i32,
            height: SIZE as i32,
            data,
        }]
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send(TrayAction::OpenSettings);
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
    ScanoTray { tx }.spawn().await.map_err(|e| PlatformError::Tray(e.to_string()))
}

#[cfg(windows)]
pub struct WindowsTrayHandle {
    _shutdown: tokio::sync::oneshot::Sender<()>,
}

#[cfg(windows)]
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<WindowsTrayHandle>();
};

#[cfg(windows)]
pub async fn spawn_tray(tx: UnboundedSender<TrayAction>) -> Result<WindowsTrayHandle, PlatformError> {
    use std::{collections::HashMap, time::Duration};
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuItem},
    };

    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel::<Result<(), String>>();
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();

    std::thread::Builder::new()
        .name("scano-tray".into())
        .spawn(move || {
            let init = (|| -> Result<(_, HashMap<_, TrayAction>), String> {
                let icon = Icon::from_rgba(render_tray_rgba(24), 24, 24)
                    .map_err(|e| e.to_string())?;
                let menu = Menu::new();
                let mut actions = HashMap::new();
                for (label, action) in [
                    ("截图翻译", TrayAction::CaptureTranslate),
                    ("截图识字", TrayAction::CaptureOcr),
                    ("切换文本翻译窗口", TrayAction::ToggleTextPopup),
                    ("设置", TrayAction::OpenSettings),
                    ("退出", TrayAction::Quit),
                ] {
                    let item = MenuItem::new(label, true, None);
                    actions.insert(item.id().clone(), action);
                    menu.append(&item).map_err(|e| e.to_string())?;
                }
                let tray_icon = TrayIconBuilder::new()
                    .with_tooltip("Scano")
                    .with_icon(icon)
                    .with_menu(Box::new(menu))
                    .with_menu_on_left_click(false)
                    .build()
                    .map_err(|e| e.to_string())?;
                Ok((tray_icon, actions))
            })();

            let (_tray_icon, actions) = match init {
                Ok(pair) => {
                    let _ = ready_tx.send(Ok(()));
                    pair
                }
                Err(err) => {
                    let _ = ready_tx.send(Err(err));
                    return;
                }
            };

            let menu_rx = MenuEvent::receiver();
            let tray_rx = TrayIconEvent::receiver();
            loop {
                while let Ok(event) = menu_rx.try_recv() {
                    if let Some(&action) = actions.get(event.id())
                        && tx.send(action).is_err()
                    {
                        return;
                    }
                }
                while let Ok(event) = tray_rx.try_recv() {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                        && tx.send(TrayAction::OpenSettings).is_err()
                    {
                        return;
                    }
                }
                if tx.is_closed()
                    || !matches!(
                        shutdown_rx.try_recv(),
                        Err(tokio::sync::oneshot::error::TryRecvError::Empty)
                    )
                {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        })
        .map_err(|e| PlatformError::Tray(e.to_string()))?;

    match ready_rx.await {
        Ok(Ok(())) => Ok(WindowsTrayHandle { _shutdown: shutdown_tx }),
        Ok(Err(e)) => Err(PlatformError::Tray(e)),
        Err(e) => Err(PlatformError::Tray(e.to_string())),
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub async fn spawn_tray(_: UnboundedSender<TrayAction>) -> Result<(), PlatformError> {
    Err(PlatformError::Unsupported)
}
