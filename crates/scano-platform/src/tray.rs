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

#[cfg(target_os = "linux")]
pub struct ScanoTray {
    tx: UnboundedSender<TrayAction>,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for ScanoTray {
    const MENU_ON_ACTIVATE: bool = true;
    fn id(&self) -> String { "scano".into() }
    fn title(&self) -> String { "Scano".into() }
    fn icon_name(&self) -> String { "camera-photo".into() }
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
fn build_tray_icon_rgba() -> Vec<u8> {
    const SIZE: usize = 16;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let idx = (y * SIZE + x) * 4;
            let border = x == 0 || y == 0 || x == SIZE - 1 || y == SIZE - 1;
            let corner = (x == 0 || x == SIZE - 1) && (y == 0 || y == SIZE - 1);
            let inner_frame = (x == 3 || x == SIZE - 4) && (3..=SIZE - 4).contains(&y)
                || (y == 3 || y == SIZE - 4) && (3..=SIZE - 4).contains(&x);
            let center_dot = (6..=9).contains(&x) && (6..=9).contains(&y);
            let pixel = if corner {
                [0, 0, 0, 0]
            } else if inner_frame || center_dot {
                [255, 255, 255, 255]
            } else if border {
                [28, 92, 184, 255]
            } else {
                [46, 125, 233, 255]
            };
            rgba[idx..idx + 4].copy_from_slice(&pixel);
        }
    }
    rgba
}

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
                let icon = Icon::from_rgba(build_tray_icon_rgba(), 16, 16)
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
