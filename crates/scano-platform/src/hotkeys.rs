use crate::PlatformError;
use scano_core::ipc::IpcCommand;

const LINUX_SHORTCUT_SPECS: [(&str, &str); 3] = [
    ("capture", "截图翻译"),
    ("ocr", "截图识字"),
    ("translate", "文本翻译浮窗"),
];

fn format_exe_command(exe: &str, subcmd: &str) -> String {
    if exe.contains(char::is_whitespace) {
        format!("\"{exe}\" {subcmd}")
    } else {
        format!("{exe} {subcmd}")
    }
}

/// Each pair contains a display label and a copyable absolute-path shell command.
pub fn recommended_linux_commands() -> [(&'static str, String); 3] {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.into_os_string().into_string().ok())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "scano".into());
    LINUX_SHORTCUT_SPECS.map(|(subcmd, label)| (label, format_exe_command(&exe, subcmd)))
}

fn shortcut_id_to_command(id: &str) -> Option<IpcCommand> {
    match id {
        "capture" => Some(IpcCommand::CaptureTranslate),
        "ocr" => Some(IpcCommand::CaptureOcr),
        "translate" => Some(IpcCommand::ToggleTextPopup),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
mod linux_portal {
    use super::{LINUX_SHORTCUT_SPECS, PlatformError, shortcut_id_to_command};
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut, Shortcut};
    use futures_util::StreamExt;
    use scano_core::ipc::IpcCommand;
    use std::collections::HashMap;
    use std::sync::OnceLock;
    use tokio::sync::{mpsc, oneshot};

    type RebindReply = oneshot::Sender<Result<Vec<String>, PlatformError>>;
    static REBIND_TX: OnceLock<mpsc::UnboundedSender<RebindReply>> = OnceLock::new();

    fn default_shortcuts() -> [NewShortcut; 3] {
        LINUX_SHORTCUT_SPECS.map(|(id, label)| NewShortcut::new(id, label))
    }

    fn format_shortcuts(shortcuts: &[Shortcut]) -> Vec<String> {
        shortcuts
            .iter()
            .map(|s| {
                let trigger = s.trigger_description();
                if trigger.is_empty() {
                    s.id().to_owned()
                } else {
                    format!("{} ({trigger})", s.id())
                }
            })
            .collect()
    }

    async fn configure_or_bind<'a>(
        portal: &GlobalShortcuts<'a>,
        session: &mut ashpd::desktop::Session<'a, GlobalShortcuts<'a>>,
        is_bound: &mut bool,
    ) -> Result<Vec<String>, PlatformError> {
        let error = |e: ashpd::Error| PlatformError::Hotkeys(e.to_string());
        if *is_bound {
            // GlobalShortcuts v2 exposes ConfigureShortcuts to reopen the system
            // shortcut dialog for an already-bound session (GNOME 48+ / 51).
            let opts: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
            let v2_res = portal
                .call_method("ConfigureShortcuts", &(&*session, "", opts))
                .await;
            if v2_res.is_ok() {
                let listed = portal
                    .list_shortcuts(session)
                    .await
                    .map_err(error)?
                    .response()
                    .map_err(error)?;
                return Ok(format_shortcuts(listed.shortcuts()));
            }
            // Fallback for GlobalShortcuts v1 portals: recreate session and bind.
            let _ = session.close().await;
            *session = portal.create_session().await.map_err(error)?;
            *is_bound = false;
        }
        let shortcuts = default_shortcuts();
        let response = portal
            .bind_shortcuts(session, &shortcuts, None)
            .await
            .map_err(error)?
            .response()
            .map_err(error)?;
        let bound = format_shortcuts(response.shortcuts());
        if bound.is_empty() {
            return Err(PlatformError::Hotkeys("未授权任何快捷键".into()));
        }
        *is_bound = true;
        Ok(bound)
    }

    /// Runs a persistent XDG GlobalShortcuts listener in the background.
    ///
    /// - On startup, silently adopts any previously saved shortcuts without popping up a dialog.
    /// - Dispatches `Activated` events to `cmd_tx`.
    /// - Handles on-demand bind/configure requests from the Settings UI on the same session.
    pub async fn run_portal_shortcuts(cmd_tx: mpsc::UnboundedSender<IpcCommand>) {
        let (tx, mut rx) = mpsc::unbounded_channel::<RebindReply>();
        let _ = REBIND_TX.set(tx);

        let portal = match GlobalShortcuts::new().await {
            Ok(p) => p,
            Err(e) => {
                eprintln!("警告：Portal 全局快捷键不可用 {e}");
                while let Some(reply) = rx.recv().await {
                    let _ = reply.send(Err(PlatformError::Hotkeys(e.to_string())));
                }
                return;
            }
        };
        let mut session = match portal.create_session().await {
            Ok(s) => s,
            Err(e) => {
                eprintln!("警告：创建 Portal 快捷键会话失败 {e}");
                while let Some(reply) = rx.recv().await {
                    let _ = reply.send(Err(PlatformError::Hotkeys(e.to_string())));
                }
                return;
            }
        };

        // Silently bind existing saved shortcuts so previously configured bindings work
        // immediately on startup without prompting new users.
        let mut is_bound = false;
        if let Ok(req) = portal.list_shortcuts(&session).await
            && let Ok(resp) = req.response()
            && !resp.shortcuts().is_empty()
        {
            let shortcuts = default_shortcuts();
            if let Ok(bind_req) = portal.bind_shortcuts(&session, &shortcuts, None).await
                && bind_req.response().is_ok()
            {
                is_bound = true;
            }
        }

        let Ok(activated) = portal.receive_activated().await else {
            eprintln!("警告：无法订阅 Portal 快捷键 Activated 信号");
            return;
        };
        tokio::pin!(activated);

        loop {
            tokio::select! {
                _ = cmd_tx.closed() => break,
                maybe_ev = activated.next() => {
                    let Some(ev) = maybe_ev else { break };
                    if let Some(cmd) = shortcut_id_to_command(ev.shortcut_id())
                        && cmd_tx.send(cmd).is_err()
                    {
                        break;
                    }
                }
                maybe_reply = rx.recv() => {
                    let Some(reply) = maybe_reply else { break };
                    let result = configure_or_bind(&portal, &mut session, &mut is_bound).await;
                    let _ = reply.send(result);
                }
            }
        }
        let _ = session.close().await;
    }

    pub async fn try_register_default_portal_shortcuts() -> Result<Vec<String>, PlatformError> {
        if let Some(tx) = REBIND_TX.get() {
            let (reply_tx, reply_rx) = oneshot::channel();
            if tx.send(reply_tx).is_ok() {
                return reply_rx
                    .await
                    .map_err(|_| PlatformError::Hotkeys("Portal 快捷键监听已停止".into()))?;
            }
        }
        Err(PlatformError::Hotkeys("Portal 快捷键后台监听未启动".into()))
    }
}

#[cfg(target_os = "linux")]
pub use linux_portal::{run_portal_shortcuts, try_register_default_portal_shortcuts};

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

    #[test]
    fn formats_linux_commands_and_maps_portal_ids() {
        assert_eq!(
            format_exe_command("/home/air/Applications/Scano/scano", "capture"),
            "/home/air/Applications/Scano/scano capture"
        );
        assert_eq!(
            format_exe_command("/home/air/My Apps/scano", "ocr"),
            "\"/home/air/My Apps/scano\" ocr"
        );
        assert_eq!(shortcut_id_to_command("capture"), Some(IpcCommand::CaptureTranslate));
        assert_eq!(shortcut_id_to_command("ocr"), Some(IpcCommand::CaptureOcr));
        assert_eq!(shortcut_id_to_command("translate"), Some(IpcCommand::ToggleTextPopup));
        assert_eq!(shortcut_id_to_command("unknown"), None);
    }
}
