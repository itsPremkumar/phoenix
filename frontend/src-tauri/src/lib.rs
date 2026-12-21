//! Phoenix desktop shell.
//!
//! Loads the Phoenix runtime UI (the axum server at the host/port configured in
//! `config/endpoints.json`, with env overrides). If a gateway is already
//! running, the shell adopts it only when its identity matches this app's
//! expected version and endpoint, and it never stops an adopted gateway. If
//! nothing is running, the shell starts the bundled `phoenix` sidecar
//! (`phoenix serve`) hidden in the background, owns that process, and waits for
//! readiness on that background thread so the window and tray are available
//! immediately. A system tray icon keeps Phoenix
//! reachable: left-click toggles the window, the tray menu offers Open, Start
//! at Login, Restart Engine, and Quit, and closing the window hides it to the
//! tray.

#![cfg_attr(mobile, tauri::mobile_entry_point)]

mod gateway;

use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{fs, io};

use gateway::{
    Adoption, ChildObservation, ExitAction, ExpectedIdentity, GatewayIdentity, GatewayOwnership,
    ProbeOutcome, ReadinessFailure, StartupFailure, WaitDecision,
};

use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager,
};

// Last-resort fallbacks only: the runtime host/port come from
// `config/endpoints.json` with PHOENIX_HOST / PHOENIX_PORT overrides.
const RUNTIME_HOST_FALLBACK: &str = "127.0.0.1";
const RUNTIME_PORT_FALLBACK: u16 = 8181;
const FRONTEND_DIR_ENV: &str = "PHOENIX_FRONTEND_DIR";
const SURREAL_INSTALLER_ENV: &str = "PHOENIX_SURREAL_INSTALLER";
const BACKEND_STARTUP_TIMEOUT: Duration = Duration::from_secs(300);
const BACKEND_SHUTDOWN_GRACE: Duration = Duration::from_secs(5);
const READINESS_POLL_INTERVAL: Duration = Duration::from_millis(150);

#[cfg(target_os = "windows")]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(target_os = "windows")]
const RUN_VALUE: &str = "PhoenixDesktop";
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Candidate locations for the shared endpoint config, in priority order.
fn runtime_endpoint_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(file) = std::env::var("PHOENIX_ENDPOINTS_FILE") {
        if !file.trim().is_empty() {
            paths.push(PathBuf::from(file));
        }
    }
    paths.push(PathBuf::from("config/endpoints.json"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("config/endpoints.json"));
        }
    }
    paths
}

fn runtime_endpoint_value(key: &str) -> Option<serde_json::Value> {
    for path in runtime_endpoint_paths() {
        if let Ok(raw) = std::fs::read_to_string(&path) {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(entry) = value.get(key) {
                    return Some(entry.clone());
                }
            }
        }
    }
    None
}

fn runtime_host() -> String {
    if let Ok(value) = std::env::var("PHOENIX_HOST") {
        let value = value.trim();
        if !value.is_empty() {
            return value.to_string();
        }
    }
    runtime_endpoint_value("host")
        .and_then(|entry| entry.as_str().map(str::to_string))
        .filter(|host| !host.trim().is_empty())
        .unwrap_or_else(|| RUNTIME_HOST_FALLBACK.to_string())
}

fn runtime_port() -> u16 {
    for name in ["PHOENIX_PORT", "PHOENIX_PHOENIX_PORT"] {
        if let Ok(raw) = std::env::var(name) {
            if let Ok(port) = raw.trim().parse::<u16>() {
                return port;
            }
        }
    }
    if let Some(port) = runtime_endpoint_value("phoenix").and_then(|entry| entry.as_u64()) {
        if (1..=65535).contains(&port) {
            return port as u16;
        }
    }
    RUNTIME_PORT_FALLBACK
}

fn runtime_addr() -> String {
    format!("{}:{}", runtime_host(), runtime_port())
}

fn runtime_url() -> String {
    format!("http://{}", runtime_addr())
}

/// The gateway process the shell is working with.
enum ManagedGateway {
    /// Nothing is known to be running.
    None,
    /// A gateway found already running; it is never stopped by this app.
    Adopted,
    /// A gateway started by this app; it is stopped when the app exits.
    Spawned(Child),
}

impl ManagedGateway {
    /// The exit policy for the gateway currently managed.
    fn exit_action(&self) -> ExitAction {
        match self {
            Self::None => ExitAction::Preserve,
            Self::Adopted => gateway::exit_action(GatewayOwnership::Adopted),
            Self::Spawned(_) => gateway::exit_action(GatewayOwnership::Spawned),
        }
    }
}

struct SidecarState(Arc<Mutex<ManagedGateway>>);

impl Drop for SidecarState {
    fn drop(&mut self) {
        stop_backend(&self.0);
    }
}

/// The identity this desktop bundle expects: the version released with it on
/// the configured endpoint.
fn expected_identity() -> ExpectedIdentity {
    ExpectedIdentity {
        // The desktop bundle ships the gateway sidecar, so both come from the
        // same release; the versions are kept in lockstep by a unit test.
        version: env!("CARGO_PKG_VERSION").to_string(),
        endpoint: runtime_addr(),
    }
}

fn candidate_binaries(app: &tauri::AppHandle) -> Vec<PathBuf> {
    let mut list = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            #[cfg(target_os = "windows")]
            {
                list.push(dir.join("phoenix.exe"));
                list.push(dir.join("phoenix-x86_64-pc-windows-msvc.exe"));
            }
            #[cfg(not(target_os = "windows"))]
            list.push(dir.join("phoenix"));
        }
    }
    if let Ok(res_dir) = app.path().resource_dir() {
        #[cfg(target_os = "windows")]
        list.push(res_dir.join("phoenix.exe"));
        #[cfg(not(target_os = "windows"))]
        list.push(res_dir.join("phoenix"));
    }
    list.push(PathBuf::from("phoenix"));
    list.push(PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/release/phoenix.exe"
    )));
    list.push(PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/debug/phoenix.exe"
    )));
    list
}

fn backend_config_path(app: &tauri::AppHandle) -> io::Result<PathBuf> {
    if let Some(path) = std::env::var_os("PHOENIX_CONFIG") {
        return absolute_from_current_dir(PathBuf::from(path));
    }

    let mut candidates = Vec::new();
    if let Ok(current_dir) = std::env::current_dir() {
        candidates.extend(
            ["phoenix.toml", "config.toml", ".phoenix.toml"]
                .into_iter()
                .map(|name| current_dir.join(name)),
        );
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let dir = PathBuf::from(appdata).join("phoenix");
        candidates.push(dir.join("config.toml"));
        candidates.push(dir.join("phoenix.toml"));
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        let dir = PathBuf::from(xdg).join("phoenix");
        candidates.push(dir.join("config.toml"));
        candidates.push(dir.join("phoenix.toml"));
    } else if let Some(home) = std::env::var_os("HOME") {
        let dir = PathBuf::from(home).join(".config").join("phoenix");
        candidates.push(dir.join("config.toml"));
        candidates.push(dir.join("phoenix.toml"));
    }
    if let Some(existing) = candidates.into_iter().find(|path| path.is_file()) {
        return absolute_from_current_dir(existing);
    }

    let data_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|error| io::Error::other(error.to_string()))?;
    fs::create_dir_all(&data_dir)?;
    let config_path = data_dir.join("phoenix.toml");
    let resource_dir = app
        .path()
        .resource_dir()
        .map_err(|error| io::Error::other(error.to_string()))?;
    ensure_desktop_config_file(
        &config_path,
        &resource_dir.join("phoenix.toml.example"),
        &data_dir.join("workspace"),
    )?;
    Ok(config_path)
}

fn absolute_from_current_dir(path: PathBuf) -> io::Result<PathBuf> {
    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

fn ensure_desktop_config_file(
    config_path: &Path,
    template_path: &Path,
    workspace_dir: &Path,
) -> io::Result<()> {
    if config_path.exists() {
        return if config_path.is_file() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Phoenix config path exists and is not a file",
            ))
        };
    }

    fs::create_dir_all(workspace_dir)?;
    let template = fs::read_to_string(template_path)?;
    let workspace = workspace_dir
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let desktop_config = template.replace(
        "workspace_roots = [\".\"]",
        &format!("workspace_roots = [\"{workspace}\"]"),
    );
    write_config_once(config_path, desktop_config.as_bytes())
}

fn write_config_once(config_path: &Path, contents: &[u8]) -> io::Result<()> {
    if config_path.exists() {
        return if config_path.is_file() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Phoenix config path exists and is not a file",
            ))
        };
    }
    let parent = config_path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Phoenix config path has no parent",
        )
    })?;
    fs::create_dir_all(parent)?;
    let mut config = match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(config_path)
    {
        Ok(config) => config,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
        Err(error) => return Err(error),
    };
    if let Err(error) = config.write_all(contents).and_then(|_| config.sync_all()) {
        drop(config);
        let _ = fs::remove_file(config_path);
        return Err(error);
    }
    Ok(())
}

fn spawn_backend(app: &tauri::AppHandle, state: &Arc<Mutex<ManagedGateway>>) -> bool {
    match ensure_gateway(app, state) {
        Ok(identity) => {
            log::info!(
                "Phoenix gateway {} is ready at {}",
                identity.version,
                identity.endpoint
            );
            true
        }
        Err(failure) => {
            let message = failure.describe(&runtime_addr());
            log::error!("{message}");
            eprintln!("phoenix desktop: {message}");
            false
        }
    }
}

/// Adopt a matching gateway, or spawn one and wait for it within one bounded
/// startup budget.
fn ensure_gateway(
    app: &tauri::AppHandle,
    state: &Arc<Mutex<ManagedGateway>>,
) -> Result<GatewayIdentity, StartupFailure> {
    let expected = expected_identity();
    match gateway::decide_adoption(gateway::probe_gateway(&expected.endpoint), &expected) {
        Adoption::Adopt(identity) => {
            record_adopted(state);
            Ok(identity)
        }
        Adoption::Reject(mismatch) => Err(StartupFailure::Identity(mismatch)),
        Adoption::Spawn => spawn_gateway(
            app,
            state,
            &expected,
            Instant::now() + BACKEND_STARTUP_TIMEOUT,
        ),
    }
}

/// Record that the running gateway belongs to someone else, so exit preserves it.
fn record_adopted(state: &Arc<Mutex<ManagedGateway>>) {
    match state.lock() {
        Ok(mut guard) => {
            if matches!(&*guard, ManagedGateway::None) {
                *guard = ManagedGateway::Adopted;
            }
        }
        Err(_) => {
            log::warn!("The Phoenix gateway state lock is poisoned; adoption was not recorded")
        }
    }
}

fn spawn_gateway(
    app: &tauri::AppHandle,
    state: &Arc<Mutex<ManagedGateway>>,
    expected: &ExpectedIdentity,
    deadline: Instant,
) -> Result<GatewayIdentity, StartupFailure> {
    let config_path = backend_config_path(app).map_err(|error| StartupFailure::Configuration {
        detail: error.to_string(),
    })?;

    let resource_dist = app
        .path()
        .resource_dir()
        .ok()
        .map(|d| d.join("dist"))
        .filter(|d| d.is_dir());
    let resource_installer = app
        .path()
        .resource_dir()
        .ok()
        .map(|dir| dir.join("install-surrealdb.ps1"))
        .filter(|path| path.is_file());

    let mut tried = Vec::new();
    let mut last_failure = None;
    for program in candidate_binaries(app) {
        if Instant::now() >= deadline {
            log::warn!(
                "The Phoenix gateway startup budget of {}s is exhausted",
                BACKEND_STARTUP_TIMEOUT.as_secs()
            );
            break;
        }
        if !candidate_is_launchable(&program) {
            continue;
        }
        let display = program.display().to_string();
        tried.push(display.clone());
        let mut cmd = Command::new(&program);
        cmd.arg("serve")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .env("PHOENIX_CONFIG", &config_path);
        if let Some(config_dir) = config_path.parent() {
            cmd.current_dir(config_dir);
        }
        if let Some(dist) = &resource_dist {
            cmd.env(FRONTEND_DIR_ENV, dist);
        }
        if let Some(installer) = &resource_installer {
            cmd.env(SURREAL_INSTALLER_ENV, installer);
        }
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(error) => {
                log::warn!("Could not launch Phoenix gateway {display}: {error}");
                continue;
            }
        };
        log::info!(
            "Started Phoenix gateway {display} for {}",
            expected.endpoint
        );
        match state.lock() {
            Ok(mut guard) => *guard = ManagedGateway::Spawned(child),
            Err(_) => {
                log::warn!("The Phoenix gateway state lock is poisoned; stopping the new gateway");
                stop_spawned(&mut child);
                return Err(StartupFailure::NotReady {
                    binary: display,
                    failure: ReadinessFailure::ChildUninspectable {
                        detail: "the gateway state lock is poisoned".to_string(),
                    },
                });
            }
        }

        let budget = deadline.saturating_duration_since(Instant::now());
        let started = Instant::now();
        loop {
            let probe = gateway::probe_gateway(&expected.endpoint);
            // The child is ours, so any Phoenix identity on the endpoint means
            // it is up. Version equality is enforced only before adopting a
            // pre-existing listener, where the process is not known to be ours.
            let ready = matches!(&probe, ProbeOutcome::Identified(identity) if identity.endpoint == expected.endpoint);
            let observation = observe_child(state);
            match gateway::classify_wait(ready, observation, started.elapsed(), budget) {
                WaitDecision::Ready => match probe {
                    ProbeOutcome::Identified(identity) => return Ok(identity),
                    _ => {
                        return Err(StartupFailure::NotReady {
                            binary: display,
                            failure: ReadinessFailure::ChildUninspectable {
                                detail: "the gateway reported ready without an identity"
                                    .to_string(),
                            },
                        });
                    }
                },
                WaitDecision::KeepWaiting => std::thread::sleep(READINESS_POLL_INTERVAL),
                WaitDecision::Failed(failure) => {
                    log::warn!("{}", failure.describe(&display, &expected.endpoint));
                    if matches!(failure, ReadinessFailure::TimedOut { .. }) {
                        log::warn!("Last identity probe: {}", probe.describe());
                    }
                    stop_backend(state);
                    last_failure = Some((display, failure));
                    break;
                }
            }
        }
    }

    Err(match last_failure {
        Some((binary, failure)) => StartupFailure::NotReady { binary, failure },
        None => StartupFailure::NoBinary { tried },
    })
}

/// A candidate with a directory component must exist; a bare name is left to
/// the operating system's `PATH` lookup.
fn candidate_is_launchable(program: &Path) -> bool {
    match program.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => program.is_file(),
        _ => true,
    }
}

fn observe_child(state: &Arc<Mutex<ManagedGateway>>) -> ChildObservation {
    let Ok(mut guard) = state.lock() else {
        return ChildObservation::Uninspectable("the gateway state lock is poisoned".to_string());
    };
    match &mut *guard {
        ManagedGateway::Spawned(child) => match child.try_wait() {
            Ok(Some(status)) => ChildObservation::Exited(status.to_string()),
            Ok(None) => ChildObservation::Running,
            Err(error) => ChildObservation::Uninspectable(error.to_string()),
        },
        ManagedGateway::None | ManagedGateway::Adopted => {
            ChildObservation::Uninspectable("the spawned gateway is no longer tracked".to_string())
        }
    }
}

/// What stopping the gateway actually did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShutdownOutcome {
    /// No gateway was managed.
    Nothing,
    /// The gateway was adopted and left running.
    Preserved,
    /// The spawned gateway was stopped.
    Stopped,
}

/// Stop the gateway only when this app owns it.
fn stop_backend(state: &Arc<Mutex<ManagedGateway>>) -> ShutdownOutcome {
    let Ok(mut guard) = state.lock() else {
        log::warn!("The Phoenix gateway state lock is poisoned; leaving the gateway running");
        return ShutdownOutcome::Nothing;
    };
    let gateway = std::mem::replace(&mut *guard, ManagedGateway::None);
    drop(guard);
    match (gateway.exit_action(), gateway) {
        (ExitAction::Terminate, ManagedGateway::Spawned(mut child)) => {
            stop_spawned(&mut child);
            ShutdownOutcome::Stopped
        }
        (_, ManagedGateway::Adopted) => {
            log::info!(
                "Phoenix gateway at {} is managed outside this app; leaving it running",
                runtime_addr()
            );
            ShutdownOutcome::Preserved
        }
        _ => ShutdownOutcome::Nothing,
    }
}

/// Ask the gateway to drain, wait for the grace period, then terminate its tree.
fn stop_spawned(child: &mut Child) {
    match child.try_wait() {
        Ok(Some(status)) => {
            log::debug!("Phoenix gateway already exited: {status}");
            if let Err(error) = child.wait() {
                log::warn!("Could not reap the Phoenix gateway process: {error}");
            }
            return;
        }
        Ok(None) => {}
        Err(error) => {
            log::warn!("Could not inspect the Phoenix gateway before stopping it: {error}");
            if let Err(error) = child.kill() {
                log::debug!("Phoenix gateway kill request returned: {error}");
            }
            if let Err(error) = child.wait() {
                log::warn!("Could not reap the Phoenix gateway process: {error}");
            }
            return;
        }
    }
    request_graceful_stop(child.id());
    if wait_for_exit(child, BACKEND_SHUTDOWN_GRACE) {
        log::info!("Phoenix gateway stopped gracefully");
        return;
    }
    log::warn!(
        "Phoenix gateway did not stop within {}s; terminating its process tree",
        BACKEND_SHUTDOWN_GRACE.as_secs()
    );
    terminate_tree(child);
}

/// Best-effort drain request. Windows console processes usually cannot be
/// signalled gracefully without unsafe console APIs, so this may fail fast and
/// fall through to the bounded wait and the forced tree termination.
fn request_graceful_stop(pid: u32) {
    #[cfg(target_os = "windows")]
    let (program, args) = (
        "taskkill",
        vec!["/PID".to_string(), pid.to_string(), "/T".to_string()],
    );
    #[cfg(not(target_os = "windows"))]
    let (program, args) = ("kill", vec!["-TERM".to_string(), pid.to_string()]);
    let mut command = Command::new(program);
    command
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    match command.status() {
        Ok(status) if status.success() => {
            log::debug!("Asked the Phoenix gateway to stop gracefully");
        }
        Ok(status) => log::debug!("The graceful stop request exited with {status}"),
        Err(error) => log::debug!("The graceful stop request could not be run: {error}"),
    }
}

fn wait_for_exit(child: &mut Child, grace: Duration) -> bool {
    let deadline = Instant::now() + grace;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Ok(None) => return false,
            Err(error) => {
                log::warn!("Could not inspect the Phoenix gateway while stopping it: {error}");
                return false;
            }
        }
    }
}

fn terminate_tree(child: &mut Child) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // Kill the full process tree so a managed SurrealDB sidecar is not orphaned.
        let mut command = Command::new("taskkill");
        command
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        match command.status() {
            Ok(status) if status.success() => {}
            Ok(status) => log::warn!("taskkill exited with {status}"),
            Err(error) => log::warn!("taskkill could not be run: {error}"),
        }
    }
    if let Err(error) = child.kill() {
        log::debug!("Phoenix gateway kill request returned: {error}");
    }
    if let Err(error) = child.wait() {
        log::warn!("Could not reap the Phoenix gateway process: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ensure_desktop_config_file, log_level, stop_backend, ExitAction, ManagedGateway,
        ShutdownOutcome,
    };
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let id = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir()
                .join(format!("phoenix-desktop-tests-{}-{id}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_adopted_gateway_is_preserved_on_stop() {
        let state = Arc::new(Mutex::new(ManagedGateway::Adopted));
        assert_eq!(stop_backend(&state), ShutdownOutcome::Preserved);
        assert!(matches!(&*state.lock().unwrap(), ManagedGateway::None));
    }

    #[test]
    fn no_gateway_reports_nothing_to_stop() {
        let state = Arc::new(Mutex::new(ManagedGateway::None));
        assert_eq!(stop_backend(&state), ShutdownOutcome::Nothing);
    }

    #[test]
    fn the_exit_policy_follows_ownership() {
        assert_eq!(ManagedGateway::Adopted.exit_action(), ExitAction::Preserve);
        assert_eq!(ManagedGateway::None.exit_action(), ExitAction::Preserve);
    }

    #[test]
    fn development_builds_log_debug_while_release_builds_log_warnings() {
        assert_eq!(log_level(true), log::LevelFilter::Debug);
        assert_eq!(log_level(false), log::LevelFilter::Warn);
    }

    #[test]
    fn desktop_config_uses_stable_workspace_and_preserves_existing_settings() {
        let temp = TestDirectory::new();
        let config = temp.0.join("data").join("phoenix.toml");
        let template = temp.0.join("phoenix.toml.example");
        let workspace = temp.0.join("data").join("workspace");
        std::fs::write(
            &template,
            "[server]\nport = 8181\n[security]\nworkspace_roots = [\".\"]\n",
        )
        .unwrap();

        ensure_desktop_config_file(&config, &template, &workspace).unwrap();
        let generated = std::fs::read_to_string(&config).unwrap();
        assert!(generated.contains("workspace_roots = [\""));
        assert!(!generated.contains("workspace_roots = [\".\"]"));
        assert!(workspace.is_dir());

        std::fs::write(&config, "operator setting\n").unwrap();
        ensure_desktop_config_file(&config, &template, &workspace).unwrap();
        assert_eq!(
            std::fs::read_to_string(&config).unwrap(),
            "operator setting\n"
        );
    }
}

#[cfg(target_os = "windows")]
fn is_autostart_enabled() -> bool {
    use std::os::windows::process::CommandExt;
    Command::new("reg")
        .args(["query", RUN_KEY, "/v", RUN_VALUE])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(not(target_os = "windows"))]
fn is_autostart_enabled() -> bool {
    false
}

#[cfg(target_os = "windows")]
fn set_autostart_enabled(enable: bool) {
    use std::os::windows::process::CommandExt;
    if enable {
        if let Ok(exe) = std::env::current_exe() {
            let quoted = format!("\"{}\"", exe.display());
            let _ = Command::new("reg")
                .args([
                    "add", RUN_KEY, "/v", RUN_VALUE, "/t", "REG_SZ", "/d", &quoted, "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    } else {
        let _ = Command::new("reg")
            .args(["delete", RUN_KEY, "/v", RUN_VALUE, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(not(target_os = "windows"))]
fn set_autostart_enabled(_enable: bool) {}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Log verbosity for the desktop shell: full diagnostics in development
/// builds, warnings only in release builds where log processing is expensive.
fn log_level(debug_build: bool) -> log::LevelFilter {
    if debug_build {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Warn
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let sidecar: Arc<Mutex<ManagedGateway>> = Arc::new(Mutex::new(ManagedGateway::None));
    let sidecar_for_setup = sidecar.clone();

    tauri::Builder::default()
        .manage(SidecarState(sidecar.clone()))
        .setup(move |app| {
            app.handle().plugin(
                tauri_plugin_log::Builder::new()
                    .level(log_level(cfg!(debug_assertions)))
                    .max_file_size(5 * 1024 * 1024)
                    .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepOne)
                    .targets([tauri_plugin_log::Target::new(
                        tauri_plugin_log::TargetKind::LogDir {
                            file_name: Some("phoenix-desktop".to_string()),
                        },
                    )])
                    .build(),
            )?;

            // Start (or adopt) the gateway without blocking the tray and
            // window handlers; the shared state keeps ownership and shutdown
            // semantics identical to a synchronous start.
            let startup_handle = app.handle().clone();
            std::thread::spawn(move || {
                if !spawn_backend(&startup_handle, &sidecar_for_setup) {
                    eprintln!(
                        "phoenix desktop: the runtime did not come up on {}",
                        runtime_url()
                    );
                }
            });

            let show = MenuItem::with_id(app, "show", "Open Phoenix", true, None::<&str>)?;
            let autostart = CheckMenuItem::with_id(
                app,
                "autostart",
                "Start at Windows Login",
                true,
                is_autostart_enabled(),
                None::<&str>,
            )?;
            let restart = MenuItem::with_id(app, "restart", "Restart Engine", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Phoenix", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &autostart, &restart, &sep, &quit])?;

            let autostart_item = autostart.clone();
            TrayIconBuilder::with_id("phoenix-tray")
                .icon(
                    app.default_window_icon()
                        .expect("the bundle ships a window icon")
                        .clone(),
                )
                .tooltip(format!("Phoenix — Local AI Agent ({})", runtime_addr()))
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "show" => show_main_window(app),
                    "autostart" => {
                        let next = autostart_item.is_checked().unwrap_or(false);
                        set_autostart_enabled(next);
                    }
                    "restart" => {
                        let state = app.state::<SidecarState>().0.clone();
                        let handle = app.clone();
                        std::thread::spawn(move || {
                            stop_backend(&state);
                            if !spawn_backend(&handle, &state) {
                                log::error!("Phoenix gateway restart failed at {}", runtime_addr());
                            }
                        });
                    }
                    "quit" => {
                        let state = app.state::<SidecarState>().0.clone();
                        stop_backend(&state);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        if let Some(window) = tray.app_handle().get_webview_window("main") {
                            let visible = window.is_visible().unwrap_or(false);
                            if visible {
                                let _ = window.hide();
                            } else {
                                show_main_window(tray.app_handle());
                            }
                        }
                    }
                })
                .build(app)?;

            if let Some(window) = app.get_webview_window("main") {
                let window_clone = window.clone();
                window.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = window_clone.hide();
                    }
                });
            }

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while building tauri application");
}
