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

#[cfg(not(target_os = "linux"))]
pub async fn spawn_tray(_: UnboundedSender<TrayAction>) -> Result<(), PlatformError> {
    Err(PlatformError::Unsupported)
}
