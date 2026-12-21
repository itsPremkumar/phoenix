use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::process::Command;

use phoenix_config::Config;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::{Child, Command as TokioCommand};

// The version comes from config/versions.json through the shared resolver.
// There is deliberately no second version literal in this module.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const VERSION_CACHE_FILE: &str = "surrealdb-version-cache.json";
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// SL-12: the managed sidecar owns a PID marker in the canonical state home so
/// the supervisor can tell a live database from a lock left behind by a forced
/// kill. The path comes from the supervisor's shared constant; this module is
/// the sole writer of the file.
pub struct SurrealSidecar {
    child: Option<Child>,
    pid: u32,
    marker: Option<PathBuf>,
}

async fn stop_child(child: &mut Child, _pid: u32) {
    #[cfg(windows)]
    {
        let status = TokioCommand::new("taskkill")
            .args(["/PID", &_pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .await;
        match status {
            Ok(status) if status.success() => {}
            Ok(status) => tracing::debug!(%status, "SurrealDB sidecar tree stop returned"),
            Err(error) => {
                tracing::debug!(%error, "could not stop the SurrealDB sidecar process tree")
            }
        }
    }
    if let Err(error) = child.start_kill() {
        tracing::debug!(%error, "SurrealDB sidecar stop request returned");
    }
    if let Err(error) = child.wait().await {
        tracing::warn!(%error, "could not reap SurrealDB sidecar");
    }
}

impl SurrealSidecar {
    /// Stop and reap the owned sidecar after its repositories have shut down.
    pub async fn shutdown(mut self) {
        if let Some(mut child) = self.child.take() {
            stop_child(&mut child, self.pid).await;
        }
        if let Some(marker) = self.marker.take() {
            remove_pid_marker_async(&marker, self.pid).await;
        }
    }
}

impl Drop for SurrealSidecar {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        let marker = self.marker.take();
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                let pid = self.pid;
                runtime.spawn(async move {
                    stop_child(&mut child, pid).await;
                    if let Some(marker) = marker {
                        remove_pid_marker_async(&marker, pid).await;
                    }
                });
            }
            Err(error) => {
                tracing::warn!(%error, pid = self.pid, "SurrealDB sidecar was dropped outside a Tokio runtime; its PID marker is retained for stale-process recovery");
                #[cfg(target_os = "windows")]
                {
                    use std::os::windows::process::CommandExt;
                    match Command::new("taskkill")
                        .args(["/PID", &self.pid.to_string(), "/T", "/F"])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .creation_flags(CREATE_NO_WINDOW)
                        .status()
                    {
                        Ok(status) if status.success() => {}
                        Ok(status) => {
                            tracing::debug!(%status, "SurrealDB sidecar tree stop returned during drop")
                        }
                        Err(error) => {
                            tracing::debug!(%error, "could not stop the SurrealDB sidecar tree during drop")
                        }
                    }
                }
                if let Err(error) = child.start_kill() {
                    tracing::debug!(%error, "SurrealDB sidecar stop request returned");
                }
            }
        }
    }
}

fn marker_path() -> PathBuf {
    phoenix_supervisor::state::state_home()
        .join("service")
        .join(phoenix_supervisor::SIDECAR_PID_FILE)
}

fn version_cache_path() -> PathBuf {
    marker_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| phoenix_supervisor::state::state_home().join("service"))
        .join(VERSION_CACHE_FILE)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct SidecarVersionCache {
    executable: PathBuf,
    file_len: u64,
    modified_unix_nanos: u64,
    created_unix_nanos: Option<u64>,
    required_version: String,
}

impl SidecarVersionCache {
    async fn for_executable(executable: &Path, required_version: &str) -> std::io::Result<Self> {
        let executable = tokio::fs::canonicalize(executable).await?;
        let metadata = tokio::fs::metadata(&executable).await?;
        let modified_unix_nanos = metadata
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(std::io::Error::other)?
            .as_nanos();
        let modified_unix_nanos = u64::try_from(modified_unix_nanos).map_err(|error| {
            std::io::Error::other(format!(
                "executable modification time is out of range: {error}"
            ))
        })?;
        let created_unix_nanos = metadata
            .created()
            .ok()
            .and_then(|created| created.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|created| u64::try_from(created.as_nanos()).ok());

        Ok(Self {
            executable,
            file_len: metadata.len(),
            modified_unix_nanos,
            created_unix_nanos,
            required_version: required_version.to_owned(),
        })
    }
}

async fn write_pid_marker_async(path: &Path, pid: u32) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(path, pid.to_string()).await
}

/// Only remove a marker that still names *our* process; a second sidecar may
/// have replaced it between spawn and shutdown.
async fn remove_pid_marker_async(path: &Path, pid: u32) {
    let matches = match tokio::fs::read_to_string(path).await {
        Ok(raw) => raw.trim().parse::<u32>().ok() == Some(pid),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => {
            tracing::debug!(marker = %path.display(), %error, "could not read the sidecar pid marker");
            return;
        }
    };
    if matches {
        match tokio::fs::remove_file(path).await {
            Ok(()) => {}
            Err(error) => {
                tracing::debug!(marker = %path.display(), %error, "could not remove the sidecar pid marker")
            }
        }
    }
}

/// A marker is live only when the named process still looks like a SurrealDB
/// server. Reused PIDs and unrelated processes must be treated as stale so a
/// new start can reclaim the data-directory lock.
fn marker_pid_is_live(pid: u32) -> bool {
    phoenix_vitals::process_name(pid)
        .map(|name| name.to_ascii_lowercase().contains("surreal"))
        .unwrap_or(false)
}

async fn reclaim_stale_marker(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let raw = match tokio::fs::read_to_string(path).await {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let Ok(pid) = raw.trim().parse::<u32>() else {
        tracing::warn!(marker = %path.display(), "discarding an unreadable sidecar pid marker");
        tokio::fs::remove_file(path).await?;
        return Ok(());
    };
    let live = tokio::task::spawn_blocking(move || marker_pid_is_live(pid)).await?;
    if live {
        return Err(format!(
            "a SurrealDB sidecar (pid {pid}) still holds the local data-directory lock; stop that process or the other Phoenix instance before starting another one"
        )
        .into());
    }
    tracing::info!(pid, "reclaiming a stale SurrealDB sidecar pid marker");
    tokio::fs::remove_file(path).await?;
    Ok(())
}

/// Upper bound on one readiness exchange with the managed server.
const READY_PROBE_TIMEOUT: Duration = Duration::from_millis(500);
/// The readiness answer is a tiny JSON body; never buffer more than this.
const READY_PROBE_MAX_BYTES: usize = 1024;

/// Whether a raw HTTP response says the server finished startup.
///
/// `/ready` is the official readiness contract: `/status` is liveness and
/// `/health` only storage reachability, while `/ready` stays 503 until the
/// deferred startup work completes. Only a 200 counts here.
fn ready_response_is_ok(response: &[u8]) -> bool {
    let Some(line) = response.split(|byte| *byte == b'\n').next() else {
        return false;
    };
    let Ok(line) = std::str::from_utf8(line) else {
        return false;
    };
    let mut parts = line.split_ascii_whitespace();
    parts
        .next()
        .is_some_and(|protocol| protocol.starts_with("HTTP/"))
        && parts.next() == Some("200")
}

/// Ask the listening server whether startup finished.
///
/// The TCP accept only proves the socket is open: on a fresh or recovering
/// datastore the server may still be replaying its write-ahead log or running
/// startup datastore operations, and `/ready` answers 503 until that is done.
async fn probe_ready(stream: &mut TcpStream, address: SocketAddr) -> bool {
    let request = format!("GET /ready HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).await.is_err() {
        return false;
    }
    let mut response = Vec::with_capacity(READY_PROBE_MAX_BYTES);
    let mut buffer = [0u8; 512];
    loop {
        match tokio::time::timeout(READY_PROBE_TIMEOUT, stream.read(&mut buffer)).await {
            Ok(Ok(0)) | Ok(Err(_)) | Err(_) => break,
            Ok(Ok(read)) => {
                let Some(chunk) = buffer.get(..read) else {
                    break;
                };
                response.extend_from_slice(chunk);
                if ready_response_is_ok(&response) || response.len() >= READY_PROBE_MAX_BYTES {
                    break;
                }
            }
        }
    }
    ready_response_is_ok(&response)
}

pub async fn start(
    config: &mut Config,
    cancellation: &tokio_util::sync::CancellationToken,
) -> Result<Option<SurrealSidecar>, Box<dyn std::error::Error>> {
    if cancellation.is_cancelled() {
        return Ok(None);
    }
    let settings = &mut config.database.surreal;
    if settings.endpoint.is_some() {
        return Ok(None);
    }
    let data_path = settings
        .path
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("phoenix.surrealdb"));
    if settings.username.is_some() || settings.password.is_some() {
        return Err("managed local SurrealDB runs unauthenticated on loopback; remove database.surreal credentials or configure database.surreal.endpoint to use an external authenticated server".into());
    }

    let version = phoenix_config::versions::surrealdb_version().to_owned();
    let executable_lookup_started = Instant::now();
    let lookup_version = version.clone();
    let executable_lookup = tokio::select! {
        _ = cancellation.cancelled() => return Ok(None),
        result = tokio::task::spawn_blocking(move || find_surreal_executable(&lookup_version)) => result?,
    };
    let executable = match executable_lookup {
        Some(executable) => executable,
        None if std::env::var_os("PHOENIX_SURREAL_INSTALLER").is_some() => {
            tokio::select! {
                _ = cancellation.cancelled() => return Ok(None),
                result = install_surrealdb(&version) => result?,
            }
        }
        None => return Err(format!("SurrealDB {version} is not installed. Install it with `iwr https://windows.surrealdb.com -useb | iex`, then restart Phoenix.").into()),
    };
    tracing::debug!(
        executable_resolution_ms = executable_lookup_started.elapsed().as_millis() as u64,
        "managed SurrealDB executable resolved"
    );
    let version_check_started = Instant::now();
    tokio::select! {
        _ = cancellation.cancelled() => return Ok(None),
        result = verify_version(&executable, &version) => result?,
    }
    tracing::debug!(
        sidecar_version_check_ms = version_check_started.elapsed().as_millis() as u64,
        "managed SurrealDB version verified"
    );

    // SL-12: never start over a marker that still names a live SurrealDB
    // process. A stale marker (forced kill, PID reuse) is reclaimed here so
    // the new sidecar can take the data-directory lock.
    let marker = marker_path();
    reclaim_stale_marker(&marker).await?;

    tokio::fs::create_dir_all(&data_path).await?;
    if cancellation.is_cancelled() {
        return Ok(None);
    }
    let port = reserve_loopback_port().await?;
    let address: SocketAddr = format!("{}:{port}", phoenix_config::ports::host()).parse()?;
    let endpoint = format!("ws://{}:{port}", phoenix_config::ports::host());
    let mut command = TokioCommand::new(&executable);
    command
        .args(command_prefix(&executable))
        .arg("start")
        .env(
            "SURREAL_BIND",
            format!("{}:{port}", phoenix_config::ports::host()),
        )
        .env(
            "SURREAL_PATH",
            format!(
                "surrealkv://{}",
                data_path.to_string_lossy().replace('\\', "/")
            ),
        )
        .env("SURREAL_UNAUTHENTICATED", "true")
        .env("SURREAL_LOG", "warn")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(target_os = "windows")]
    {
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let child_spawn_started = Instant::now();
    let mut child = command.spawn()?;
    tracing::debug!(
        sidecar_spawn_ms = child_spawn_started.elapsed().as_millis() as u64,
        "managed SurrealDB process spawned"
    );
    let Some(pid) = child.id() else {
        return Err("SurrealDB process started without a process id".into());
    };
    if let Err(error) = write_pid_marker_async(&marker, pid).await {
        if let Err(stop_error) = child.kill().await {
            tracing::warn!(%stop_error, "could not stop SurrealDB after pid marker creation failed");
        }
        remove_pid_marker_async(&marker, pid).await;
        return Err(format!(
            "the SurrealDB pid marker at {} could not be written: {error}",
            marker.display()
        )
        .into());
    }
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    let readiness_started = Instant::now();
    loop {
        if cancellation.is_cancelled() {
            stop_child(&mut child, pid).await;
            remove_pid_marker_async(&marker, pid).await;
            return Ok(None);
        }
        if let Some(status) = child.try_wait()? {
            remove_pid_marker_async(&marker, pid).await;
            return Err(format!("SurrealDB exited before it became ready ({status}); check that its data directory is not already open by another Phoenix process").into());
        }
        match tokio::time::timeout(Duration::from_millis(200), TcpStream::connect(address)).await {
            Ok(Ok(mut stream)) => {
                // An accepted socket only proves the listener is open. While
                // the datastore is still opening (WAL replay, startup
                // operations) `/ready` answers 503, so keep waiting for it.
                if probe_ready(&mut stream, address).await {
                    tracing::debug!(
                        sidecar_listen_ms = readiness_started.elapsed().as_millis() as u64,
                        "managed SurrealDB is ready"
                    );
                    break;
                }
            }
            Ok(Err(_)) | Err(_) => {}
        }
        if Instant::now() >= deadline {
            if let Err(error) = child.kill().await {
                tracing::warn!(%error, "could not stop SurrealDB after its startup deadline expired");
            }
            remove_pid_marker_async(&marker, pid).await;
            return Err(format!(
                "SurrealDB did not listen on loopback within {} seconds",
                STARTUP_TIMEOUT.as_secs()
            )
            .into());
        }
        tokio::select! {
            _ = cancellation.cancelled() => {
                stop_child(&mut child, pid).await;
                remove_pid_marker_async(&marker, pid).await;
                return Ok(None);
            }
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
        }
    }

    settings.endpoint = Some(endpoint);
    settings.path = None;
    tracing::info!(pid, database = %executable.display(), "started managed loopback SurrealDB");
    Ok(Some(SurrealSidecar {
        child: Some(child),
        pid,
        marker: Some(marker),
    }))
}

async fn reserve_loopback_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind((phoenix_config::ports::host(), 0)).await?;
    Ok(listener.local_addr()?.port())
}

// SurrealDB 4 installs `surreal-db.exe` with top-level commands; older
// releases install `surreal.exe` and nest them under `db`.
pub(crate) fn command_prefix(executable: &Path) -> Vec<&'static str> {
    let name = executable
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if name.eq_ignore_ascii_case("surreal-db.exe") || name.eq_ignore_ascii_case("surreal-db") {
        Vec::new()
    } else {
        vec!["db"]
    }
}

/// Versioned component directory used by the SurrealDB Windows installer.
fn surreal_component_path(base: &Path, version: &str) -> PathBuf {
    base.join(".surrealdb/components/db")
        .join(version)
        .join("surreal-db.exe")
}

/// Executable candidates in resolution order, injectable for tests.
struct SurrealExeCandidates {
    env_exe: Option<PathBuf>,
    component_exe: Option<PathBuf>,
    path_dirs: Vec<PathBuf>,
    program_files_exe: Option<PathBuf>,
    local_appdata_exe: Option<PathBuf>,
    component_sibling_exe: Option<PathBuf>,
}

fn find_surreal_executable_in(candidates: &SurrealExeCandidates) -> Option<PathBuf> {
    let existing = |path: &Option<PathBuf>| {
        path.as_ref()
            .filter(|candidate| candidate.is_file())
            .cloned()
    };
    if let Some(path) = existing(&candidates.env_exe) {
        return Some(path);
    }
    // The pinned-version component wins over PATH: a stock `surreal` on
    // PATH may be a different version than the one this build requires.
    if let Some(path) = existing(&candidates.component_exe) {
        return Some(path);
    }
    let names: &[&str] = if cfg!(windows) {
        &["surreal-db.exe", "surreal.exe"]
    } else {
        &["surreal-db", "surreal"]
    };
    for dir in &candidates.path_dirs {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(path) = existing(&candidates.program_files_exe) {
        return Some(path);
    }
    if let Some(path) = existing(&candidates.local_appdata_exe) {
        return Some(path);
    }
    existing(&candidates.component_sibling_exe)
}

pub(crate) fn find_surreal_executable(version: &str) -> Option<PathBuf> {
    let component_exe = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|base| surreal_component_path(&base, version));
    // Older installers may place the shim next to the component binary.
    let component_sibling_exe = component_exe
        .as_ref()
        .map(|path| path.with_file_name("surreal.exe"));
    let candidates = SurrealExeCandidates {
        env_exe: std::env::var_os("PHOENIX_SURREAL_EXE").map(PathBuf::from),
        component_exe,
        path_dirs: std::env::var_os("PATH")
            .map(|paths| std::env::split_paths(&paths).collect())
            .unwrap_or_default(),
        program_files_exe: std::env::var_os("ProgramFiles")
            .map(|p| PathBuf::from(p).join("SurrealDB/surreal.exe")),
        local_appdata_exe: std::env::var_os("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join("SurrealDB/surreal.exe")),
        component_sibling_exe,
    };
    find_surreal_executable_in(&candidates)
}

async fn install_surrealdb(version: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let installer = std::env::var_os("PHOENIX_SURREAL_INSTALLER")
        .map(PathBuf::from)
        .ok_or("bundled SurrealDB installer is unavailable")?;
    match tokio::fs::metadata(&installer).await {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err("bundled SurrealDB installer is unavailable".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err("bundled SurrealDB installer is unavailable".into());
        }
        Err(error) => return Err(error.into()),
    }
    #[cfg(not(windows))]
    {
        let _ = (installer, version);
        return Err(
            "automatic SurrealDB installation is currently supported only on Windows".into(),
        );
    }
    #[cfg(windows)]
    {
        let mut command = TokioCommand::new("powershell.exe");
        command
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(installer)
            .arg("-Version")
            .arg(version)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .kill_on_drop(true);
        let status = command.status().await?;
        if !status.success() {
            return Err(format!("SurrealDB installer failed ({status})").into());
        }
        let lookup_version = version.to_owned();
        tokio::task::spawn_blocking(move || find_surreal_executable(&lookup_version))
            .await?
            .ok_or_else(|| {
                "SurrealDB installer completed but neither surreal-db.exe nor surreal.exe was found"
                    .into()
            })
    }
}

async fn verify_version(
    executable: &Path,
    required_version: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let cache_identity = match SidecarVersionCache::for_executable(executable, required_version)
        .await
    {
        Ok(identity) => Some(identity),
        Err(error) => {
            tracing::debug!(%error, executable = %executable.display(), "could not read SurrealDB executable metadata for the version cache");
            None
        }
    };
    let cache_path = version_cache_path();
    if let Some(identity) = cache_identity.as_ref() {
        match tokio::fs::read(&cache_path).await {
            Ok(bytes) => match serde_json::from_slice::<SidecarVersionCache>(&bytes) {
                Ok(cached) if &cached == identity => {
                    tracing::debug!(executable = %executable.display(), "using cached SurrealDB version verification");
                    return Ok(());
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::debug!(%error, cache = %cache_path.display(), "ignoring invalid SurrealDB version cache")
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::debug!(%error, cache = %cache_path.display(), "could not read SurrealDB version cache")
            }
        }
    }

    let mut command = TokioCommand::new(executable);
    command.args(command_prefix(executable));
    command.arg("--version");
    command.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    {
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = tokio::time::timeout(STARTUP_TIMEOUT, command.output()).await??;
    let version = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() || !version.contains(required_version) {
        return Err(format!(
            "SurrealDB {required_version} is required; found {}",
            version.trim()
        )
        .into());
    }
    if let Some(identity) = cache_identity {
        match serde_json::to_vec(&identity) {
            Ok(bytes) => {
                if let Some(parent) = cache_path.parent() {
                    if let Err(error) = tokio::fs::create_dir_all(parent).await {
                        tracing::debug!(%error, path = %parent.display(), "could not create SurrealDB version cache directory");
                        return Ok(());
                    }
                }
                if let Err(error) = tokio::fs::write(&cache_path, bytes).await {
                    tracing::debug!(%error, cache = %cache_path.display(), "could not persist SurrealDB version cache");
                }
            }
            Err(error) => tracing::debug!(%error, "could not encode SurrealDB version cache"),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sidecar_version_cache_is_bound_to_executable_metadata(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let executable = std::env::current_exe()?;
        let identity = SidecarVersionCache::for_executable(&executable, "9.8.7").await?;
        let encoded = serde_json::to_vec(&identity)?;
        let cached: SidecarVersionCache = serde_json::from_slice(&encoded)?;
        assert_eq!(cached, identity);

        let mut replaced = identity.clone();
        replaced.file_len = replaced.file_len.saturating_add(1);
        assert_ne!(replaced, identity);
        assert_eq!(identity.required_version, "9.8.7");
        Ok(())
    }

    #[tokio::test]
    async fn preserves_explicit_remote_endpoint_without_spawning(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut config = Config::default();
        config.database.surreal.endpoint = Some("ws://127.0.0.1:9999".to_string());
        config.database.surreal.path = None;

        let sidecar = start(&mut config, &tokio_util::sync::CancellationToken::new()).await?;
        assert!(sidecar.is_none());
        assert_eq!(
            config.database.surreal.endpoint.as_deref(),
            Some("ws://127.0.0.1:9999")
        );
        Ok(())
    }

    #[tokio::test]
    async fn cancelled_start_returns_without_resolving_or_spawning_a_sidecar(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut config = Config::default();
        let cancellation = tokio_util::sync::CancellationToken::new();
        cancellation.cancel();

        let sidecar = start(&mut config, &cancellation).await?;

        assert!(sidecar.is_none());
        assert!(config.database.surreal.endpoint.is_none());
        Ok(())
    }

    #[tokio::test]
    async fn rejects_credentials_for_managed_local_sidecar(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut config = Config::default();
        config.database.surreal.endpoint = None;
        config.database.surreal.username = Some("root".to_string());

        let err = match start(&mut config, &tokio_util::sync::CancellationToken::new()).await {
            Err(error) => error,
            Ok(_) => return Err("managed local sidecar accepted credentials".into()),
        };
        assert!(err.to_string().contains("unauthenticated"));
        Ok(())
    }

    #[test]
    fn the_discovered_component_path_uses_the_configured_version() {
        let path = surreal_component_path(Path::new("/home/operator"), "9.8.7");
        let expected = Path::new("/home/operator")
            .join(".surrealdb")
            .join("components")
            .join("db")
            .join("9.8.7")
            .join("surreal-db.exe");
        assert_eq!(path, expected);
        assert!(!phoenix_config::versions::surrealdb_version().is_empty());
    }

    #[tokio::test]
    async fn shutdown_kills_and_reaps_child_process() -> Result<(), Box<dyn std::error::Error>> {
        #[cfg(windows)]
        let mut cmd = {
            let mut c = TokioCommand::new("cmd.exe");
            c.args(["/C", "ping -n 30 127.0.0.1 >NUL"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .kill_on_drop(true);
            c
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let mut c = TokioCommand::new("sleep");
            c.arg("30")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true);
            c
        };
        let child = cmd.spawn()?;
        let pid = child.id().ok_or("test child has no process id")?;
        let dir = tempfile::tempdir()?;
        let marker = dir.path().join(phoenix_supervisor::SIDECAR_PID_FILE);
        write_pid_marker_async(&marker, pid).await?;
        assert_eq!(std::fs::read_to_string(&marker)?, pid.to_string());
        let sidecar = SurrealSidecar {
            child: Some(child),
            pid,
            marker: Some(marker.clone()),
        };
        sidecar.shutdown().await;
        assert!(
            !marker.exists(),
            "a graceful shutdown must remove the pid marker"
        );
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let out = Command::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/NH"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()?;
            let text = String::from_utf8(out.stdout)?;
            assert!(
                !text.contains(&pid.to_string()),
                "child {pid} still alive: {text}"
            );
        }
        #[cfg(not(windows))]
        {
            assert!(pid > 0);
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_stale_marker_is_reclaimed_but_an_unreadable_one_is_discarded(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let marker = dir.path().join(phoenix_supervisor::SIDECAR_PID_FILE);

        // The test binary is not a SurrealDB process, so a marker naming it is
        // stale (the forced-kill / PID-reuse case).
        write_pid_marker_async(&marker, std::process::id()).await?;
        reclaim_stale_marker(&marker).await?;
        assert!(!marker.exists());

        std::fs::write(&marker, "not-a-pid")?;
        reclaim_stale_marker(&marker).await?;
        assert!(!marker.exists());
        Ok(())
    }

    #[test]
    fn command_prefix_follows_the_executable_name() {
        assert!(command_prefix(Path::new("surreal-db.exe")).is_empty());
        assert!(command_prefix(Path::new("SURREAL-DB.EXE")).is_empty());
        assert_eq!(command_prefix(Path::new("surreal.exe")), vec!["db"]);
    }

    #[test]
    fn executable_resolution_prefers_env_then_the_pinned_component() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let touch = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, b"").expect("touch candidate");
            path
        };
        let env_exe = touch("env-surreal.exe");
        let component_exe = touch("component-surreal-db.exe");
        let path_dir = dir.path().join("pathbin");
        std::fs::create_dir_all(&path_dir).expect("path dir");
        let path_exe = path_dir.join("surreal.exe");
        std::fs::write(&path_exe, b"").expect("touch path candidate");

        let base = SurrealExeCandidates {
            env_exe: Some(env_exe.clone()),
            component_exe: Some(component_exe.clone()),
            path_dirs: vec![path_dir.clone()],
            program_files_exe: None,
            local_appdata_exe: None,
            component_sibling_exe: None,
        };
        assert_eq!(
            find_surreal_executable_in(&base),
            Some(env_exe),
            "the explicit env override wins first"
        );
        assert_eq!(
            find_surreal_executable_in(&SurrealExeCandidates {
                env_exe: None,
                ..base
            }),
            Some(component_exe),
            "the pinned component wins over PATH"
        );
        assert_eq!(
            find_surreal_executable_in(&SurrealExeCandidates {
                env_exe: None,
                component_exe: None,
                path_dirs: vec![path_dir],
                program_files_exe: None,
                local_appdata_exe: None,
                component_sibling_exe: None,
            }),
            Some(path_exe),
            "PATH is scanned when env and component are absent"
        );
        let empty = SurrealExeCandidates {
            env_exe: None,
            component_exe: None,
            path_dirs: vec![],
            program_files_exe: None,
            local_appdata_exe: None,
            component_sibling_exe: None,
        };
        assert_eq!(find_surreal_executable_in(&empty), None);
    }

    #[tokio::test]
    async fn removing_a_marker_only_affects_our_own_pid() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let marker = dir.path().join(phoenix_supervisor::SIDECAR_PID_FILE);
        write_pid_marker_async(&marker, 42).await?;
        remove_pid_marker_async(&marker, 43).await;
        assert!(marker.is_file(), "another sidecar's marker must survive");
        remove_pid_marker_async(&marker, 42).await;
        assert!(!marker.exists());
        Ok(())
    }

    #[test]
    fn readiness_requires_an_http_200_status_line() {
        assert!(ready_response_is_ok(
            b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n"
        ));
        assert!(
            !ready_response_is_ok(b"HTTP/1.1 503 Service Unavailable\r\n\r\n"),
            "a listening server that has not finished startup is not ready"
        );
        assert!(!ready_response_is_ok(b"HTTP/1.1 404 Not Found\r\n\r\n"));
        assert!(!ready_response_is_ok(b""));
        assert!(!ready_response_is_ok(b"not-http"));
    }

    #[tokio::test]
    async fn readiness_probe_keeps_waiting_until_ready_answers_200(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = TcpListener::bind((phoenix_config::ports::host(), 0)).await?;
        let address = listener.local_addr()?;
        let server = tokio::spawn(async move {
            for status in ["503 Service Unavailable", "200 OK"] {
                let (mut socket, _) = listener.accept().await?;
                let mut buffer = [0u8; 256];
                let _ = socket.read(&mut buffer).await?;
                let response =
                    format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
                socket.write_all(response.as_bytes()).await?;
            }
            Ok::<(), std::io::Error>(())
        });

        let mut first = TcpStream::connect(address).await?;
        assert!(
            !probe_ready(&mut first, address).await,
            "a 503 readiness answer must keep the startup loop waiting"
        );
        let mut second = TcpStream::connect(address).await?;
        assert!(
            probe_ready(&mut second, address).await,
            "a 200 readiness answer means the datastore finished opening"
        );
        server.await??;
        Ok(())
    }
}
