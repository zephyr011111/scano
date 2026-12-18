use crate::PlatformError;
#[cfg(target_os = "linux")]
use ashpd::desktop::{global_shortcuts::{GlobalShortcuts, NewShortcut}, Session};

/// Each pair contains a display label and a copyable shell command.
pub fn recommended_linux_commands() -> [(&'static str, &'static str); 3] {
    [("截图", "scano capture"), ("文字识别", "scano ocr"), ("截图翻译", "scano translate")]
}

/// Keep the session alive while listening for capture, ocr and translate on the portal.
#[cfg(target_os = "linux")]
pub async fn try_register_portal_shortcuts<'a>(
    portal: &GlobalShortcuts<'a>,
    active: &mut Option<Session<'a, GlobalShortcuts<'a>>>,
) -> Result<(), PlatformError> {
    let error = |e: ashpd::Error| PlatformError::Hotkeys(e.to_string());
    let session = portal.create_session().await.map_err(error)?;
    let shortcuts = recommended_linux_commands().map(|(label, command)| NewShortcut::new(command.trim_start_matches("scano "), label));
    let response = portal.bind_shortcuts(&session, &shortcuts, None).await.map_err(error)?.response().map_err(error)?;
    if response.shortcuts().is_empty() {
        return Err(PlatformError::Hotkeys("no shortcuts granted".into()));
    }
    *active = Some(session);
    Ok(())
}

/// Convenience helper to request default global shortcuts from the XDG Portal.
#[cfg(target_os = "linux")]
pub async fn try_register_default_portal_shortcuts() -> Result<Vec<String>, PlatformError> {
    let error = |e: ashpd::Error| PlatformError::Hotkeys(e.to_string());
    let portal = GlobalShortcuts::new().await.map_err(error)?;
    let session = portal.create_session().await.map_err(error)?;
    let shortcuts = recommended_linux_commands()
        .map(|(label, command)| NewShortcut::new(command.trim_start_matches("scano "), label));
    let response = portal
        .bind_shortcuts(&session, &shortcuts, None)
        .await
        .map_err(error)?
        .response()
        .map_err(error)?;
    let bound: Vec<String> = response
        .shortcuts()
        .iter()
        .map(|s| {
            let trigger = s.trigger_description();
            if trigger.is_empty() {
                s.id().to_owned()
            } else {
                format!("{} ({trigger})", s.id())
            }
        })
        .collect();
    if bound.is_empty() {
        return Err(PlatformError::Hotkeys("no shortcuts granted".into()));
    }
    Ok(bound)
}

/// Convenience helper to request default global shortcuts from the XDG Portal.
#[cfg(not(target_os = "linux"))]
pub async fn try_register_default_portal_shortcuts() -> Result<Vec<String>, PlatformError> {
    Err(PlatformError::Unsupported)
}

/// Normalizes user-entered hotkey strings (e.g. `Win+Shift+S` -> `SUPER+Shift+S`).
pub fn normalize_hotkey(raw: &str) -> String {
    raw.split('+')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| match t.to_ascii_uppercase().as_str() {
            "WIN" | "WINDOWS" | "META" => "SUPER",
            _ => t,
        })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(windows)]
pub struct WindowsHotkeyManager {
    manager: global_hotkey::GlobalHotKeyManager,
    registered: Vec<global_hotkey::hotkey::HotKey>,
    map: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<u32, scano_core::ipc::IpcCommand>>>,
}

#[cfg(windows)]
impl Drop for WindowsHotkeyManager {
    fn drop(&mut self) {
        if !self.registered.is_empty() {
            let _ = self.manager.unregister_all(&self.registered);
        }
    }
}

#[cfg(windows)]
impl WindowsHotkeyManager {
    /// Temporarily unregisters all hotkeys (e.g. while recording a new shortcut).
    pub fn pause(&mut self) {
        if !self.registered.is_empty() {
            let _ = self.manager.unregister_all(&self.registered);
            self.registered.clear();
        }
    }

    /// Replaces all active global hotkeys with those in `cfg`, returning human-readable errors.
    pub fn reload(&mut self, cfg: &scano_core::config::HotkeyConfig) -> Vec<String> {
        use global_hotkey::hotkey::HotKey;
        use scano_core::ipc::IpcCommand;
        use std::str::FromStr;

        if !self.registered.is_empty() {
            let _ = self.manager.unregister_all(&self.registered);
            self.registered.clear();
        }
        let mut next_map = std::collections::HashMap::new();
        let mut errors = Vec::new();
        for (label, raw, cmd) in [
            ("截图翻译", &cfg.capture_translate, IpcCommand::CaptureTranslate),
            ("截图 OCR", &cfg.capture_ocr, IpcCommand::CaptureOcr),
            ("文本浮窗", &cfg.text_popup, IpcCommand::ToggleTextPopup),
        ] {
            let normalized = normalize_hotkey(raw);
            if normalized.is_empty() {
                continue;
            }
            match HotKey::from_str(&normalized) {
                Ok(hk) => match self.manager.register(hk) {
                    Ok(()) => {
                        next_map.insert(hk.id(), cmd);
                        self.registered.push(hk);
                    }
                    Err(e) => errors.push(format!("{label} ({raw}) 注册失败：{e}")),
                },
                Err(e) => errors.push(format!("{label} ({raw}) 格式无效：{e}")),
            }
        }
        if let Ok(mut guard) = self.map.lock() {
            *guard = next_map;
        }
        errors
    }
}

/// Initializes the Windows global hotkey manager on the caller's thread.
///
/// Must be called on the thread running the Win32 message loop (the main `iced`/`winit` thread).
#[cfg(windows)]
pub fn init_hotkeys(
    tx: tokio::sync::mpsc::UnboundedSender<scano_core::ipc::IpcCommand>,
    cfg: &scano_core::config::HotkeyConfig,
) -> Result<(WindowsHotkeyManager, Vec<String>), PlatformError> {
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use std::sync::{Arc, Mutex};

    let manager = GlobalHotKeyManager::new().map_err(|e| PlatformError::Hotkeys(e.to_string()))?;
    let map = Arc::new(Mutex::new(std::collections::HashMap::new()));
    let cb_map = map.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.state == HotKeyState::Pressed
            && let Ok(guard) = cb_map.lock()
            && let Some(&cmd) = guard.get(&event.id)
        {
            let _ = tx.send(cmd);
        }
    }));
    let mut handle = WindowsHotkeyManager {
        manager,
        registered: Vec::new(),
        map,
    };
    let errors = handle.reload(cfg);
    Ok((handle, errors))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_hotkey_tokens() {
        assert_eq!(normalize_hotkey(" Alt + Q "), "Alt+Q");
        assert_eq!(normalize_hotkey("Win+Shift+S"), "SUPER+Shift+S");
        assert_eq!(normalize_hotkey("   "), "");
    }
}
