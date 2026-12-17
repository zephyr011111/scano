use crate::PlatformError;
use scano_core::ipc::IpcCommand;
use std::path::Path;
use tokio::sync::mpsc::UnboundedSender;

#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(windows)]
pub use windows::*;

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::{
        fs, io::ErrorKind,
        os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt},
        path::PathBuf, time::Duration,
    };
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::{UnixListener, UnixStream}, time::timeout,
    };

    pub fn default_socket_path() -> PathBuf {
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|p| p.join("scano.sock"))
            .unwrap_or_else(|| PathBuf::from(format!("/tmp/scano-{}.sock", rustix::process::getuid().as_raw())))
    }

    pub struct IpcServer {
        listener: UnixListener,
        path: PathBuf,
        identity: (u64, u64),
    }

    fn identity(path: &Path) -> std::io::Result<(u64,u64)> {
        let meta = fs::symlink_metadata(path)?;
        if !meta.file_type().is_socket() || meta.uid() != rustix::process::geteuid().as_raw() {
            return Err(ErrorKind::PermissionDenied.into());
        }
        Ok((meta.dev(), meta.ino()))
    }

    impl Drop for IpcServer {
        fn drop(&mut self) {
            if identity(&self.path).ok() == Some(self.identity) {
                let _ = fs::remove_file(&self.path);
            }
        }
    }

    impl IpcServer {
        pub async fn bind(path: impl AsRef<Path>) -> Result<Self, PlatformError> {
            let path = std::path::absolute(path)?;
            let listener = match UnixListener::bind(&path) {
                Ok(listener) => listener,
                Err(e) if e.kind() == ErrorKind::AddrInUse => {
                    // Serialize stale socket recovery across concurrent starters.
                    // The abstract address disappears when the guard is dropped.
                    use std::os::{linux::net::SocketAddrExt, unix::net::{SocketAddr, UnixDatagram}};
                    let original = identity(&path)?;
                    let name = format!("scano-recover-{}-{}", original.0, original.1);
                    let address = SocketAddr::from_abstract_name(name.as_bytes())?;
                    let _guard = UnixDatagram::bind_addr(&address).map_err(|error| {
                        if error.kind() == ErrorKind::AddrInUse {
                            PlatformError::AlreadyRunning
                        } else {
                            PlatformError::Io(error)
                        }
                    })?;
                    match timeout(Duration::from_secs(1), UnixStream::connect(&path)).await {
                        Ok(Err(e)) if e.kind() == ErrorKind::ConnectionRefused => (),
                        Ok(Err(e)) => return Err(e.into()),
                        _ => return Err(PlatformError::AlreadyRunning),
                    }
                    if identity(&path)? != original {
                        return Err(PlatformError::AlreadyRunning);
                    }
                    fs::remove_file(&path)?;
                    UnixListener::bind(&path)?
                }
                Err(e) => return Err(e.into()),
            };
            let server = Self { identity: identity(&path)?, path, listener };
            fs::set_permissions(&server.path, fs::Permissions::from_mode(0o600))?;
            Ok(server)
        }

        pub async fn accept_loop(self, tx: UnboundedSender<IpcCommand>) -> Result<(), PlatformError> {
            loop {
                let (stream, _) = tokio::select! {
                    _ = tx.closed() => return Ok(()),
                    result = self.listener.accept() => result?,
                };
                if stream.peer_cred()?.uid() != rustix::process::geteuid().as_raw() {
                    continue;
                }
                // One bounded frame per connection. Empty liveness probes are harmless.
                let mut line = String::new();
                let mut reader = BufReader::new(stream.take(1024));
                if matches!(timeout(Duration::from_secs(1), reader.read_line(&mut line)).await, Ok(Ok(_)))
                    && line.ends_with('\n')
                    && let Ok(command) = IpcCommand::from_json_line(&line)
                    && tx.send(command).is_err() {
                    return Ok(());
                }
            }
        }
    }

    pub async fn send_command(path: impl AsRef<Path>, cmd: &IpcCommand) -> Result<(), PlatformError> {
        let mut stream = UnixStream::connect(path).await?;
        stream.write_all(cmd.to_json_line()?.as_bytes()).await?;
        stream.flush().await?;
        Ok(stream.shutdown().await?)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[tokio::test]
        async fn commands_and_single_instance() {
            use IpcCommand::*;
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("scano.sock");
            let server = IpcServer::bind(&path).await.unwrap();
            assert!(matches!(IpcServer::bind(&path).await, Err(PlatformError::AlreadyRunning)));
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let task = tokio::spawn(server.accept_loop(tx));
            for cmd in [CaptureTranslate, CaptureOcr, ToggleTextPopup, OpenSettings, Quit] {
                send_command(&path, &cmd).await.unwrap();
                assert_eq!(timeout(Duration::from_secs(2), rx.recv()).await.unwrap(), Some(cmd));
            }
            drop(rx);
            timeout(Duration::from_secs(2), task).await.unwrap().unwrap().unwrap();
            assert!(!path.exists());
        }

        #[tokio::test]
        async fn replaces_only_stale_sockets() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("scano.sock");
            drop(UnixListener::bind(&path).unwrap());
            assert!(path.exists());
            let server = IpcServer::bind(&path).await.unwrap();
            UnixStream::connect(&path).await.unwrap();
            drop(server);
            fs::write(&path, "keep").unwrap();
            assert!(IpcServer::bind(&path).await.is_err());
            assert_eq!(fs::read_to_string(path).unwrap(), "keep");
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{
        fs,
        io::ErrorKind,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
        time::{Duration, SystemTime, UNIX_EPOCH},
    };
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::{TcpListener, TcpStream},
        time::timeout,
    };

    pub fn default_socket_path() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.join("Scano").join("scano.ipc"))
            .unwrap_or_else(|| std::env::temp_dir().join("scano.ipc"))
    }

    fn generate_token() -> String {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let pid = std::process::id();
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        format!("{nanos:x}-{pid:x}-{seq:x}")
    }

    fn parse_record(content: &str) -> Option<(u16, &str)> {
        let (port_str, token) = content.trim().split_once(':')?;
        let port = port_str.parse::<u16>().ok()?;
        if token.is_empty() {
            return None;
        }
        Some((port, token))
    }

    pub struct IpcServer {
        listener: TcpListener,
        path: PathBuf,
        token: String,
        record: String,
    }

    impl Drop for IpcServer {
        fn drop(&mut self) {
            if fs::read_to_string(&self.path).ok().as_deref() == Some(self.record.as_str()) {
                let _ = fs::remove_file(&self.path);
            }
        }
    }

    impl IpcServer {
        pub async fn bind(path: impl AsRef<Path>) -> Result<Self, PlatformError> {
            let path = std::path::absolute(path)?;
            if let Ok(content) = fs::read_to_string(&path)
                && let Some((old_port, _)) = parse_record(&content)
                && matches!(
                    timeout(Duration::from_secs(1), TcpStream::connect(("127.0.0.1", old_port))).await,
                    Ok(Ok(_))
                )
            {
                return Err(PlatformError::AlreadyRunning);
            }
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
            let port = listener.local_addr()?.port();
            let token = generate_token();
            let record = format!("{port}:{token}");
            fs::write(&path, &record)?;
            Ok(Self { listener, path, token, record })
        }

        pub async fn accept_loop(self, tx: UnboundedSender<IpcCommand>) -> Result<(), PlatformError> {
            loop {
                let (stream, _) = tokio::select! {
                    _ = tx.closed() => return Ok(()),
                    result = self.listener.accept() => result?,
                };
                let mut line = String::new();
                let mut reader = BufReader::new(stream.take(2048));
                if matches!(timeout(Duration::from_secs(1), reader.read_line(&mut line)).await, Ok(Ok(_)))
                    && line.ends_with('\n')
                    && let Some((tok, json)) = line.split_once(' ')
                    && tok == self.token
                    && let Ok(command) = IpcCommand::from_json_line(json)
                    && tx.send(command).is_err()
                {
                    return Ok(());
                }
            }
        }
    }

    pub async fn send_command(path: impl AsRef<Path>, cmd: &IpcCommand) -> Result<(), PlatformError> {
        let content = fs::read_to_string(path)?;
        let (port, token) = parse_record(&content)
            .ok_or_else(|| std::io::Error::new(ErrorKind::InvalidData, "invalid ipc record"))?;
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await?;
        let payload = format!("{token} {}", cmd.to_json_line()?);
        stream.write_all(payload.as_bytes()).await?;
        stream.flush().await?;
        Ok(stream.shutdown().await?)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[tokio::test]
        async fn commands_and_single_instance() {
            use IpcCommand::*;
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("Scano").join("scano.ipc");
            let server = IpcServer::bind(&path).await.unwrap();
            assert!(matches!(IpcServer::bind(&path).await, Err(PlatformError::AlreadyRunning)));
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let task = tokio::spawn(server.accept_loop(tx));
            for cmd in [CaptureTranslate, CaptureOcr, ToggleTextPopup, OpenSettings, Quit] {
                send_command(&path, &cmd).await.unwrap();
                assert_eq!(timeout(Duration::from_secs(2), rx.recv()).await.unwrap(), Some(cmd));
            }
            drop(rx);
            timeout(Duration::from_secs(2), task).await.unwrap().unwrap().unwrap();
            assert!(!path.exists());
        }

        #[tokio::test]
        async fn replaces_stale_record_and_preserves_foreign_on_drop() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("scano.ipc");
            let temp_listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let stale_port = temp_listener.local_addr().unwrap().port();
            drop(temp_listener);
            fs::write(&path, format!("{stale_port}:stale-token")).unwrap();
            let server = IpcServer::bind(&path).await.unwrap();
            fs::write(&path, "other").unwrap();
            drop(server);
            assert_eq!(fs::read_to_string(&path).unwrap(), "other");
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub struct IpcServer;

#[cfg(not(any(target_os = "linux", windows)))]
impl IpcServer {
    pub async fn bind(_: impl AsRef<Path>) -> Result<Self, PlatformError> {
        Err(PlatformError::Unsupported)
    }
    pub async fn accept_loop(self, _: UnboundedSender<IpcCommand>) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported)
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub async fn send_command(_: impl AsRef<Path>, _: &IpcCommand) -> Result<(), PlatformError> {
    Err(PlatformError::Unsupported)
}
