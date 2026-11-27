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

pub struct SurrealSidecar(Child);

impl Drop for SurrealSidecar {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            let _ = Command::new("taskkill")
                .args(["/PID", &self.0.id().to_string(), "/T", "/F"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }
        if let Err(error) = self.0.kill() {
            tracing::debug!(%error, "SurrealDB sidecar stop request returned");
        }
        if let Err(error) = self.0.wait() {
            tracing::warn!(%error, "could not reap SurrealDB sidecar");
        }
    }
}

#[cfg(not(feature = "embedded-db"))]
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

    std::fs::create_dir_all(&data_path)?;
    let port = reserve_loopback_port()?;
    let endpoint = format!("ws://{}:{port}", phoenix_config::ports::host());
    let mut command = Command::new(&executable);
    command.args(command_prefix(&executable))
        .arg("start")
        .env(
            "SURREAL_BIND",
            format!("{}:{port}", phoenix_config::ports::host()),
        )
        .env("SURREAL_PATH", format!("surrealkv://{}", data_path.to_string_lossy().replace('\\', "/")))
        .env("SURREAL_UNAUTHENTICATED", "true")
        .env("SURREAL_LOG", "warn")
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn()?;
    let address: SocketAddr = format!("{}:{port}", phoenix_config::ports::host()).parse()?;
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        if let Some(status) = child.try_wait()? {
            return Err(format!("SurrealDB exited before it became ready ({status}); check that its data directory is not already open by another Phoenix process").into());
        }
        if TcpStream::connect_timeout(&address, Duration::from_millis(200)).is_ok() {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("SurrealDB did not listen on loopback within {} seconds", STARTUP_TIMEOUT.as_secs()).into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    settings.endpoint = Some(endpoint);
    settings.path = None;
    tracing::info!(database = %executable.display(), "started managed loopback SurrealDB");
    Ok(Some(SurrealSidecar(child)))
}

#[cfg(feature = "embedded-db")]
pub fn start(_config: &mut Config) -> Result<Option<SurrealSidecar>, Box<dyn std::error::Error>> {
    Ok(None)
}

fn reserve_loopback_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind((phoenix_config::ports::host(), 0))?;
    Ok(listener.local_addr()?.port())
}

// SurrealDB 4 installs `surreal-db.exe` with top-level commands; older
// releases install `surreal.exe` and nest them under `db`.
fn command_prefix(executable: &Path) -> Vec<&'static str> {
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

fn find_surreal_executable(version: &str) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("PHOENIX_SURREAL_EXE").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(path);
    }
    let names: &[&str] = if cfg!(windows) {
        &["surreal-db.exe", "surreal.exe"]
    } else {
        &["surreal-db", "surreal"]
    };
    if let Some(path) = std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths).find_map(|dir| {
            names.iter().map(|name| dir.join(name)).find(|path| path.is_file())
        })
    }) {
        return Some(path);
    }
    [
        std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("SurrealDB/surreal.exe")),
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("SurrealDB/surreal.exe")),
        std::env::var_os("USERPROFILE").map(|p| surreal_component_path(Path::new(&p), version)),
    ].into_iter().flatten().find(|path| path.is_file())
}

fn install_surrealdb(version: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let installer = std::env::var_os("PHOENIX_SURREAL_INSTALLER").map(PathBuf::from)
        .filter(|path| path.is_file())
        .ok_or("bundled SurrealDB installer is unavailable")?;
    #[cfg(not(windows))]
    {
        let _ = (installer, version);
        return Err("automatic SurrealDB installation is currently supported only on Windows".into());
    }
    #[cfg(windows)]
    {
        // creation_flags is provided by CommandExt and is only available
        // on Windows, so the import belongs in this cfg block.
        use std::os::windows::process::CommandExt;

        let status = Command::new("powershell.exe")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(installer).arg("-Version").arg(version)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW).status()?;
        if !status.success() {
            return Err(format!("SurrealDB installer failed ({status})").into());
        }
        find_surreal_executable(version).ok_or_else(|| "SurrealDB installer completed but neither surreal-db.exe nor surreal.exe was found".into())
    }
}

fn verify_version(executable: &Path, required_version: &str) -> Result<(), Box<dyn std::error::Error>> {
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
        return Err(format!("SurrealDB {required_version} is required; found {}", version.trim()).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(feature = "embedded-db"))]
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

    #[cfg(not(feature = "embedded-db"))]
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
        let sidecar = SurrealSidecar(child);
        drop(sidecar);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let out = Command::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/NH"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .expect("tasklist");
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(!text.contains(&pid.to_string()), "child {pid} still alive: {text}");
        }
        #[cfg(not(windows))]
        {
            let _ = pid;
        }
    }
}
