use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use phoenix_config::Config;

// The version comes from config/versions.json through the shared resolver.
// There is deliberately no second version literal in this module.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// SL-12: the managed sidecar owns a PID marker in the canonical state home so
/// the supervisor can tell a live database from a lock left behind by a forced
/// kill. The path comes from the supervisor's shared constant; this module is
/// the sole writer of the file.
pub struct SurrealSidecar {
    child: Child,
    marker: Option<PathBuf>,
}

impl Drop for SurrealSidecar {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            let _ = Command::new("taskkill")
                .args(["/PID", &self.child.id().to_string(), "/T", "/F"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }
        if let Err(error) = self.child.kill() {
            tracing::debug!(%error, "SurrealDB sidecar stop request returned");
        }
        if let Err(error) = self.child.wait() {
            tracing::warn!(%error, "could not reap SurrealDB sidecar");
        }
        if let Some(marker) = &self.marker {
            remove_pid_marker(marker, self.child.id());
        }
    }
}

fn marker_path() -> PathBuf {
    phoenix_supervisor::state::state_home()
        .join("service")
        .join(phoenix_supervisor::SIDECAR_PID_FILE)
}

fn write_pid_marker(path: &Path, pid: u32) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Write-then-rename would be marginally safer, but a partially written
    // decimal is rejected by the supervisor's recovery pass and reclaimed on
    // the next start, so a plain write cannot wedge the service.
    std::fs::write(path, pid.to_string())
}

/// Only remove a marker that still names *our* process; a second sidecar may
/// have replaced it between spawn and shutdown.
fn remove_pid_marker(path: &Path, pid: u32) {
    let matches = std::fs::read_to_string(path)
        .ok()
        .is_some_and(|raw| raw.trim().parse::<u32>().ok() == Some(pid));
    if matches && std::fs::remove_file(path).is_err() {
        tracing::debug!(marker = %path.display(), "could not remove the sidecar pid marker");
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

fn reclaim_stale_marker(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Ok(());
    };
    let Ok(pid) = raw.trim().parse::<u32>() else {
        tracing::warn!(marker = %path.display(), "discarding an unreadable sidecar pid marker");
        std::fs::remove_file(path)?;
        return Ok(());
    };
    if marker_pid_is_live(pid) {
        return Err(format!(
            "a SurrealDB sidecar (pid {pid}) still holds the local data-directory lock; stop that process or the other Phoenix instance before starting another one"
        )
        .into());
    }
    tracing::info!(pid, "reclaiming a stale SurrealDB sidecar pid marker");
    std::fs::remove_file(path)?;
    Ok(())
}

pub fn start(config: &mut Config) -> Result<Option<SurrealSidecar>, Box<dyn std::error::Error>> {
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

    let version = phoenix_config::versions::surrealdb_version();
    let executable = match find_surreal_executable(version) {
        Some(executable) => executable,
        None if std::env::var_os("PHOENIX_SURREAL_INSTALLER").is_some() => install_surrealdb(version)?,
        None => return Err(format!("SurrealDB {version} is not installed. Install it with `iwr https://windows.surrealdb.com -useb | iex`, then restart Phoenix.").into()),
    };
    verify_version(&executable, version)?;

    // SL-12: never start over a marker that still names a live SurrealDB
    // process. A stale marker (forced kill, PID reuse) is reclaimed here so
    // the new sidecar can take the data-directory lock.
    let marker = marker_path();
    reclaim_stale_marker(&marker)?;

    std::fs::create_dir_all(&data_path)?;
    let port = reserve_loopback_port()?;
    let address: SocketAddr = format!("{}:{port}", phoenix_config::ports::host()).parse()?;
    let endpoint = format!("ws://{}:{port}", phoenix_config::ports::host());
    let mut command = Command::new(&executable);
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
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn()?;
    let pid = child.id();
    if let Err(error) = write_pid_marker(&marker, pid) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!(
            "the SurrealDB pid marker at {} could not be written: {error}",
            marker.display()
        )
        .into());
    }
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        if let Some(status) = child.try_wait()? {
            remove_pid_marker(&marker, pid);
            return Err(format!("SurrealDB exited before it became ready ({status}); check that its data directory is not already open by another Phoenix process").into());
        }
        if TcpStream::connect_timeout(&address, Duration::from_millis(200)).is_ok() {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            remove_pid_marker(&marker, pid);
            return Err(format!(
                "SurrealDB did not listen on loopback within {} seconds",
                STARTUP_TIMEOUT.as_secs()
            )
            .into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    settings.endpoint = Some(endpoint);
    settings.path = None;
    tracing::info!(pid, database = %executable.display(), "started managed loopback SurrealDB");
    Ok(Some(SurrealSidecar {
        child,
        marker: Some(marker),
    }))
}

fn reserve_loopback_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind((phoenix_config::ports::host(), 0))?;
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

fn install_surrealdb(version: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let installer = std::env::var_os("PHOENIX_SURREAL_INSTALLER")
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .ok_or("bundled SurrealDB installer is unavailable")?;
    #[cfg(not(windows))]
    {
        let _ = (installer, version);
        return Err(
            "automatic SurrealDB installation is currently supported only on Windows".into(),
        );
    }
    #[cfg(windows)]
    {
        // creation_flags is provided by CommandExt and is only available
        // on Windows, so the import belongs in this cfg block.
        use std::os::windows::process::CommandExt;

        let status = Command::new("powershell.exe")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(installer)
            .arg("-Version")
            .arg(version)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status()?;
        if !status.success() {
            return Err(format!("SurrealDB installer failed ({status})").into());
        }
        find_surreal_executable(version).ok_or_else(|| {
            "SurrealDB installer completed but neither surreal-db.exe nor surreal.exe was found"
                .into()
        })
    }
}

fn verify_version(
    executable: &Path,
    required_version: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut command = Command::new(executable);
    command.args(command_prefix(executable));
    command.arg("--version");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output()?;
    let version = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() || !version.contains(required_version) {
        return Err(format!(
            "SurrealDB {required_version} is required; found {}",
            version.trim()
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_explicit_remote_endpoint_without_spawning() {
        let mut config = Config::default();
        config.database.surreal.endpoint = Some("ws://127.0.0.1:9999".to_string());
        config.database.surreal.path = None;

        let sidecar = start(&mut config).expect("remote endpoint should be accepted");
        assert!(sidecar.is_none());
        assert_eq!(
            config.database.surreal.endpoint.as_deref(),
            Some("ws://127.0.0.1:9999")
        );
    }

    #[test]
    fn rejects_credentials_for_managed_local_sidecar() {
        let mut config = Config::default();
        config.database.surreal.endpoint = None;
        config.database.surreal.username = Some("root".to_string());

        let err = start(&mut config)
            .err()
            .expect("managed local sidecar must reject credentials");
        assert!(err.to_string().contains("unauthenticated"));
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

    #[test]
    fn drop_kills_and_reaps_child_process() {
        #[cfg(windows)]
        let mut cmd = {
            use std::os::windows::process::CommandExt;
            let mut c = Command::new("cmd.exe");
            c.args(["/C", "ping -n 30 127.0.0.1 >NUL"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW);
            c
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let mut c = Command::new("sleep");
            c.arg("30")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            c
        };
        let child = cmd.spawn().expect("spawn test child");
        let pid = child.id();
        let dir = tempfile::tempdir().expect("a temporary directory");
        let marker = dir.path().join(phoenix_supervisor::SIDECAR_PID_FILE);
        write_pid_marker(&marker, pid).expect("the pid marker must be writable");
        assert_eq!(
            std::fs::read_to_string(&marker).expect("read marker"),
            pid.to_string()
        );
        let sidecar = SurrealSidecar {
            child,
            marker: Some(marker.clone()),
        };
        drop(sidecar);
        assert!(
            !marker.exists(),
            "a graceful Drop must remove the pid marker"
        );
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let out = Command::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/NH"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .expect("tasklist");
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(
                !text.contains(&pid.to_string()),
                "child {pid} still alive: {text}"
            );
        }
        #[cfg(not(windows))]
        {
            let _ = pid;
        }
    }

    #[test]
    fn a_stale_marker_is_reclaimed_but_an_unreadable_one_is_discarded() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let marker = dir.path().join(phoenix_supervisor::SIDECAR_PID_FILE);

        // The test binary is not a SurrealDB process, so a marker naming it is
        // stale (the forced-kill / PID-reuse case).
        write_pid_marker(&marker, std::process::id()).expect("write marker");
        reclaim_stale_marker(&marker).expect("stale marker must be reclaimed");
        assert!(!marker.exists());

        std::fs::write(&marker, "not-a-pid").expect("write corrupt marker");
        reclaim_stale_marker(&marker).expect("unreadable marker must be discarded");
        assert!(!marker.exists());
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

    #[test]
    fn removing_a_marker_only_affects_our_own_pid() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let marker = dir.path().join(phoenix_supervisor::SIDECAR_PID_FILE);
        write_pid_marker(&marker, 42).expect("write marker");
        remove_pid_marker(&marker, 43);
        assert!(marker.is_file(), "another sidecar's marker must survive");
        remove_pid_marker(&marker, 42);
        assert!(!marker.exists());
    }
}
