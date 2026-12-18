#![forbid(unsafe_code)]

pub mod autostart;
pub mod capture;
pub mod clipboard;
pub mod desktop;
#[cfg(target_os = "linux")]
pub mod gnome_anim;
pub mod hotkeys;
pub mod ipc;
pub mod secrets;
pub mod tray;
pub mod tts;

#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("Scano is already running")]
    AlreadyRunning,
    #[error("global shortcuts unavailable: {0}")]
    Hotkeys(String),
    #[error("unsupported platform operation")]
    Unsupported,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Clipboard(#[from] arboard::Error),
    #[error(transparent)]
    Image(#[from] image::ImageError),
    #[error(transparent)]
    Task(#[from] tokio::task::JoinError),
    #[error("screen capture failed: {0}")]
    Capture(String),
    #[error("tray unavailable: {0}")]
    Tray(String),
    #[error("TTS failed: {0}")]
    Tts(String),
}
