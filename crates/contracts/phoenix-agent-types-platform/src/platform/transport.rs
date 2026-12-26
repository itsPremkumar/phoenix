use std::future::Future;
use std::path::Path;
use std::pin::Pin;

#[cfg(any(target_os = "linux", windows))]
use anyhow::Context;
use anyhow::Result;

pub trait TransportStream: Send + Sync {
    fn split(self: Box<Self>) -> (Box<dyn AsyncReadHalf>, Box<dyn AsyncWriteHalf>);
}

pub trait AsyncReadHalf: tokio::io::AsyncRead + Unpin + Send {}
impl<T> AsyncReadHalf for T where T: tokio::io::AsyncRead + Unpin + Send {}

pub trait AsyncWriteHalf: tokio::io::AsyncWrite + Unpin + Send {}
impl<T> AsyncWriteHalf for T where T: tokio::io::AsyncWrite + Unpin + Send {}

#[cfg(unix)]
impl TransportStream for tokio::net::UnixStream {
    fn split(self: Box<Self>) -> (Box<dyn AsyncReadHalf>, Box<dyn AsyncWriteHalf>) {
        let (reader, writer) = tokio::net::UnixStream::into_split(*self);
        (Box::new(reader), Box::new(writer))
    }
}

pub type AcceptFuture<'a> =
    Pin<Box<dyn Future<Output = std::io::Result<Box<dyn TransportStream>>> + Send + 'a>>;

pub trait TransportListener: Send + Sync {
    fn accept(&self) -> AcceptFuture<'_>;
}

#[cfg(unix)]
impl TransportListener for tokio::net::UnixListener {
    fn accept(&self) -> AcceptFuture<'_> {
        Box::pin(async move {
            let (stream, _address) = self.accept().await?;
            let stream: Box<dyn TransportStream> = Box::new(stream);
            Ok(stream)
        })
    }
}

#[cfg(unix)]
const MAX_SUN_PATH: usize =
    size_of::<libc::sockaddr_un>() - std::mem::offset_of!(libc::sockaddr_un, sun_path) - 1;

#[cfg(unix)]
#[derive(Debug)]
pub struct UnixSocketAddress {
    address: std::path::PathBuf,
    _dir: Option<std::fs::File>,
}

#[cfg(unix)]
impl UnixSocketAddress {
    fn effective(&self) -> &Path {
        &self.address
    }

    fn new(path: &Path) -> Result<Self> {
        if path.as_os_str().len() <= MAX_SUN_PATH {
            return Ok(Self {
                address: path.to_path_buf(),
                _dir: None,
            });
        }
        #[cfg(target_os = "linux")]
        {
            let (address, dir) = Self::through_dir_fd(path)?;
            Ok(Self {
                address,
                _dir: Some(dir),
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            anyhow::bail!(
                "AF_UNIX socket path exceeds the {MAX_SUN_PATH}-byte limit: {}",
                path.display()
            )
        }
    }

    #[cfg(target_os = "linux")]
    fn through_dir_fd(path: &Path) -> Result<(std::path::PathBuf, std::fs::File)> {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::OpenOptionsExt;
        const O_PATH: i32 = 0o200_000;
        let name = path
            .file_name()
            .ok_or_else(|| anyhow::anyhow!("socket path has no file name: {}", path.display()))?;
        let parent = path.parent().ok_or_else(|| {
            anyhow::anyhow!("socket path has no parent directory: {}", path.display())
        })?;
        let dir = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(O_PATH)
            .open(parent)
            .with_context(|| format!("open socket directory {}", parent.display()))?;
        let address = std::path::PathBuf::from(format!(
            "/proc/self/fd/{}/{}",
            dir.as_raw_fd(),
            name.to_string_lossy()
        ));
        if address.as_os_str().len() > MAX_SUN_PATH {
            anyhow::bail!(
                "AF_UNIX socket path exceeds the {MAX_SUN_PATH}-byte limit: {}",
                path.display()
            );
        }
        Ok((address, dir))
    }
}

#[cfg(unix)]
/// # Errors
///
/// Returns an error when the socket address cannot be represented or the
/// listener cannot be bound.
pub async fn bind_transport(path: &Path) -> Result<Box<dyn TransportListener>> {
    let address = UnixSocketAddress::new(path)?;
    let listener = tokio::net::UnixListener::bind(address.effective())?;
    Ok(Box::new(listener))
}

#[cfg(unix)]
/// # Errors
///
/// Returns an error when the socket address cannot be represented or the
/// connection fails.
pub async fn connect_transport(path: &Path) -> Result<Box<dyn TransportStream>> {
    let address = UnixSocketAddress::new(path)?;
    let stream = tokio::net::UnixStream::connect(address.effective()).await?;
    Ok(Box::new(stream))
}

#[cfg(unix)]
#[must_use]
pub fn unix_listener_definitely_closed(path: &Path) -> bool {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        false
    }
    #[cfg(target_os = "linux")]
    {
        let Ok(effective) = UnixSocketAddress::new(path) else {
            return false;
        };
        let Ok(address) = socket2::SockAddr::unix(effective.effective()) else {
            return false;
        };
        let Ok(socket) = socket2::Socket::new(socket2::Domain::UNIX, socket2::Type::STREAM, None)
        else {
            return false;
        };
        if socket.set_nonblocking(true).is_err() {
            return false;
        }
        matches!(
            socket.connect(&address),
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused
        )
    }
}

#[cfg(windows)]
impl TransportListener for super::windows_pipe::NamedPipeListener {
    fn accept(&self) -> AcceptFuture<'_> {
        Box::pin(async move {
            let server = self.accept().await?;
            let stream: Box<dyn TransportStream> = Box::new(server);
            Ok(stream)
        })
    }
}

#[cfg(windows)]
impl TransportStream for tokio::net::windows::named_pipe::NamedPipeServer {
    fn split(self: Box<Self>) -> (Box<dyn AsyncReadHalf>, Box<dyn AsyncWriteHalf>) {
        let (reader, writer) = tokio::io::split(*self);
        (Box::new(reader), Box::new(writer))
    }
}

#[cfg(windows)]
impl TransportStream for tokio::net::windows::named_pipe::NamedPipeClient {
    fn split(self: Box<Self>) -> (Box<dyn AsyncReadHalf>, Box<dyn AsyncWriteHalf>) {
        let (reader, writer) = tokio::io::split(*self);
        (Box::new(reader), Box::new(writer))
    }
}

#[cfg(windows)]
fn pipe_name(path: &Path) -> Result<String> {
    let raw = path
        .to_str()
        .with_context(|| format!("pipe name is not UTF-8: {}", path.display()))?;
    if is_pipe_path(&raw.to_ascii_lowercase()) {
        return Ok(raw.to_string());
    }
    let absolute = if path.is_relative() {
        std::env::current_dir()
            .with_context(|| format!("resolve the relative socket path {}", path.display()))?
            .join(path)
    } else {
        path.to_path_buf()
    };
    let normalized = absolute
        .to_str()
        .with_context(|| format!("pipe name is not UTF-8: {}", absolute.display()))?
        .to_ascii_lowercase();
    Ok(format!(
        r"\\.\pipe\phoenix-agent-explicit-{:016x}",
        fnv1a64(&normalized)
    ))
}

#[cfg(windows)]
fn is_pipe_path(raw: &str) -> bool {
    if raw.starts_with(r"\\.\pipe\") || raw.starts_with(r"\\?\pipe\") {
        return true;
    }
    raw.strip_prefix(r"\\")
        .and_then(|rest| rest.split_once(['\\', '/']))
        .is_some_and(|(server, tail)| {
            !server.is_empty() && tail.split(['\\', '/']).next() == Some("pipe")
        })
}

#[cfg(windows)]
fn fnv1a64(bytes: &str) -> u64 {
    bytes.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(windows)]
/// # Errors
///
/// Returns an error when the pipe name cannot be derived from `path` or the
/// listener cannot be bound.
pub async fn bind_transport(path: &Path) -> Result<Box<dyn TransportListener>> {
    let name = pipe_name(path)?;
    let listener = super::windows_pipe::NamedPipeListener::bind(&name)?;
    Ok(Box::new(listener))
}

#[cfg(windows)]
/// # Errors
///
/// Returns an error when the pipe name cannot be derived from `path` or the
/// client cannot connect to the pipe.
pub async fn connect_transport(path: &Path) -> Result<Box<dyn TransportStream>> {
    let name = pipe_name(path)?;
    let client = super::windows_pipe::connect(&name).await?;
    Ok(Box::new(client))
}

pub trait BlockingTransportStream:
    std::fmt::Debug + std::io::Read + std::io::Write + Send + Sync
{
    /// # Errors
    ///
    /// Returns the OS error when the underlying stream cannot be duplicated.
    fn try_clone_box(&self) -> std::io::Result<Box<dyn BlockingTransportStream>>;
    /// # Errors
    ///
    /// Returns the OS error when the read timeout cannot be applied.
    fn set_read_timeout(&self, timeout: std::time::Duration) -> std::io::Result<()>;
}

#[cfg(unix)]
impl BlockingTransportStream for std::os::unix::net::UnixStream {
    fn try_clone_box(&self) -> std::io::Result<Box<dyn BlockingTransportStream>> {
        Ok(Box::new(self.try_clone()?))
    }

    fn set_read_timeout(&self, timeout: std::time::Duration) -> std::io::Result<()> {
        std::os::unix::net::UnixStream::set_read_timeout(self, Some(timeout))
    }
}

#[cfg(unix)]
/// # Errors
///
/// Returns an error when `path` is not a valid Unix socket address or the
/// connection fails.
pub fn connect_blocking(path: &Path) -> std::io::Result<Box<dyn BlockingTransportStream>> {
    let address = UnixSocketAddress::new(path).map_err(std::io::Error::other)?;
    let stream = std::os::unix::net::UnixStream::connect(address.effective())?;
    Ok(Box::new(stream))
}

#[cfg(windows)]
/// # Errors
///
/// Returns an error when the pipe name cannot be derived from `path` or the
/// blocking client cannot connect.
pub fn connect_blocking(path: &Path) -> std::io::Result<Box<dyn BlockingTransportStream>> {
    let name = pipe_name(path).map_err(std::io::Error::other)?;
    let client = super::windows_pipe::BlockingPipeClient::connect(&name)?;
    Ok(Box::new(client))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    use std::os::unix::fs::FileTypeExt;

    fn dir_of_exact_len(tag: &str, target: usize) -> Option<std::path::PathBuf> {
        let tag = format!("pa-transport-sun-path-{tag}");
        let base = std::env::temp_dir().join(&tag);
        let base = if base.as_os_str().len() + 21 <= target {
            base
        } else {
            Path::new("/tmp").join(&tag)
        };
        let mut dir = base;
        while dir.as_os_str().len() + 22 <= target {
            dir = dir.join("d".repeat(20));
        }
        let pad = target.checked_sub(dir.as_os_str().len() + 1)?;
        dir = dir.join("d".repeat(pad));
        assert_eq!(dir.as_os_str().len(), target);
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir)
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn over_limit_paths_bind_connect_and_land_in_place() {
        use tokio::io::AsyncReadExt;
        let dir = dir_of_exact_len("roundtrip", 120).expect("deep dir for the roundtrip case");
        let socket = dir.join("worker-test.sock");
        drop(std::fs::remove_file(&socket));
        assert!(socket.as_os_str().len() > MAX_SUN_PATH);

        bind_transport(&socket)
            .await
            .expect("bind through the limit");
        assert!(std::fs::symlink_metadata(&socket)
            .expect("socket file at the original deep path")
            .file_type()
            .is_socket());
        assert!(bind_transport(&socket).await.is_err());
        std::fs::remove_file(&socket).expect("cleanup for rebind");

        let listener =
            tokio::net::UnixListener::bind(UnixSocketAddress::new(&socket).unwrap().effective())
                .expect("rebind address");
        let connect_path = socket.clone();
        let connect = tokio::spawn(async move {
            connect_transport(&connect_path)
                .await
                .expect("connect through the limit")
        });
        let (server, _) = listener.accept().await.expect("accept");
        let client = connect.await.expect("client task");
        let (mut reader, _writer) = client.split();
        server.writable().await.expect("server writable");
        server.try_write(b"ping").expect("server write");
        let mut buf = [0u8; 4];
        reader.read_exact(&mut buf).await.expect("client read");
        assert_eq!(&buf, b"ping");
        drop(std::fs::remove_file(&socket));
    }

    #[tokio::test]
    async fn paths_at_the_limit_bind_directly() {
        let dir = dir_of_exact_len("boundary", 96).expect("deep dir for the boundary case");
        let name = "x".repeat(MAX_SUN_PATH - dir.as_os_str().len() - 1);
        let socket = dir.join(name);
        assert_eq!(socket.as_os_str().len(), MAX_SUN_PATH);
        bind_transport(&socket)
            .await
            .expect("bind at exactly the limit");
        drop(std::fs::remove_file(&socket));
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn paths_one_byte_over_the_native_limit_are_rejected_with_context() {
        let path = std::path::PathBuf::from(format!("/{}", "x".repeat(MAX_SUN_PATH)));
        let error = UnixSocketAddress::new(&path)
            .err()
            .expect("over native limit");
        assert_eq!(
            error.to_string(),
            format!(
                "AF_UNIX socket path exceeds the {MAX_SUN_PATH}-byte limit: {}",
                path.display()
            )
        );
    }

    #[tokio::test]
    async fn over_limit_paths_without_a_short_name_error_clearly() {
        let dir = dir_of_exact_len("toolong", 120).expect("deep dir for the too-long case");
        let socket = dir.join("n".repeat(120));
        assert!(socket.as_os_str().len() > MAX_SUN_PATH);
        let error = bind_transport(&socket)
            .await
            .err()
            .expect("no short address exists");
        assert!(error.to_string().contains("exceeds"), "{error}");
        drop(std::fs::remove_dir_all(&dir));
    }
}

#[cfg(all(test, windows))]
mod pipe_name_tests {
    use super::{fnv1a64, pipe_name};
    use std::path::Path;

    #[test]
    fn pipe_namespace_names_pass_through_unchanged() {
        let fixed = Path::new(r"\\.\pipe\phoenix-agent-daemon");
        assert_eq!(pipe_name(fixed).unwrap(), r"\\.\pipe\phoenix-agent-daemon");
        let worker = Path::new(r"\\.\pipe\phoenix-agent-worker-abc123-0123456789ab");
        assert_eq!(
            pipe_name(worker).unwrap(),
            r"\\.\pipe\phoenix-agent-worker-abc123-0123456789ab"
        );
    }

    #[test]
    fn explicit_file_paths_derive_the_same_pipe_on_both_sides() {
        let socket = Path::new(r"C:\Users\runner\AppData\Local\Temp\.tmpacp\daemon.sock");
        let a = pipe_name(socket).expect("derives");
        let b = pipe_name(socket).expect("derives again");
        assert_eq!(a, b, "the derivation is deterministic");
        assert!(a.starts_with(r"\\.\pipe\phoenix-agent-explicit-"), "{a}");
    }

    #[test]
    fn distinct_paths_derive_distinct_pipes() {
        let a = pipe_name(Path::new(r"C:\tmp\one\daemon.sock")).expect("derives");
        let b = pipe_name(Path::new(r"C:\tmp\two\daemon.sock")).expect("derives");
        assert_ne!(a, b);
    }

    #[test]
    fn fnv1a64_is_stable() {
        assert_eq!(fnv1a64("a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn pipe_paths_match_case_insensitively_and_remote_forms_pass_through() {
        let upper = Path::new(r"\\.\PIPE\phoenix-agent-daemon");
        assert_eq!(pipe_name(upper).unwrap(), r"\\.\PIPE\phoenix-agent-daemon");
        let remote = Path::new(r"\\fileserver\pipe\phoenix-agent");
        assert_eq!(
            pipe_name(remote).unwrap(),
            r"\\fileserver\pipe\phoenix-agent"
        );
    }

    #[test]
    fn equivalent_path_spellings_derive_the_same_pipe() {
        let a = pipe_name(Path::new(r"C:\Temp\daemon.sock")).expect("derives");
        let b = pipe_name(Path::new(r"c:\temp\DAEMON.SOCK")).expect("derives");
        assert_eq!(a, b, "case is normalized before hashing");
    }

    #[test]
    fn relative_paths_derive_per_working_directory() {
        use std::sync::Mutex;
        static CWD_LOCK: Mutex<()> = Mutex::new(());
        let _lock = CWD_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _guard = CwdGuard::capture().expect("current dir");
        let first = tempfile_dir().expect("create the cwd pin dir");
        std::env::set_current_dir(&first).expect("chdir first");
        let here = pipe_name(Path::new("daemon.sock")).expect("derives");
        let second = tempfile_dir().expect("create the cwd pin dir");
        std::env::set_current_dir(&second).expect("chdir second");
        let elsewhere = pipe_name(Path::new("daemon.sock")).expect("derives");
        assert_ne!(
            here, elsewhere,
            "the same relative name derives per working directory"
        );
        assert!(
            here.starts_with(r"\\.\pipe\phoenix-agent-explicit-"),
            "{here}"
        );
    }

    struct CwdGuard(std::path::PathBuf);

    impl CwdGuard {
        fn capture() -> Option<Self> {
            Some(Self(std::env::current_dir().ok()?))
        }
    }

    impl Drop for CwdGuard {
        fn drop(&mut self) {
            drop(std::env::set_current_dir(&self.0));
        }
    }

    fn tempfile_dir() -> Option<std::path::PathBuf> {
        let dir = std::env::temp_dir().join(format!("pa-pipe-name-cwd-{}", uuid_like()));
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir)
    }

    fn uuid_like() -> u64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let next = COUNTER.fetch_add(1, Ordering::Relaxed) + 1;
        (u64::from(std::process::id()) << 32) | next
    }
}
