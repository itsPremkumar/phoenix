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
use std::process::{Child, Command, ExitStatus, Stdio};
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
const PROCESS_EXIT_POLL_INTERVAL: Duration = Duration::from_millis(100);
/// Local control tools should finish quickly; a timeout must not wedge the tray.
const PROCESS_CONTROL_TIMEOUT: Duration = Duration::from_secs(2);
/// After issuing a force stop, bound how long the desktop waits for confirmation.
const PROCESS_TERMINATION_CONFIRM_TIMEOUT: Duration = Duration::from_secs(1);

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
            if let Some(port) = parse_runtime_port(&raw) {
                return port;
            }
        }
    }
    if let Some(port) = runtime_endpoint_value("phoenix").and_then(|entry| entry.as_u64()) {
        if let Ok(port) = u16::try_from(port) {
            if port > 0 {
                return port;
            }
        }
    }
    RUNTIME_PORT_FALLBACK
}

fn parse_runtime_port(raw: &str) -> Option<u16> {
    raw.trim().parse::<u16>().ok().filter(|port| *port > 0)
}

fn runtime_addr() -> String {
    format_runtime_addr(&runtime_host(), runtime_port())
}

fn format_runtime_addr(host: &str, port: u16) -> String {
    if host.starts_with('[') && host.ends_with(']') {
        format!("{host}:{port}")
    } else if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

fn runtime_url() -> String {
    format!("http://{}", runtime_addr())
}

/// The gateway process the shell is working with.
enum ManagedGateway {
    /// Nothing is known to be running.
    None,
    /// The desktop app is exiting; no startup attempt may claim the endpoint.
    Stopped,
    /// One caller owns endpoint discovery and any process launch in progress.
    Starting(Arc<()>),
    /// A gateway found already running; it is never stopped by this app.
    Adopted,
    /// A gateway started by this app; it is stopped when the app exits.
    Spawned { token: Arc<()>, child: Child },
}

impl ManagedGateway {
    /// The exit policy for the gateway currently managed.
    fn exit_action(&self) -> ExitAction {
        match self {
            Self::None | Self::Stopped | Self::Starting(_) => ExitAction::Preserve,
            Self::Adopted => gateway::exit_action(GatewayOwnership::Adopted),
            Self::Spawned { .. } => gateway::exit_action(GatewayOwnership::Spawned),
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
            append_bundled_binary_candidates(&mut list, dir);
        }
    }
    if let Ok(res_dir) = app.path().resource_dir() {
        append_bundled_binary_candidates(&mut list, &res_dir);
    }
    list.push(PathBuf::from("phoenix"));
    list.extend(repository_binary_candidates());
    list
}

fn append_bundled_binary_candidates(candidates: &mut Vec<PathBuf>, directory: &Path) {
    let sidecar = sidecar_binary_name();
    candidates.push(directory.join(&sidecar));
    candidates.push(directory.join("bin").join(&sidecar));
    candidates.push(directory.join("phoenix"));
    #[cfg(target_os = "windows")]
    candidates.push(directory.join("phoenix.exe"));
}

fn sidecar_binary_name() -> String {
    let mut name = format!("phoenix-{}", env!("PHOENIX_TAURI_TARGET"));
    if cfg!(target_os = "windows") {
        name.push_str(".exe");
    }
    name
}

fn repository_binary_candidates() -> [PathBuf; 2] {
    let target_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    #[cfg(target_os = "windows")]
    let executable = "phoenix.exe";
    #[cfg(not(target_os = "windows"))]
    let executable = "phoenix";

    [
        target_dir.join("release").join(executable),
        target_dir.join("debug").join(executable),
    ]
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

fn config_path_is_existing_file(config_path: &Path) -> io::Result<bool> {
    if !config_path.exists() {
        return Ok(false);
    }
    if config_path.is_file() {
        return Ok(true);
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        "Phoenix config path exists and is not a file",
    ))
}

fn ensure_desktop_config_file(
    config_path: &Path,
    template_path: &Path,
    workspace_dir: &Path,
) -> io::Result<()> {
    if config_path_is_existing_file(config_path)? {
        return Ok(());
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
    if config_path_is_existing_file(config_path)? {
        return Ok(());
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
        if let Err(cleanup_error) = fs::remove_file(config_path) {
            if cleanup_error.kind() != io::ErrorKind::NotFound {
                log::warn!(
                    "Could not remove incomplete Phoenix config {}: {cleanup_error}",
                    config_path.display()
                );
            }
        }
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
    let started = Instant::now();
    let deadline = started + BACKEND_STARTUP_TIMEOUT;
    loop {
        if let Some(token) = reserve_start(state)? {
            loop {
                if !startup_is_current(state, &token) {
                    return Err(StartupFailure::Cancelled);
                }
                match gateway::decide_adoption(
                    gateway::probe_gateway(&expected.endpoint),
                    &expected,
                ) {
                    Adoption::Adopt(identity) => {
                        return if record_adopted(state, &token) {
                            Ok(identity)
                        } else {
                            Err(StartupFailure::Cancelled)
                        };
                    }
                    Adoption::Reject(mismatch) => {
                        release_start(state, &token);
                        return Err(StartupFailure::Identity(mismatch));
                    }
                    Adoption::Spawn => {
                        let result = spawn_gateway(app, state, &expected, &token, deadline);
                        if result.is_err() {
                            release_start(state, &token);
                        }
                        return result;
                    }
                    Adoption::WaitForReady if Instant::now() >= deadline => {
                        release_start(state, &token);
                        return Err(StartupFailure::ExistingGatewayNotReady {
                            waited: started.elapsed(),
                        });
                    }
                    Adoption::WaitForReady => std::thread::sleep(READINESS_POLL_INTERVAL),
                }
            }
        }

        match gateway::decide_adoption(gateway::probe_gateway(&expected.endpoint), &expected) {
            Adoption::Adopt(identity) => return Ok(identity),
            Adoption::Reject(mismatch) => return Err(StartupFailure::Identity(mismatch)),
            Adoption::Spawn | Adoption::WaitForReady if Instant::now() >= deadline => {
                return Err(StartupFailure::StartupInProgress {
                    waited: started.elapsed(),
                });
            }
            Adoption::Spawn | Adoption::WaitForReady => {
                std::thread::sleep(READINESS_POLL_INTERVAL);
            }
        }
    }
}

/// Claim one startup attempt so setup and tray restart cannot launch two sidecars.
fn reserve_start(state: &Arc<Mutex<ManagedGateway>>) -> Result<Option<Arc<()>>, StartupFailure> {
    let mut guard = state.lock().map_err(|error| StartupFailure::Lifecycle {
        detail: format!("the gateway state lock was poisoned: {error}"),
    })?;
    match &*guard {
        ManagedGateway::None | ManagedGateway::Adopted => {
            let token = Arc::new(());
            *guard = ManagedGateway::Starting(token.clone());
            Ok(Some(token))
        }
        ManagedGateway::Stopped => Err(StartupFailure::Cancelled),
        ManagedGateway::Starting(_) | ManagedGateway::Spawned { .. } => Ok(None),
    }
}

fn startup_is_current(state: &Arc<Mutex<ManagedGateway>>, token: &Arc<()>) -> bool {
    let Ok(guard) = state.lock() else {
        return false;
    };
    matches!(&*guard, ManagedGateway::Starting(active) if Arc::ptr_eq(active, token))
        || matches!(&*guard, ManagedGateway::Spawned { token: active, .. } if Arc::ptr_eq(active, token))
}

fn release_start(state: &Arc<Mutex<ManagedGateway>>, token: &Arc<()>) {
    let Ok(mut guard) = state.lock() else {
        log::warn!("The Phoenix gateway state lock is poisoned; startup reservation was retained");
        return;
    };
    if matches!(&*guard, ManagedGateway::Starting(active) if Arc::ptr_eq(active, token)) {
        *guard = ManagedGateway::None;
    }
}

/// Record adoption only while the caller still owns the startup reservation.
fn record_adopted(state: &Arc<Mutex<ManagedGateway>>, token: &Arc<()>) -> bool {
    let Ok(mut guard) = state.lock() else {
        log::warn!("The Phoenix gateway state lock is poisoned; adoption was not recorded");
        return false;
    };
    if matches!(&*guard, ManagedGateway::Starting(active) if Arc::ptr_eq(active, token)) {
        *guard = ManagedGateway::Adopted;
        true
    } else {
        false
    }
}

fn stop_spawned_for_retry(state: &Arc<Mutex<ManagedGateway>>, token: &Arc<()>) -> bool {
    let Ok(mut guard) = state.lock() else {
        log::warn!(
            "The Phoenix gateway state lock is poisoned; the failed process remains tracked"
        );
        return false;
    };
    let stopped = match &mut *guard {
        ManagedGateway::Spawned {
            token: active,
            child,
        } if Arc::ptr_eq(active, token) => stop_spawned(child),
        _ => false,
    };
    if stopped {
        *guard = ManagedGateway::Starting(token.clone());
    }
    stopped
}

fn spawn_gateway(
    app: &tauri::AppHandle,
    state: &Arc<Mutex<ManagedGateway>>,
    expected: &ExpectedIdentity,
    token: &Arc<()>,
    deadline: Instant,
) -> Result<GatewayIdentity, StartupFailure> {
    let config_path = backend_config_path(app).map_err(|error| StartupFailure::Configuration {
        detail: error.to_string(),
    })?;

    let resource_dir = match app.path().resource_dir() {
        Ok(directory) => Some(directory),
        Err(error) => {
            log::debug!("The Phoenix desktop resource directory is unavailable: {error}");
            None
        }
    };
    let resource_dist = resource_dir
        .as_ref()
        .map(|directory| directory.join("dist"))
        .filter(|directory| directory.is_dir());
    let resource_installer = resource_dir
        .as_ref()
        .map(|directory| directory.join("install-surrealdb.ps1"))
        .filter(|path| path.is_file());

    let mut tried = Vec::new();
    let mut last_failure = None;
    for program in candidate_binaries(app) {
        if !startup_is_current(state, token) {
            return Err(StartupFailure::Cancelled);
        }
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
        let launch_result = {
            let mut guard = state.lock().map_err(|error| StartupFailure::Lifecycle {
                detail: format!("the gateway state lock was poisoned: {error}"),
            })?;
            if !matches!(&*guard, ManagedGateway::Starting(active) if Arc::ptr_eq(active, token)) {
                return Err(StartupFailure::Cancelled);
            }
            match cmd.spawn() {
                Ok(child) => {
                    *guard = ManagedGateway::Spawned {
                        token: token.clone(),
                        child,
                    };
                    Ok(())
                }
                Err(error) => Err(error),
            }
        };
        if let Err(error) = launch_result {
            log::warn!("Could not launch Phoenix gateway {display}: {error}");
            continue;
        }
        log::info!(
            "Started Phoenix gateway {display} for {}",
            expected.endpoint
        );

        let budget = deadline.saturating_duration_since(Instant::now());
        let started = Instant::now();
        loop {
            let probe = gateway::probe_gateway(&expected.endpoint);
            let ready = match gateway::decide_adoption(probe.clone(), expected) {
                Adoption::Adopt(_) => true,
                Adoption::Spawn | Adoption::WaitForReady => false,
                Adoption::Reject(mismatch) => {
                    let failure = StartupFailure::Identity(mismatch);
                    log::warn!("{}", failure.describe(&expected.endpoint));
                    if !stop_spawned_for_retry(state, token) {
                        return Err(StartupFailure::Cancelled);
                    }
                    return Err(failure);
                }
            };
            let observation = observe_child(state, token);
            match gateway::classify_wait(ready, observation, started.elapsed(), budget) {
                WaitDecision::Ready => {
                    if !startup_is_current(state, token) {
                        return Err(StartupFailure::Cancelled);
                    }
                    match probe {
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
                    }
                }
                WaitDecision::KeepWaiting => std::thread::sleep(READINESS_POLL_INTERVAL),
                WaitDecision::Failed(failure) => {
                    log::warn!("{}", failure.describe(&display, &expected.endpoint));
                    if matches!(failure, ReadinessFailure::TimedOut { .. }) {
                        log::warn!("Last identity probe: {}", probe.describe());
                    }
                    if !stop_spawned_for_retry(state, token) {
                        return Err(StartupFailure::Cancelled);
                    }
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

fn observe_child(state: &Arc<Mutex<ManagedGateway>>, token: &Arc<()>) -> ChildObservation {
    let Ok(mut guard) = state.lock() else {
        return ChildObservation::Uninspectable("the gateway state lock is poisoned".to_string());
    };
    match &mut *guard {
        ManagedGateway::Spawned {
            token: active,
            child,
        } if Arc::ptr_eq(active, token) => match child.try_wait() {
            Ok(Some(status)) => ChildObservation::Exited(status.to_string()),
            Ok(None) => ChildObservation::Running,
            Err(error) => ChildObservation::Uninspectable(error.to_string()),
        },
        _ => ChildObservation::Uninspectable(
            "gateway startup was cancelled or is no longer tracked".to_string(),
        ),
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
    /// The OS did not confirm that the spawned gateway exited.
    Unconfirmed,
}

/// Stop the gateway only when this app owns it.
fn stop_backend(state: &Arc<Mutex<ManagedGateway>>) -> ShutdownOutcome {
    stop_managed_gateway(state, true)
}

fn restart_backend(state: &Arc<Mutex<ManagedGateway>>) -> ShutdownOutcome {
    stop_managed_gateway(state, false)
}

fn stop_managed_gateway(
    state: &Arc<Mutex<ManagedGateway>>,
    shutting_down: bool,
) -> ShutdownOutcome {
    let Ok(mut guard) = state.lock() else {
        log::warn!("The Phoenix gateway state lock is poisoned; leaving the gateway running");
        return ShutdownOutcome::Nothing;
    };
    if !shutting_down && matches!(&*guard, ManagedGateway::Stopped) {
        return ShutdownOutcome::Nothing;
    }
    let replacement = if shutting_down {
        ManagedGateway::Stopped
    } else {
        ManagedGateway::None
    };
    let gateway = std::mem::replace(&mut *guard, replacement);
    let outcome = match (gateway.exit_action(), gateway) {
        (ExitAction::Terminate, ManagedGateway::Spawned { token, mut child }) => {
            if stop_spawned(&mut child) {
                ShutdownOutcome::Stopped
            } else {
                if !shutting_down {
                    *guard = ManagedGateway::Spawned { token, child };
                }
                ShutdownOutcome::Unconfirmed
            }
        }
        (_, ManagedGateway::Adopted) => {
            log::info!(
                "Phoenix gateway at {} is managed outside this app; leaving it running",
                runtime_addr()
            );
            ShutdownOutcome::Preserved
        }
        (_, ManagedGateway::Starting(_) | ManagedGateway::Stopped) => ShutdownOutcome::Nothing,
        _ => ShutdownOutcome::Nothing,
    };
    drop(guard);
    outcome
}

/// Ask the gateway to drain, wait for the grace period, then terminate its tree.
fn stop_spawned(child: &mut Child) -> bool {
    match child.try_wait() {
        Ok(Some(status)) => {
            log::debug!("Phoenix gateway already exited: {status}");
            return true;
        }
        Ok(None) => {}
        Err(error) => {
            log::warn!("Could not inspect the Phoenix gateway before stopping it: {error}");
            return terminate_tree(child);
        }
    }
    request_graceful_stop(child.id());
    if wait_for_exit(child, BACKEND_SHUTDOWN_GRACE) {
        log::info!("Phoenix gateway stopped gracefully");
        return true;
    }
    log::warn!(
        "Phoenix gateway did not stop within {}s; terminating its process tree",
        BACKEND_SHUTDOWN_GRACE.as_secs()
    );
    terminate_tree(child)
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
    match run_bounded_command(program, &args, PROCESS_CONTROL_TIMEOUT) {
        Ok(status) if status.success() => {
            log::debug!("Asked the Phoenix gateway to stop gracefully");
        }
        Ok(status) => log::debug!("The graceful stop request exited with {status}"),
        Err(error) => log::debug!("The graceful stop request could not be completed: {error}"),
    }
}

fn run_bounded_command(
    program: &str,
    args: &[String],
    timeout: Duration,
) -> io::Result<ExitStatus> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut process = command.spawn()?;
    if wait_for_exit(&mut process, timeout) {
        return process
            .try_wait()?
            .ok_or_else(|| io::Error::other("the child exited without a process status"));
    }
    log::warn!("The process control command exceeded its time limit");
    if let Err(error) = process.kill() {
        log::warn!("Could not stop the timed-out process control command: {error}");
    }
    if !wait_for_exit(&mut process, PROCESS_TERMINATION_CONFIRM_TIMEOUT) {
        log::error!("Could not confirm that the process control command exited");
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "the process control command exceeded its time limit",
    ))
}

fn wait_for_exit(child: &mut Child, grace: Duration) -> bool {
    let deadline = Instant::now() + grace;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) if Instant::now() < deadline => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                std::thread::sleep(remaining.min(PROCESS_EXIT_POLL_INTERVAL));
            }
            Ok(None) => return false,
            Err(error) => {
                log::warn!("Could not inspect a child process while waiting for shutdown: {error}");
                return false;
            }
        }
    }
}

fn terminate_tree(child: &mut Child) -> bool {
    #[cfg(target_os = "windows")]
    {
        // Kill the full process tree so a managed SurrealDB sidecar is not orphaned.
        let args = vec![
            "/PID".to_string(),
            child.id().to_string(),
            "/T".to_string(),
            "/F".to_string(),
        ];
        match run_bounded_command("taskkill", &args, PROCESS_CONTROL_TIMEOUT) {
            Ok(status) if status.success() => {}
            Ok(status) => log::warn!("taskkill exited with {status}"),
            Err(error) => {
                log::warn!("taskkill could not confirm process-tree termination: {error}")
            }
        }
    }
    if let Err(error) = child.kill() {
        log::debug!("Phoenix gateway kill request returned: {error}");
    }
    if wait_for_exit(child, PROCESS_TERMINATION_CONFIRM_TIMEOUT) {
        true
    } else {
        log::error!("Could not confirm that the Phoenix gateway process exited");
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{
        config_path_is_existing_file, ensure_desktop_config_file, log_level, record_adopted,
        release_start, reserve_start, restart_backend, startup_is_current, stop_backend,
        wait_for_exit, ExitAction, ManagedGateway, ShutdownOutcome,
    };
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::{Arc, Barrier, Mutex};
    use std::time::{Duration, Instant};

    const TEST_ENDPOINT_V4: &str = "127.0.0.1:8181";
    const TEST_ENDPOINT_V6: &str = "[::1]:8181";

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Result<Self, Box<dyn std::error::Error>> {
            let id = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos();
            let path = std::env::temp_dir()
                .join(format!("phoenix-desktop-tests-{}-{id}", std::process::id()));
            std::fs::create_dir_all(&path)?;
            Ok(Self(path))
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            if let Err(error) = std::fs::remove_dir_all(&self.0) {
                log::debug!("Could not remove Phoenix desktop test directory: {error}");
            }
        }
    }

    fn assert_stop_marks_gateway_stopped(
        gateway: ManagedGateway,
        expected: ShutdownOutcome,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let state = Arc::new(Mutex::new(gateway));
        assert_eq!(stop_backend(&state), expected);
        let guard = state
            .lock()
            .map_err(|_| std::io::Error::other("the gateway state lock was poisoned"))?;
        assert!(matches!(&*guard, ManagedGateway::Stopped));
        Ok(())
    }

    #[test]
    fn runtime_port_rejects_zero_and_invalid_values() {
        assert_eq!(super::parse_runtime_port("0"), None);
        assert_eq!(super::parse_runtime_port("invalid"), None);
        assert_eq!(super::parse_runtime_port(" 8181 "), Some(8_181));
    }

    #[test]
    fn runtime_endpoint_brackets_ipv6_hosts() {
        assert_eq!(super::format_runtime_addr("::1", 8_181), TEST_ENDPOINT_V6);
        assert_eq!(super::format_runtime_addr("[::1]", 8_181), TEST_ENDPOINT_V6);
        assert_eq!(
            super::format_runtime_addr("127.0.0.1", 8_181),
            TEST_ENDPOINT_V4
        );
    }

    #[test]
    fn development_gateway_candidates_use_the_host_executable_name() {
        #[cfg(target_os = "windows")]
        let expected_name = "phoenix.exe";
        #[cfg(not(target_os = "windows"))]
        let expected_name = "phoenix";

        assert!(super::repository_binary_candidates().iter().all(|path| path
            .file_name()
            .is_some_and(|name| name.to_string_lossy() == expected_name)));
    }

    #[test]
    fn bundled_gateway_candidate_uses_the_compiled_tauri_target() {
        let expected = format!(
            "phoenix-{}{}",
            env!("PHOENIX_TAURI_TARGET"),
            if cfg!(target_os = "windows") {
                ".exe"
            } else {
                ""
            }
        );
        assert_eq!(super::sidecar_binary_name(), expected);
    }

    #[test]
    fn bundled_gateway_candidate_order_is_shared_for_each_directory() {
        let directory = Path::new("phoenix-bundle");
        let sidecar = super::sidecar_binary_name();
        let mut expected = vec![
            directory.join(&sidecar),
            directory.join("bin").join(&sidecar),
            directory.join("phoenix"),
        ];
        #[cfg(target_os = "windows")]
        expected.push(directory.join("phoenix.exe"));

        let mut actual = Vec::new();
        super::append_bundled_binary_candidates(&mut actual, directory);
        assert_eq!(actual, expected);
    }

    #[test]
    fn an_adopted_gateway_is_preserved_on_stop() -> Result<(), Box<dyn std::error::Error>> {
        assert_stop_marks_gateway_stopped(ManagedGateway::Adopted, ShutdownOutcome::Preserved)
    }

    #[test]
    fn no_gateway_reports_nothing_to_stop() -> Result<(), Box<dyn std::error::Error>> {
        assert_stop_marks_gateway_stopped(ManagedGateway::None, ShutdownOutcome::Nothing)
    }

    #[test]
    fn shutdown_wait_returns_at_its_deadline_for_a_live_child(
    ) -> Result<(), Box<dyn std::error::Error>> {
        if std::env::var_os("PHOENIX_TAURI_INTERNAL_TEST_SHUTDOWN_CHILD").is_some() {
            std::thread::sleep(Duration::from_secs(2));
            return Ok(());
        }

        let executable = std::env::current_exe()?;
        let mut child = Command::new(executable)
            .args([
                "--exact",
                "tests::shutdown_wait_returns_at_its_deadline_for_a_live_child",
            ])
            .env("PHOENIX_TAURI_INTERNAL_TEST_SHUTDOWN_CHILD", "1")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        let started = Instant::now();
        let stopped_early = wait_for_exit(&mut child, Duration::from_millis(20));
        let elapsed = started.elapsed();
        if stopped_early {
            return Err(std::io::Error::other("the test child exited before its deadline").into());
        }
        if elapsed > Duration::from_secs(1) {
            return Err(
                std::io::Error::other(format!("the 20 ms shutdown wait took {elapsed:?}")).into(),
            );
        }

        child.kill()?;
        if !wait_for_exit(&mut child, Duration::from_secs(1)) {
            return Err(std::io::Error::other("the terminated test child did not exit").into());
        }
        Ok(())
    }

    #[test]
    fn concurrent_gateway_starts_have_one_owner() -> Result<(), Box<dyn std::error::Error>> {
        let state = Arc::new(Mutex::new(ManagedGateway::None));
        let start = Arc::new(Barrier::new(8));
        let workers = (0..8)
            .map(|_| {
                let state = Arc::clone(&state);
                let start = Arc::clone(&start);
                std::thread::spawn(move || {
                    start.wait();
                    reserve_start(&state)
                })
            })
            .collect::<Vec<_>>();
        let mut tokens = Vec::new();
        for worker in workers {
            let result = worker
                .join()
                .map_err(|_| std::io::Error::other("a gateway reservation worker panicked"))?;
            let token = result
                .map_err(|failure| std::io::Error::other(failure.describe(TEST_ENDPOINT_V4)))?;
            if let Some(token) = token {
                tokens.push(token);
            }
        }

        assert_eq!(tokens.len(), 1, "only one caller may own gateway startup");
        let first_token = tokens
            .pop()
            .ok_or_else(|| std::io::Error::other("the startup token was not retained"))?;
        release_start(&state, &first_token);
        let replacement = reserve_start(&state)
            .map_err(|failure| std::io::Error::other(failure.describe(TEST_ENDPOINT_V4)))?
            .ok_or_else(|| std::io::Error::other("the released startup slot stayed occupied"))?;
        assert!(!Arc::ptr_eq(&first_token, &replacement));
        release_start(&state, &replacement);
        Ok(())
    }

    #[test]
    fn stopping_startup_invalidates_its_token_without_clearing_a_new_start(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let state = Arc::new(Mutex::new(ManagedGateway::None));
        let old_token = reserve_start(&state)
            .map_err(|failure| std::io::Error::other(failure.describe(TEST_ENDPOINT_V4)))?
            .ok_or_else(|| std::io::Error::other("startup was not reserved"))?;
        assert_eq!(restart_backend(&state), ShutdownOutcome::Nothing);
        assert!(!startup_is_current(&state, &old_token));

        let new_token = reserve_start(&state)
            .map_err(|failure| std::io::Error::other(failure.describe(TEST_ENDPOINT_V4)))?
            .ok_or_else(|| std::io::Error::other("new startup was not reserved"))?;
        assert!(!record_adopted(&state, &old_token));
        release_start(&state, &old_token);
        assert!(startup_is_current(&state, &new_token));
        release_start(&state, &new_token);
        Ok(())
    }

    #[test]
    fn app_shutdown_prevents_an_observer_from_restarting_gateway_startup() {
        let state = Arc::new(Mutex::new(ManagedGateway::None));
        assert_eq!(stop_backend(&state), ShutdownOutcome::Nothing);
        assert_eq!(restart_backend(&state), ShutdownOutcome::Nothing);
        assert!(matches!(
            reserve_start(&state),
            Err(super::StartupFailure::Cancelled)
        ));
    }

    #[test]
    fn the_exit_policy_follows_ownership() {
        assert_eq!(ManagedGateway::Adopted.exit_action(), ExitAction::Preserve);
        assert_eq!(ManagedGateway::None.exit_action(), ExitAction::Preserve);
        assert_eq!(ManagedGateway::Stopped.exit_action(), ExitAction::Preserve);
    }

    #[test]
    fn development_builds_log_debug_while_release_builds_log_warnings() {
        assert_eq!(log_level(true), log::LevelFilter::Debug);
        assert_eq!(log_level(false), log::LevelFilter::Warn);
    }

    #[test]
    fn desktop_config_uses_stable_workspace_and_preserves_existing_settings(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let temp = TestDirectory::new()?;
        let config = temp.0.join("data").join("phoenix.toml");
        let template = temp.0.join("phoenix.toml.example");
        let workspace = temp.0.join("data").join("workspace");
        std::fs::write(
            &template,
            "[server]\nport = 8181\n[security]\nworkspace_roots = [\".\"]\n",
        )?;

        ensure_desktop_config_file(&config, &template, &workspace)?;
        let generated = std::fs::read_to_string(&config)?;
        assert!(generated.contains("workspace_roots = [\""));
        assert!(!generated.contains("workspace_roots = [\".\"]"));
        assert!(workspace.is_dir());

        std::fs::write(&config, "operator setting\n")?;
        ensure_desktop_config_file(&config, &template, &workspace)?;
        assert_eq!(std::fs::read_to_string(&config)?, "operator setting\n");
        Ok(())
    }

    #[test]
    fn config_path_validation_accepts_only_regular_files() -> Result<(), Box<dyn std::error::Error>>
    {
        let temp = TestDirectory::new()?;
        let missing = temp.0.join("missing.toml");
        assert!(!config_path_is_existing_file(&missing)?);

        let config = temp.0.join("phoenix.toml");
        std::fs::write(&config, "server = {}\n")?;
        assert!(config_path_is_existing_file(&config)?);

        let error = config_path_is_existing_file(&temp.0)?;
        assert!(matches!(
            error,
            Err(ref error) if error.kind() == std::io::ErrorKind::InvalidInput
        ));
        Ok(())
    }
}

#[cfg(target_os = "windows")]
fn is_autostart_enabled() -> io::Result<bool> {
    let args = ["query", RUN_KEY, "/v", RUN_VALUE].map(String::from);
    let status = run_bounded_command("reg", &args, PROCESS_CONTROL_TIMEOUT)?;
    Ok(status.success())
}

#[cfg(not(target_os = "windows"))]
fn is_autostart_enabled() -> io::Result<bool> {
    Ok(false)
}

#[cfg(target_os = "windows")]
fn set_autostart_enabled(enable: bool) -> io::Result<()> {
    let args = if enable {
        let exe = std::env::current_exe()?;
        let quoted = format!("\"{}\"", exe.display());
        vec![
            "add".to_string(),
            RUN_KEY.to_string(),
            "/v".to_string(),
            RUN_VALUE.to_string(),
            "/t".to_string(),
            "REG_SZ".to_string(),
            "/d".to_string(),
            quoted,
            "/f".to_string(),
        ]
    } else {
        vec![
            "delete".to_string(),
            RUN_KEY.to_string(),
            "/v".to_string(),
            RUN_VALUE.to_string(),
            "/f".to_string(),
        ]
    };
    let status = run_bounded_command("reg", &args, PROCESS_CONTROL_TIMEOUT)?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "the registry command exited with {status}"
        )))
    }
}

#[cfg(not(target_os = "windows"))]
fn set_autostart_enabled(_enable: bool) -> io::Result<()> {
    Ok(())
}

fn show_main_window(app: &tauri::AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("main") {
        window.show()?;
        window.unminimize()?;
        window.set_focus()?;
    }
    Ok(())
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
pub fn run() -> tauri::Result<()> {
    let sidecar: Arc<Mutex<ManagedGateway>> = Arc::new(Mutex::new(ManagedGateway::None));
    let sidecar_for_setup = sidecar.clone();

    let result = tauri::Builder::default()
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
            std::thread::Builder::new()
                .name("phoenix-gateway-startup".to_string())
                .spawn(move || {
                    if !spawn_backend(&startup_handle, &sidecar_for_setup) {
                        log::error!(
                            "Phoenix desktop runtime did not come up on {}",
                            runtime_url()
                        );
                    }
                })?;

            let autostart_enabled = match is_autostart_enabled() {
                Ok(enabled) => enabled,
                Err(error) => {
                    log::warn!("Could not read Phoenix autostart state: {error}");
                    false
                }
            };
            let show = MenuItem::with_id(app, "show", "Open Phoenix", true, None::<&str>)?;
            let autostart = CheckMenuItem::with_id(
                app,
                "autostart",
                "Start at Windows Login",
                true,
                autostart_enabled,
                None::<&str>,
            )?;
            let restart = MenuItem::with_id(app, "restart", "Restart Engine", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Phoenix", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &autostart, &restart, &sep, &quit])?;

            let autostart_item = autostart.clone();
            let icon = app
                .default_window_icon()
                .cloned()
                .ok_or_else(|| io::Error::other("the desktop bundle has no window icon"))?;
            TrayIconBuilder::with_id("phoenix-tray")
                .icon(icon)
                .tooltip(format!("Phoenix — Local AI Agent ({})", runtime_addr()))
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "show" => {
                        if let Err(error) = show_main_window(app) {
                            log::warn!("Could not show the Phoenix window: {error}");
                        }
                    }
                    "autostart" => {
                        let next = match autostart_item.is_checked() {
                            Ok(next) => next,
                            Err(error) => {
                                log::warn!("Could not read the autostart menu state: {error}");
                                return;
                            }
                        };
                        if let Err(error) = set_autostart_enabled(next) {
                            log::warn!("Could not update Phoenix autostart state: {error}");
                        }
                    }
                    "restart" => {
                        let state = app.state::<SidecarState>().0.clone();
                        let handle = app.clone();
                        match std::thread::Builder::new()
                            .name("phoenix-gateway-restart".to_string())
                            .spawn(move || {
                                if restart_backend(&state) == ShutdownOutcome::Unconfirmed {
                                    log::error!(
                                        "Phoenix gateway restart stopped because the previous process exit could not be confirmed"
                                    );
                                    return;
                                }
                                if !spawn_backend(&handle, &state) {
                                    log::error!(
                                        "Phoenix gateway restart failed at {}",
                                        runtime_addr()
                                    );
                                }
                            }) {
                            Ok(_worker) => {}
                            Err(error) => {
                                log::error!("Could not start the Phoenix gateway restart: {error}");
                            }
                        }
                    }
                    "quit" => {
                        let state = app.state::<SidecarState>().0.clone();
                        let sync_fallback = state.clone();
                        let handle = app.clone();
                        match std::thread::Builder::new()
                            .name("phoenix-gateway-shutdown".to_string())
                            .spawn(move || {
                                if stop_backend(&state) == ShutdownOutcome::Unconfirmed {
                                    log::error!(
                                        "Phoenix desktop is exiting while the gateway process may still be running"
                                    );
                                }
                                handle.exit(0);
                            }) {
                            Ok(_worker) => {}
                            Err(error) => {
                                log::error!(
                                    "Could not start the Phoenix gateway shutdown: {error}"
                                );
                                if stop_backend(&sync_fallback) == ShutdownOutcome::Unconfirmed {
                                    log::error!(
                                        "Phoenix desktop is exiting while the gateway process may still be running"
                                    );
                                }
                                app.exit(0);
                            }
                        }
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
                            let visible = match window.is_visible() {
                                Ok(visible) => visible,
                                Err(error) => {
                                    log::warn!("Could not read Phoenix window visibility: {error}");
                                    false
                                }
                            };
                            if visible {
                                if let Err(error) = window.hide() {
                                    log::warn!("Could not hide the Phoenix window: {error}");
                                }
                            } else {
                                if let Err(error) = show_main_window(tray.app_handle()) {
                                    log::warn!("Could not show the Phoenix window: {error}");
                                }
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
                        if let Err(error) = window_clone.hide() {
                            log::warn!("Could not hide the Phoenix window: {error}");
                        }
                    }
                });
            }

            Ok(())
        })
        .run(tauri::generate_context!());
    if let Err(error) = &result {
        log::error!("Error while building the Tauri application: {error}");
    }
    result
}
