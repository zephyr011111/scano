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
