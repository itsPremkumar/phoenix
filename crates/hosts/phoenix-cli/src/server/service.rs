//! `phoenix service` — the always-on service.
//!
//! The service is a supervisor: a small process that owns the Phoenix server, keeps it
//! alive, and repairs the state a crash leaves behind. This module is the operator's
//! window into it — the commands that start it, stop it, register it with the
//! operating system, and tell the operator what it is doing.
//!
//! The command that matters most is `phoenix service install`. It is the auto-start:
//! it registers the supervisor with the operating system, so the service comes back
//! when the machine boots and when the session is restored, without anybody being
//! there to type a command.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result};
use phoenix_config::{Config, RestartPolicy, ServiceScope};
use phoenix_supervisor::service::{
    render, write_registration, Registration, ServiceManager, ServiceSpec,
};
use phoenix_supervisor::state::{PidRecord, ServicePaths};
use phoenix_supervisor::{
    HealthProbe, ServiceReport, Supervisor, SupervisorConfig, SupervisorOutcome,
};
use tokio_util::sync::CancellationToken;

use crate::cli::{ServiceArgs, ServiceSubcommand};

/// Run the `phoenix service` command.
pub async fn run(args: ServiceArgs) -> Result<i32> {
    match args.command {
        ServiceSubcommand::Run { no_restart } => run_supervisor(no_restart).await,
        ServiceSubcommand::Install {
            system,
            no_start,
            print_only,
        } => install(system, no_start, print_only),
        ServiceSubcommand::Uninstall { system } => uninstall(system),
        ServiceSubcommand::Start => start(),
        ServiceSubcommand::Stop => stop().await,
        ServiceSubcommand::Restart => {
            stop().await?;
            start()
        }
        ServiceSubcommand::Status { json } => status(json).await,
        ServiceSubcommand::Logs { lines } => logs(lines),
        ServiceSubcommand::Health => health().await,
    }
}

/// The state directory the service uses.
pub fn service_paths(config: &Config) -> ServicePaths {
    let home = phoenix_supervisor::state::state_home();
    let log_dir = if config.service.log_dir.trim().is_empty() {
        home.join("logs")
    } else {
        PathBuf::from(config.service.log_dir.trim())
    };
    ServicePaths::with_log_dir(home, log_dir)
}

/// Build the configuration the supervisor runs with.
fn supervisor_config(config: &Config, program: PathBuf) -> Result<SupervisorConfig> {
    let environment = config_environment();
    let token = config
        .server
        .api_token
        .as_ref()
        .map(|token| token.expose().to_string());
    Ok(SupervisorConfig {
        service: config.service.clone(),
        program,
        args: vec!["serve".to_string()],
        env: environment,
        current_dir: std::env::current_dir().ok(),
        health_base_url: format!("http://{}:{}", config.server.bind, config.server.port),
        api_token: token,
        database_path: if config.database.engine == phoenix_config::DatabaseEngine::Surreal {
            PathBuf::from(
                config
                    .database
                    .surreal
                    .path
                    .as_deref()
                    .unwrap_or("phoenix.surrealdb"),
            )
        } else {
            PathBuf::from(&config.database.url)
        },
        state_home: phoenix_supervisor::state::state_home(),
    })
}

/// Run the supervisor in the foreground.
async fn run_supervisor(no_restart: bool) -> Result<i32> {
    let config = Config::load()?;
    let program = std::env::current_exe().context("the Phoenix program could not be located")?;
    let mut service = config.service.clone();
    service.enabled = true;
    if no_restart {
        service.restart_policy = RestartPolicy::Never;
    }
    let mut supervisor_config = supervisor_config(&config, program)?;
    supervisor_config.service = service;
    let mut supervisor = Supervisor::new(supervisor_config)?;
    let shutdown = CancellationToken::new();
    let token = shutdown.clone();
    tokio::spawn(async move {
        phoenix_supervisor::shutdown_signal().await;
        token.cancel();
    });
    tracing::info!("the Phoenix supervisor is starting");
    let outcome = supervisor.run(shutdown).await?;
    match &outcome {
        SupervisorOutcome::Stopped { reason, .. } => {
            tracing::info!(%reason, "the Phoenix supervisor stopped")
        }
        SupervisorOutcome::CrashLoop { crash_loop, .. } => {
            tracing::error!(summary = %crash_loop.summary, "the Phoenix supervisor stopped")
        }
        SupervisorOutcome::PolicyRefused { reason, .. } => {
            tracing::error!(%reason, "the Phoenix supervisor stopped")
        }
    }
    Ok(outcome.exit_code())
}

/// The environment handed to the supervisor and the server it starts.
///
/// `PHOENIX_CONFIG` is made absolute on purpose. The service starts from whatever working
/// directory the operating system gives it, and a relative configuration path would resolve
/// the embedded datastore against that directory instead — a second, empty database.
fn config_environment() -> Vec<(String, String)> {
    match phoenix_config::Config::discover_path() {
        Ok(path) => {
            let absolute = std::path::absolute(&path).unwrap_or(path);
            vec![("PHOENIX_CONFIG".to_string(), absolute.display().to_string())]
        }
        Err(_) => Vec::new(),
    }
}

/// The stable path the installed service runs from.
///
/// A registration that names the build output (`target/debug/phoenix`) stops working the
/// moment the tree is cleaned, and cannot be rebuilt in place while it is running. The
/// installed copy lives in the state directory instead, so autostart survives both.
fn installed_path(paths: &ServicePaths) -> PathBuf {
    paths.home.join("bin").join(if cfg!(windows) {
        "phoenix.exe"
    } else {
        "phoenix"
    })
}

/// Copy the running program to its stable path and return the file the service runs.
fn install_program(paths: &ServicePaths) -> Result<PathBuf> {
    let source = std::env::current_exe().context("the Phoenix program could not be located")?;
    let target = installed_path(paths);
    if source == target {
        return Ok(target);
    }
    let bin_dir = target
        .parent()
        .context("the installed program has no directory")?
        .to_path_buf();
    std::fs::create_dir_all(&bin_dir).with_context(|| {
        format!(
            "the install directory could not be created at {}",
            bin_dir.display()
        )
    })?;
    match std::fs::copy(&source, &target) {
        Ok(_) => Ok(target),
        // A running executable cannot be replaced in place, so the new version is written
        // beside it and the registration is pointed at that file instead.
        Err(_) if target.exists() => {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_secs())
                .unwrap_or_default();
            let alternate = bin_dir.join(format!(
                "phoenix-{stamp}{}",
                if cfg!(windows) { ".exe" } else { "" }
            ));
            std::fs::copy(&source, &alternate).with_context(|| {
                format!(
                    "the program could not be installed at {}",
                    alternate.display()
                )
            })?;
            // Older copies stay until whatever runs them exits; removal is best effort.
            if let Ok(entries) = std::fs::read_dir(&bin_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    let replaces = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("phoenix"));
                    if replaces && path != alternate {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            }
            Ok(alternate)
        }
        Err(error) => Err(error)
            .with_context(|| format!("the program could not be installed at {}", target.display())),
    }
}

/// The scope the registration is made in.
fn scope_of(system: bool) -> ServiceScope {
    if system {
        ServiceScope::System
    } else {
        ServiceScope::User
    }
}

/// Build the registration for this machine.
fn registration(config: &Config, system: bool) -> Result<Registration> {
    registration_for(config, system, installed_path(&service_paths(config)))
}

/// Build the registration that runs `program`.
fn registration_for(config: &Config, system: bool, program: PathBuf) -> Result<Registration> {
    let scope = scope_of(system);
    let manager = ServiceManager::detect(scope);
    let environment = config_environment();
    let spec = ServiceSpec {
        program,
        args: vec!["service".to_string(), "run".to_string()],
        working_dir: std::env::current_dir().ok(),
        environment,
        restart_policy: config.service.restart_policy,
        restart_seconds: config.service.backoff_max_ms / 1000,
        user: None,
        label: "com.phoenix.agent".to_string(),
        log_dir: Some(service_paths(config).log_dir),
    };
    Ok(render(manager, &spec))
}

/// Register the service with the operating system.
fn install(system: bool, no_start: bool, print_only: bool) -> Result<i32> {
    let config = Config::load()?;
    let paths = service_paths(&config);
    let program = if print_only {
        installed_path(&paths)
    } else {
        install_program(&paths)?
    };
    let registration = registration_for(&config, system, program.clone())?;
    if print_only {
        println!("# {}", registration.manager.as_str());
        if !registration.path.as_os_str().is_empty() {
            println!("# write this to {}", registration.path.display());
        }
        println!("{}", registration.contents);
        println!("# to activate: {}", registration.activation);
        return Ok(0);
    }
    write_registration(&registration).with_context(|| {
        format!(
            "the registration could not be written to {}",
            registration.path.display()
        )
    })?;
    println!("installed the program at {}", program.display());
    println!(
        "registered the {} service at {}",
        registration.manager.as_str(),
        registration.path.display()
    );
    if no_start {
        println!("to activate it: {}", registration.activation);
        return Ok(0);
    }
    activate(&registration, true)?;
    println!("the service is registered and starting");
    Ok(0)
}

/// Remove the registration.
fn uninstall(system: bool) -> Result<i32> {
    let config = Config::load().unwrap_or_default();
    let registration = registration(&config, system)?;
    if !registration.path.as_os_str().is_empty() {
        match phoenix_supervisor::service::remove_registration(&registration.path) {
            Ok(true) => println!("removed {}", registration.path.display()),
            Ok(false) => println!(
                "there was nothing to remove at {}",
                registration.path.display()
            ),
            Err(error) => {
                eprintln!("error: the registration could not be removed: {error}");
                return Ok(1);
            }
        }
    }
    deactivate(&registration);
    println!("to finish: {}", registration.removal);
    Ok(0)
}

/// Tell the operating system to start the service.
fn start() -> Result<i32> {
    let config = Config::load().unwrap_or_default();
    let paths = service_paths(&config);
    // The registration names the installed copy, so it has to exist before the operating
    // system is asked to start it. A shorter path than `install` on purpose: a start does
    // not silently replace an installed program with whatever build was just run.
    let program = if installed_path(&paths).is_file() {
        installed_path(&paths)
    } else {
        install_program(&paths)?
    };
    let registration = registration_for(&config, false, program)?;
    activate(&registration, true)?;
    println!("the service is starting");
    Ok(0)
}

/// Stop the running supervisor.
///
/// The request is a file the supervisor reads, rather than only a signal, so it works
/// on every platform and does not need a privilege the operator may not have. The
/// operating system is asked to stop the unit as well, so a service manager with a
/// restart policy does not bring the supervisor straight back. The supervisor is given
/// time to stop the server it owns before it is asked to end by force.
async fn stop() -> Result<i32> {
    let config = Config::load().unwrap_or_default();
    let paths = service_paths(&config);
    let (record, _) = PidRecord::load(&paths.pid_file);
    let Some(record) = record else {
        println!("the service is not running");
        return Ok(0);
    };
    if !phoenix_supervisor::state::process_is_alive(record.pid) {
        println!("the service is not running; the stale pid file was left alone");
        PidRecord::remove(&paths.pid_file);
        return Ok(0);
    }
    phoenix_supervisor::state::request_stop(&paths)
        .context("the stop request could not be written")?;
    // The operating system is asked too: a unit with `Restart=always` would otherwise
    // bring the supervisor straight back the moment it stopped.
    let registration = registration(&config, false)?;
    stop_registration(&registration);
    let deadline = std::time::Instant::now() + Duration::from_secs(45);
    while std::time::Instant::now() < deadline {
        if !phoenix_supervisor::state::process_is_alive(record.pid) {
            println!("the service stopped");
            return Ok(0);
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    eprintln!("the service did not stop in time; asking the operating system to stop it");
    stop_registration(&registration);
    Ok(1)
}

/// Report what the service is doing.
async fn status(json: bool) -> Result<i32> {
    let config = Config::load().unwrap_or_default();
    let paths = service_paths(&config);
    let mut report = ServiceReport::read(&paths, config.service.autostart);
    // The health of the server is worth knowing even when the supervisor is not
    // running: it is the difference between "the service is down" and "the service is
    // down and the server is still answering".
    if let Ok(probe) = health_probe(&config) {
        let health = probe.probe().await;
        report.health = Some(health);
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", report.render());
    }
    Ok(if report.state.needs_attention() { 1 } else { 0 })
}

/// Print the service logs.
fn logs(lines: usize) -> Result<i32> {
    let config = Config::load().unwrap_or_default();
    let paths = service_paths(&config);
    let files = phoenix_supervisor::logs::list_logs(&paths.log_dir);
    if files.is_empty() {
        println!("there are no logs in {}", paths.log_dir.display());
        return Ok(0);
    }
    for file in files {
        println!("===== {} =====", file.display());
        let contents = std::fs::read_to_string(&file).unwrap_or_default();
        let all: Vec<&str> = contents.lines().collect();
        let start = all.len().saturating_sub(lines);
        for line in &all[start..] {
            println!("{line}");
        }
    }
    Ok(0)
}

/// Probe the server and report whether it is healthy.
async fn health() -> Result<i32> {
    let config = Config::load()?;
    let probe = health_probe(&config)?;
    let report = probe.probe().await;
    println!(
        "{} {} ({}ms) {}",
        report.state.as_str(),
        report.route,
        report.latency_ms,
        report.detail
    );
    Ok(if report.state.is_healthy() { 0 } else { 1 })
}

/// Build the health probe for the configured server.
fn health_probe(config: &Config) -> Result<HealthProbe> {
    let token = config
        .server
        .api_token
        .as_ref()
        .map(|token| token.expose().to_string());
    HealthProbe::new(
        &format!("http://{}:{}", config.server.bind, config.server.port),
        Duration::from_secs(config.service.health_check_timeout_seconds.max(1)),
        token,
    )
    .map_err(|error| anyhow::anyhow!(error))
}

/// Tell the operating system to start the registration.
fn activate(registration: &Registration, start: bool) -> Result<()> {
    match registration.manager {
        ServiceManager::SystemdUser => {
            run_tool("systemctl", &["--user", "daemon-reload"])?;
            if start {
                run_tool("systemctl", &["--user", "enable", "--now", "phoenix"])?;
            } else {
                run_tool("systemctl", &["--user", "enable", "phoenix"])?;
            }
        }
        ServiceManager::SystemdSystem => {
            run_tool("systemctl", &["daemon-reload"])?;
            if start {
                run_tool("systemctl", &["enable", "--now", "phoenix"])?;
            } else {
                run_tool("systemctl", &["enable", "phoenix"])?;
            }
        }
        ServiceManager::Launchd => {
            run_tool(
                "launchctl",
                &["load", "-w", &registration.path.display().to_string()],
            )?;
        }
        ServiceManager::WindowsTaskScheduler => {
            let command = registration.command.clone().unwrap_or_default();
            // Task Scheduler runs an action with a system working directory and no
            // inherited environment. Phoenix resolves `.phoenix` (config, datastore,
            // logs) and its workspace root relative to the working directory, so an
            // action registered without one starts, fails to find its state and exits
            // before it can log anything. Wrapping the command in `cmd` pins both the
            // directory and the config path the operator installed with.
            let working_dir = std::env::current_dir().unwrap_or_default();
            let config_hint = config_environment()
                .into_iter()
                .next()
                .map(|(name, value)| format!("set \"{name}={value}\" && "))
                .unwrap_or_default();
            let wrapped = format!(
                "cmd /c {config_hint}cd /d \"{}\" && {command}",
                working_dir.display()
            );
            run_tool(
                "schtasks",
                &[
                    "/Create",
                    "/TN",
                    "com.phoenix.agent",
                    "/TR",
                    &wrapped,
                    "/SC",
                    "ONLOGON",
                    "/RL",
                    "LIMITED",
                    "/F",
                ],
            )?;
            if start {
                run_tool("schtasks", &["/Run", "/TN", "com.phoenix.agent"])?;
            }
        }
        ServiceManager::Container => {
            println!("{}", registration.contents);
            println!("to activate it: {}", registration.activation);
        }
        ServiceManager::Manual => {
            println!("{}", registration.activation);
        }
    }
    Ok(())
}

/// Tell the operating system to stop the registration without removing it.
///
/// This is a stop, not a removal: the registration stays, so the service comes back at
/// the next boot or the next login. That is the difference between an operator
/// stopping the service and an operator uninstalling it.
fn stop_registration(registration: &Registration) {
    match registration.manager {
        ServiceManager::SystemdUser => {
            let _ = run_tool("systemctl", &["--user", "stop", "phoenix"]);
        }
        ServiceManager::SystemdSystem => {
            let _ = run_tool("systemctl", &["stop", "phoenix"]);
        }
        ServiceManager::Launchd => {
            let _ = run_tool("launchctl", &["stop", "com.phoenix.agent"]);
        }
        ServiceManager::WindowsTaskScheduler => {
            let _ = run_tool("schtasks", &["/End", "/TN", "com.phoenix.agent"]);
        }
        ServiceManager::Container | ServiceManager::Manual => {}
    }
}

/// Tell the operating system to stop the registration.
fn deactivate(registration: &Registration) {
    match registration.manager {
        ServiceManager::SystemdUser => {
            let _ = run_tool("systemctl", &["--user", "disable", "--now", "phoenix"]);
        }
        ServiceManager::SystemdSystem => {
            let _ = run_tool("systemctl", &["disable", "--now", "phoenix"]);
        }
        ServiceManager::Launchd => {
            let _ = run_tool(
                "launchctl",
                &["unload", "-w", &registration.path.display().to_string()],
            );
        }
        ServiceManager::WindowsTaskScheduler => {
            let _ = run_tool("schtasks", &["/End", "/TN", "com.phoenix.agent"]);
        }
        ServiceManager::Container | ServiceManager::Manual => {}
    }
}

/// Run an operating system tool and report what it said when it failed.
fn run_tool(program: &str, arguments: &[&str]) -> Result<()> {
    let output = std::process::Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("`{program}` could not be run"))?;
    if output.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr);
    let message = message.trim();
    if message.is_empty() {
        anyhow::bail!("`{program}` failed with {}", output.status);
    }
    anyhow::bail!("`{program}` failed: {message}")
}

/// A writer that writes to the console and to the supervisor's log file.
///
/// The supervisor runs where nobody is watching: under a service manager, with its
/// output going to a journal or a log file the operator never opens. Writing to both
/// keeps the console useful when the supervisor is run by hand, and keeps the file
/// useful when it is not.
#[derive(Clone)]
pub struct TeeWriter {
    file: Option<std::sync::Arc<parking_lot::Mutex<std::fs::File>>>,
}

impl TeeWriter {
    /// Build a writer that also appends to the given file.
    ///
    /// A file that cannot be opened is not a reason to refuse to run: the supervisor
    /// still logs to the console, and the reason is reported once.
    pub fn with_file(path: &std::path::Path) -> Self {
        let file = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => std::fs::create_dir_all(parent),
            _ => Ok(()),
        }
        .and_then(|()| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
        });
        let file = match file {
            Ok(file) => Some(std::sync::Arc::new(parking_lot::Mutex::new(file))),
            Err(error) => {
                eprintln!(
                    "the supervisor log at {} could not be opened: {error}",
                    path.display()
                );
                None
            }
        };
        Self { file }
    }

    /// Build a writer that only writes to the console.
    pub fn console() -> Self {
        Self { file: None }
    }
}

impl std::io::Write for TeeWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let written = std::io::stdout().write(buffer)?;
        if let Some(file) = &self.file {
            let mut file = file.lock();
            let _ = file.write_all(buffer);
            let _ = file.flush();
        }
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        std::io::stdout().flush()
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for TeeWriter {
    type Writer = TeeWriter;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}
