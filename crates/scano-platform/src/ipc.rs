use crate::PlatformError;
use scano_core::ipc::IpcCommand;
use std::path::Path;
use tokio::sync::mpsc::UnboundedSender;

// Keep the same inode across restarts. Unlinking a lock file can split
// concurrent starters between the old inode and its replacement.
#[cfg(any(target_os = "linux", windows))]
fn instance_lock(path: &Path) -> Result<std::fs::File, PlatformError> {
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    let mut options = std::fs::OpenOptions::new();
    options.create(true).read(true).write(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        options.mode(0o600);
        let file = options.open(&name)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.uid() != rustix::process::geteuid().as_raw()
            || std::fs::symlink_metadata(&name)?.is_symlink()
        {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into());
        }
        // File::try_lock uses flock on Linux.
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(std::fs::TryLockError::WouldBlock) => Err(PlatformError::AlreadyRunning),
            Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // CreateFileW with no sharing atomically excludes other opens and
        // deletion until the handle closes, including on process termination.
        match options.share_mode(0).open(name) {
            Ok(file) => Ok(file),
            Err(e) if e.raw_os_error() == Some(32) => Err(PlatformError::AlreadyRunning),
            Err(e) => Err(e.into()),
        }
    }
}

// A losing starter may arrive before the winner publishes its endpoint.
// Retry only connection setup, never a command whose write may have succeeded.
#[cfg(any(target_os = "linux", windows))]
async fn wait_for_endpoint<T, F: Future<Output = std::io::Result<T>>>(
    mut connect: impl FnMut() -> F,
) -> Result<T, PlatformError> {
    use std::{io::ErrorKind, time::Duration};
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        match tokio::time::timeout_at(deadline, connect()).await {
            Ok(Ok(value)) => return Ok(value),
            Ok(Err(e)) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused
                | ErrorKind::ConnectionReset | ErrorKind::TimedOut) => (),
            Ok(Err(e)) => return Err(e.into()),
            Err(_) => return Err(PlatformError::AlreadyRunning),
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
        if tokio::time::Instant::now() >= deadline {
            return Err(PlatformError::AlreadyRunning);
        }
    }
}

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
        listener: Option<std::os::unix::net::UnixListener>,
        path: PathBuf,
        identity: (u64, u64),
        _lock: fs::File,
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
            let lock = match instance_lock(&path) {
                Err(PlatformError::AlreadyRunning) => {
                    wait_for_endpoint(|| UnixStream::connect(&path)).await?;
                    return Err(PlatformError::AlreadyRunning);
                }
                result => result?,
            };
            let listener = match std::os::unix::net::UnixListener::bind(&path) {
                Ok(listener) => listener,
                Err(e) if e.kind() == ErrorKind::AddrInUse => {
                    let original = identity(&path)?;
                    match timeout(Duration::from_secs(1), UnixStream::connect(&path)).await {
                        Ok(Err(e)) if e.kind() == ErrorKind::ConnectionRefused => (),
                        Ok(Err(e)) => return Err(e.into()),
                        _ => return Err(PlatformError::AlreadyRunning),
                    }
                    if identity(&path)? != original {
                        return Err(PlatformError::AlreadyRunning);
                    }
                    fs::remove_file(&path)?;
                    std::os::unix::net::UnixListener::bind(&path)?
                }
                Err(e) => return Err(e.into()),
            };
            listener.set_nonblocking(true)?;
            let server = Self { identity: identity(&path)?, path, listener: Some(listener), _lock: lock };
            fs::set_permissions(&server.path, fs::Permissions::from_mode(0o600))?;
            Ok(server)
        }

        pub async fn accept_loop(mut self, tx: UnboundedSender<IpcCommand>) -> Result<(), PlatformError> {
            let listener = UnixListener::from_std(
                self.listener.take().ok_or_else(|| std::io::Error::from(ErrorKind::NotConnected))?,
            )?;
            loop {
                let (stream, _) = tokio::select! {
                    _ = tx.closed() => return Ok(()),
                    result = listener.accept() => match result {
                        Ok(connection) => connection,
                        // A transient accept failure must not release the
                        // instance lock while the tray is still running.
                        Err(_) => {
                            tokio::time::sleep(Duration::from_millis(50)).await;
                            continue;
                        }
                    },
                };
                if stream.peer_cred().map(|cred| cred.uid()).ok() != Some(rustix::process::geteuid().as_raw()) {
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
        listener: Option<std::net::TcpListener>,
        path: PathBuf,
        token: String,
        record: String,
        _lock: fs::File,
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
            let parent = path.parent().ok_or(ErrorKind::InvalidInput)
                .map_err(std::io::Error::from)?;
            fs::create_dir_all(parent)?;
            let lock = match instance_lock(&path) {
                Err(PlatformError::AlreadyRunning) => {
                    wait_for_endpoint(|| connect(&path)).await?;
                    return Err(PlatformError::AlreadyRunning);
                }
                result => result?,
            };
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
            listener.set_nonblocking(true)?;
            let port = listener.local_addr()?.port();
            let token = generate_token();
            let record = format!("{port}:{token}");
            use std::io::Write;
            let mut temp = tempfile::NamedTempFile::new_in(parent)?;
            temp.write_all(record.as_bytes())?;
            temp.persist(&path).map_err(|e| e.error)?;
            Ok(Self { listener: Some(listener), path, token, record, _lock: lock })
        }

        pub async fn accept_loop(mut self, tx: UnboundedSender<IpcCommand>) -> Result<(), PlatformError> {
            let listener = TcpListener::from_std(
                self.listener.take().ok_or_else(|| std::io::Error::from(ErrorKind::NotConnected))?,
            )?;
            loop {
                let (stream, _) = tokio::select! {
                    _ = tx.closed() => return Ok(()),
                    result = listener.accept() => match result {
                        Ok(connection) => connection,
                        // A transient accept failure must not release the
                        // instance lock while the tray is still running.
                        Err(_) => {
                            tokio::time::sleep(Duration::from_millis(50)).await;
                            continue;
                        }
                    },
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

    async fn connect(path: &Path) -> std::io::Result<(TcpStream, String)> {
        let content = fs::read_to_string(path)?;
        let (port, token) = parse_record(&content)
            .ok_or_else(|| std::io::Error::from(ErrorKind::ConnectionRefused))?;
        let stream = timeout(Duration::from_millis(300), TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)))
            .await.map_err(|_| std::io::Error::from(ErrorKind::ConnectionRefused))??;
        Ok((stream, token.to_owned()))
    }

    pub async fn send_command(path: impl AsRef<Path>, cmd: &IpcCommand) -> Result<(), PlatformError> {
        let (mut stream, token) = connect(path.as_ref()).await?;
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

#[cfg(all(test, any(target_os = "linux", windows)))]
mod startup_tests {
    use super::*;
    use std::{sync::Arc, time::Duration};
    use tokio::sync::{Barrier, mpsc};

    #[test]
    fn lock_excludes_concurrent_starters_until_drop() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scano.ipc");
        let barrier = std::sync::Barrier::new(16);
        let guards = std::thread::scope(|scope| {
            let tasks: Vec<_> = (0..16).map(|_| scope.spawn(|| {
                barrier.wait();
                match instance_lock(&path) {
                    Ok(guard) => Some(guard),
                    Err(PlatformError::AlreadyRunning) => None,
                    Err(e) => panic!("{e}"),
                }
            })).collect();
            tasks.into_iter().filter_map(|t| t.join().unwrap()).collect::<Vec<_>>()
        });
        assert_eq!(guards.len(), 1);
        drop(guards);
        instance_lock(&path).unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn simultaneous_launches_forward_to_one_server() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scano.ipc");
        const N: usize = 16;
        let barrier = Arc::new(Barrier::new(N));
        let mut tasks = Vec::new();
        for _ in 0..N {
            let barrier = barrier.clone();
            let path = path.clone();
            tasks.push(tokio::spawn(async move {
                barrier.wait().await;
                match IpcServer::bind(&path).await {
                    Ok(server) => Some(server),
                    Err(PlatformError::AlreadyRunning) => {
                        send_command(&path, &IpcCommand::OpenSettings).await.unwrap();
                        None
                    }
                    Err(e) => panic!("{e}"),
                }
            }));
        }
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut winner = None;
        for task in tasks {
            if let Some(server) = task.await.unwrap() {
                assert!(winner.is_none());
                winner = Some(tokio::spawn(server.accept_loop(tx.clone())));
            }
        }
        drop(tx);
        for _ in 1..N {
            assert_eq!(tokio::time::timeout(Duration::from_secs(3), rx.recv()).await.unwrap(),
                Some(IpcCommand::OpenSettings));
        }
        drop(rx);
        winner.unwrap().await.unwrap().unwrap();
        IpcServer::bind(&path).await.unwrap();
    }
}
