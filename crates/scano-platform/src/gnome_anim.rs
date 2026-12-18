//! Suppress GNOME Shell / Mutter window open/close animations strictly for the
//! lifetime of a screenshot/overlay session, using the same `org.gnome.Mutter.ScreenCast`
//! `disable-animations` session pattern as `Netflate/LumineCapture` (MIT OR Apache-2.0).
//!
//! No `gsettings` keys are touched, no screen stream is attached (so no recording dot
//! appears), and Mutter automatically ends the session if our D-Bus connection drops.

use std::collections::HashMap;
use zbus::{
    Connection, proxy,
    zvariant::{OwnedObjectPath, Value},
};

#[proxy(
    interface = "org.gnome.Mutter.ScreenCast",
    default_service = "org.gnome.Mutter.ScreenCast",
    default_path = "/org/gnome/Mutter/ScreenCast"
)]
trait ScreenCast {
    fn create_session(
        &self,
        properties: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<OwnedObjectPath>;
}

#[proxy(
    interface = "org.gnome.Mutter.ScreenCast.Session",
    default_service = "org.gnome.Mutter.ScreenCast"
)]
trait Session {
    fn start(&self) -> zbus::Result<()>;
    fn stop(&self) -> zbus::Result<()>;
}

/// Active Mutter ScreenCast session that temporarily disables compositor animations.
pub struct MutterAnimGuard {
    session: SessionProxy<'static>,
}

impl std::fmt::Debug for MutterAnimGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MutterAnimGuard").finish_non_exhaustive()
    }
}

impl MutterAnimGuard {
    /// Attempts to start an animation-suppressing session on GNOME Mutter.
    /// Returns `None` silently on non-Wayland or non-GNOME desktops, or on error.
    pub async fn acquire() -> Option<Self> {
        if std::env::var_os("WAYLAND_DISPLAY").is_none() {
            return None;
        }
        let conn = Connection::session().await.ok()?;
        let props = HashMap::from([("disable-animations", Value::Bool(true))]);
        let path = ScreenCastProxy::new(&conn)
            .await
            .ok()?
            .create_session(props)
            .await
            .ok()?;
        let session = SessionProxy::builder(&conn)
            .path(path)
            .ok()?
            .build()
            .await
            .ok()?;
        if session.start().await.is_err() {
            let _ = session.stop().await;
            return None;
        }
        Some(Self { session })
    }

    /// Stops the session so GNOME Shell immediately resumes normal animations.
    pub async fn release(self) {
        let _ = self.session.stop().await;
    }
}
