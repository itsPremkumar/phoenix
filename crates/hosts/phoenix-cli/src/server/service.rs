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
use phoenix_supervisor::journal::SupervisorJournal;
use phoenix_supervisor::service::{
    render, render_task_scheduler_watchdog, windows_task_launcher, write_registration,
    Registration, ServiceManager, ServiceSpec, WINDOWS_WATCHDOG_TASK,
};
use phoenix_supervisor::state::{
    clear_heartbeat, heartbeat_is_stale, process_identity, process_is_alive, process_is_phoenix,
    request_stop, stop_requested, PidRecord, ProcessIdentity, ServicePaths,
};
use phoenix_supervisor::{
    HealthProbe, HealthState, ServiceReport, ServiceState, Supervisor, SupervisorConfig,
    SupervisorOutcome,
};
use tokio_util::sync::CancellationToken;

use crate::cli::{ServiceArgs, ServiceSubcommand};

/// The Task Scheduler name of the logon task that starts the supervisor.
const SUPERVISOR_TASK: &str = "com.phoenix.agent";

/// Run the `phoenix service` command.
pub async fn run(args: ServiceArgs) -> Result<i32> {
    match args.command {
        ServiceSubcommand::Run { no_restart } => run_supervisor(no_restart).await,
        ServiceSubcommand::Install {
            system,
            no_start,
            print_only,
            with_tray,
        } => install(system, no_start, print_only, with_tray),
        ServiceSubcommand::Uninstall { system, with_tray } => uninstall(system, with_tray),
        ServiceSubcommand::Start => start().await,
        ServiceSubcommand::Stop => stop().await,
        ServiceSubcommand::Restart => {
            stop().await?;
            start().await
        }
        ServiceSubcommand::Status { json } => status(json).await,
        ServiceSubcommand::Logs { lines } => logs(lines),
        ServiceSubcommand::Health => health().await,
        ServiceSubcommand::Ensure => ensure().await,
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
            // The datastore the recovery pass watches is the one the store server
            // serves, which is the configured directory even when the client talks to
            // it over a socket.
            let local = config.database.surreal.path.as_deref().map(str::to_string);
            match local {
                Some(path) => PathBuf::from(path),
                None => PathBuf::from(
                    config
                        .service
                        .store
                        .path
                        .trim()
                        .is_empty()
                        .then(|| "phoenix.surrealdb".to_string())
                        .unwrap_or_else(|| config.service.store.path.trim().to_string()),
                ),
            }
        } else {
            PathBuf::from(&config.database.url)
        },
        state_home: phoenix_supervisor::state::state_home(),
    })
}

/// Refresh the process's `PATH` from the Windows registry.
///
/// A service that starts at logon keeps the environment it was handed. When the
/// operator installs a tool afterwards — Python, a new Node, a toolchain — the
/// service is the thing that keeps running, and the agent inside it has to be able
/// to run what the operator just installed. The registry is where Windows keeps the
/// environment the operator's shell will see next.
///
/// The registry's entries come first, and the ones the process already had are kept
/// behind them, so nothing that works today stops working.
fn refresh_windows_path() {
    if !cfg!(windows) {
        return;
    }
    let mut entries: Vec<String> = Vec::new();
    for key in [
        "HKCU\\Environment",
        "HKLM\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment",
    ] {
        let Ok(output) = std::process::Command::new("reg")
            .args(["query", key, "/v", "Path"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
        else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let Ok(text) = String::from_utf8(output.stdout) else {
            continue;
        };
        for entry in registry_path_entries(&text) {
            if !entries
                .iter()
                .any(|known| known.eq_ignore_ascii_case(&entry))
            {
                entries.push(entry);
            }
        }
    }
    if entries.is_empty() {
        return;
    }
    let existing = std::env::var("PATH").unwrap_or_default();
    for entry in existing.split(';') {
        let entry = entry.trim();
        if !entry.is_empty()
            && !entries
                .iter()
                .any(|known| known.eq_ignore_ascii_case(entry))
        {
            entries.push(entry.to_string());
        }
    }
    let refreshed = entries.join(";");
    tracing::debug!(
        entries = entries.len(),
        "the service environment was refreshed"
    );
    std::env::set_var("PATH", refreshed);
}

/// The path entries in the output of `reg query ... /v Path`.
///
/// The value name and the type are not translated, so the line is read by shape: the
/// name, the type, and then the value — which may contain spaces.
fn registry_path_entries(text: &str) -> Vec<String> {
    let mut entries = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("Path") else {
            continue;
        };
        let Some((kind, value)) = rest.trim_start().split_once(char::is_whitespace) else {
            continue;
        };
        if !matches!(kind, "REG_EXPAND_SZ" | "REG_SZ") {
            continue;
        }
        for entry in value.trim().split(';') {
            let entry = entry.trim();
            if !entry.is_empty()
                && !entries
                    .iter()
                    .any(|known: &String| known.eq_ignore_ascii_case(entry))
            {
                entries.push(entry.to_string());
            }
        }
    }
    entries
}

/// Run the supervisor in the foreground.
async fn run_supervisor(no_restart: bool) -> Result<i32> {
    let config = Config::load()?;
    // The service is the one process that keeps running, so it is the one process
    // that has to see the machine as it is now: a toolchain the operator installed
    // after the last logon belongs to the agent that is still running.
    refresh_windows_path();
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
    Ok(registration_for(config, system, installed_path(&service_paths(config)))?.1)
}

/// Build the registration that runs `program`, and the launcher it runs.
fn registration_for(
    config: &Config,
    system: bool,
    program: PathBuf,
) -> Result<(ServiceSpec, Registration)> {
    let scope = scope_of(system);
    let manager = ServiceManager::detect(scope);
    let spec = service_spec(
        config,
        program,
        vec!["service".to_string(), "run".to_string()],
        SUPERVISOR_TASK,
    );
    let registration = render(manager, &spec);
    Ok((spec, registration))
}

/// Build the registration for the periodic watchdog pass, and the launcher it runs.
fn watchdog_registration_for(config: &Config, program: PathBuf) -> (ServiceSpec, Registration) {
    let spec = service_spec(
        config,
        program,
        vec!["service".to_string(), "ensure".to_string()],
        WINDOWS_WATCHDOG_TASK,
    );
    let registration = render_task_scheduler_watchdog(&spec);
    (spec, registration)
}

/// The shared description of what the operating system starts.
fn service_spec(config: &Config, program: PathBuf, args: Vec<String>, label: &str) -> ServiceSpec {
    let paths = service_paths(config);
    let mut spec = ServiceSpec {
        program,
        args,
        working_dir: std::env::current_dir().ok(),
        environment: config_environment(),
        restart_policy: config.service.restart_policy,
        restart_seconds: config.service.backoff_max_ms / 1000,
        user: None,
        label: label.to_string(),
        log_dir: Some(paths.log_dir.clone()),
        launcher: None,
    };
    spec.launcher = Some(task_launcher_path(&paths, label, &spec));
    spec
}

/// The script a Windows task runs.
///
/// The script is named after its contents, so a changed installation writes a new
/// file instead of replacing one that a running `cmd` is still reading. Task
/// Scheduler parses the action string with its own rules rather than a shell's, so
/// the action is kept to a single path; the launcher carries the working directory
/// and the environment into the program.
fn task_launcher_path(paths: &ServicePaths, label: &str, spec: &ServiceSpec) -> PathBuf {
    let contents = windows_task_launcher(spec);
    let name = label.replace('.', "-");
    paths
        .service_dir
        .join(format!("{name}-{}.cmd", content_digest(&contents)))
}

/// A short, stable digest of the launcher contents.
fn content_digest(contents: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in contents.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Write the script a Windows task runs.
///
/// The script is only written when it is not already there with the same contents:
/// `cmd` reads a batch file while it runs, and rewriting one in place can break the
/// process that is executing it.
fn write_task_launcher(spec: &ServiceSpec) -> Result<()> {
    let Some(launcher) = &spec.launcher else {
        return Ok(());
    };
    let contents = windows_task_launcher(spec);
    if std::fs::read_to_string(launcher).is_ok_and(|current| current == contents) {
        return Ok(());
    }
    if let Some(parent) = launcher.parent() {
        std::fs::create_dir_all(parent).with_context(|| {
            format!(
                "the launcher directory {} could not be created",
                parent.display()
            )
        })?;
    }
    std::fs::write(launcher, &contents).with_context(|| {
        format!(
            "the launcher script could not be written to {}",
            launcher.display()
        )
    })?;
    Ok(())
}

/// The shared datastore the service keeps alive, when the configuration asks for one.
fn store_server(config: &Config) -> Result<Option<crate::server::store::StoreServer>> {
    let base = configuration_directory();
    crate::server::store::StoreServer::from_config(config, &base)
}

/// The directory the configuration file lives in.
///
/// A relative path in the configuration is resolved against it, the same way the
/// datastore directory is.
fn configuration_directory() -> std::path::PathBuf {
    match phoenix_config::Config::discover_path() {
        Ok(path) => path
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| std::path::PathBuf::from(".")),
        Err(_) => std::path::PathBuf::from("."),
    }
}

/// Register the service with the operating system.
fn install(system: bool, no_start: bool, print_only: bool, with_tray: bool) -> Result<i32> {
    let config = Config::load()?;
    let paths = service_paths(&config);
    let program = if print_only {
        installed_path(&paths)
    } else {
        install_program(&paths)?
    };
    let (spec, registration) = registration_for(&config, system, program.clone())?;
    let (watchdog_spec, watchdog) = watchdog_registration_for(&config, program.clone());
    if print_only {
        println!("# {}", registration.manager.as_str());
        if !registration.path.as_os_str().is_empty() {
            println!("# write this to {}", registration.path.display());
        }
        println!("{}", registration.contents);
        println!("# to activate: {}", registration.activation);
        if cfg!(windows) {
            println!();
            println!("# {}", watchdog.manager.as_str());
            println!("{}", watchdog.contents);
            println!("# to activate: {}", watchdog.activation);
            if let Some(launcher) = &watchdog_spec.launcher {
                println!("# the task runs this launcher:");
                println!("{}", windows_task_launcher(&watchdog_spec));
                println!("# written to {}", launcher.display());
            }
        }
        if with_tray {
            println!();
            println!("# register the tray at login with `phoenix tray --install`");
        }
        return Ok(0);
    }
    write_registration(&registration).with_context(|| {
        format!(
            "the registration could not be written to {}",
            registration.path.display()
        )
    })?;
    // The launcher has to exist before the task that runs it is registered.
    write_task_launcher(&spec)?;
    println!("installed the program at {}", program.display());
    if registration.path.as_os_str().is_empty() {
        // The Windows registration is a scheduled task, not a file: there is no path
        // to name, so the task is.
        println!(
            "registered the {} service as the {SUPERVISOR_TASK} task",
            registration.manager.as_str()
        );
    } else {
        println!(
            "registered the {} service at {}",
            registration.manager.as_str(),
            registration.path.display()
        );
    }
    if cfg!(windows) {
        install_watchdog(&config, &program)?;
        println!("registered the {WINDOWS_WATCHDOG_TASK} watchdog task");
    } else {
        println!(
            "the service manager restarts the supervisor by itself; no watchdog task is needed"
        );
    }
    if let Some(store) = store_server(&config)? {
        store.register_task()?;
        println!(
            "registered the {} datastore task",
            crate::server::store::STORE_TASK
        );
    }
    if with_tray {
        if cfg!(windows) {
            crate::server::tray::install_autostart(&program)?;
            println!("registered the tray to start at login");
        } else {
            println!("the notification-area tray is only available on Windows");
        }
    }
    if no_start {
        println!("to activate it: {}", registration.activation);
        return Ok(0);
    }
    activate(&registration, true)?;
    println!("the service is registered and starting");
    Ok(0)
}

/// Remove the launcher scripts the Windows tasks ran.
///
/// The scripts are named after their contents, so an upgrade leaves the previous one
/// behind. They are part of the registration, so removing the registration removes
/// them. A launcher that a running `cmd` still holds open cannot be deleted; that is
/// harmless, because the task that ran it has just been removed.
fn remove_task_launchers(paths: &ServicePaths) {
    let Ok(entries) = std::fs::read_dir(&paths.service_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("com-phoenix-") && name.ends_with(".cmd") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Register (or repair) the Windows watchdog task.
fn install_watchdog(config: &Config, program: &std::path::Path) -> Result<()> {
    if !cfg!(windows) {
        return Ok(());
    }
    let (spec, registration) = watchdog_registration_for(config, program.to_path_buf());
    // The launcher has to exist before the task that runs it is registered.
    write_task_launcher(&spec)?;
    let command = registration
        .command
        .as_deref()
        .context("the watchdog registration has no command")?;
    run_tool(
        "schtasks",
        &[
            "/Create",
            "/TN",
            WINDOWS_WATCHDOG_TASK,
            "/TR",
            command,
            "/SC",
            "MINUTE",
            "/MO",
            "1",
            "/RL",
            "LIMITED",
            "/F",
        ],
    )
}

/// Remove the registration.
fn uninstall(system: bool, with_tray: bool) -> Result<i32> {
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
    if cfg!(windows) {
        let _ = run_tool("schtasks", &["/Delete", "/TN", WINDOWS_WATCHDOG_TASK, "/F"]);
        println!("removed the {WINDOWS_WATCHDOG_TASK} watchdog task");
        remove_task_launchers(&service_paths(&config));
    }
    if let Some(store) = store_server(&config)? {
        store.remove_task()?;
        println!(
            "removed the {} datastore task",
            crate::server::store::STORE_TASK
        );
    }
    if with_tray {
        if cfg!(windows) {
            crate::server::tray::uninstall_autostart()?;
            println!("removed the tray startup registration");
        } else {
            println!("the notification-area tray is only available on Windows");
        }
    }
    println!("to finish: {}", registration.removal);
    Ok(0)
}

/// Tell the operating system to start the service.
async fn start() -> Result<i32> {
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
    let (spec, registration) = registration_for(&config, false, program)?;
    // The launcher has to exist before the task that runs it is registered.
    write_task_launcher(&spec)?;
    // The datastore comes before the supervisor: the server the supervisor starts
    // cannot open the store until it is answering.
    if let Some(store) = store_server(&config)? {
        let _ = store.ensure_running().await;
    }
    activate(&registration, true)?;
    if cfg!(windows) {
        // Repair an installation made by an older Phoenix that had no watchdog. An
        // existing task is left alone: `start` may have been run from another
        // directory, and re-creating the task from there would move its workspace.
        if !watchdog_registered() {
            if let Err(error) = install_watchdog(&config, installed_path(&paths).as_path()) {
                eprintln!("warning: the watchdog task could not be registered: {error}");
            }
        }
    }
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
    if !process_is_alive(record.pid) {
        // The pid is dead, or the operating system reused it for another program.
        // Writing a stop request for that program would be meaningless, and waiting
        // for it to exit would only delay the operator.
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
        if !process_is_alive(record.pid) {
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
    if cfg!(windows) {
        report.watchdog_registered = Some(watchdog_registered());
    }
    let hung = report.state == ServiceState::Running
        && heartbeat_is_stale(&paths, hung_threshold(&config));
    if hung {
        report.notes.push(
            "the supervisor has stopped refreshing its heartbeat; the watchdog will restart it"
                .to_string(),
        );
    }
    // The datastore's health is worth knowing on its own: it is what every other
    // surface depends on, and a store that is down is a service that cannot start.
    if let Some(store) = store_server(&config)? {
        let healthy = store.is_healthy().await;
        report.notes.push(if healthy {
            "the shared datastore is answering".to_string()
        } else {
            "the shared datastore is not answering; the watchdog will start it".to_string()
        });
        if !healthy {
            report.notes.push(format!(
                "the datastore task is {}",
                crate::server::store::STORE_TASK
            ));
        }
    }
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
    Ok(if hung || report.state.needs_attention() {
        1
    } else {
        0
    })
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

/// Run one watchdog pass.
///
/// The pass is deliberately one-shot: Task Scheduler owns the repetition, so there is
/// no long-lived watchdog process that could itself freeze. Everything it repairs is
/// read from files the supervisor already writes, so the pass works when the supervisor
/// is down — which is the only time it has anything to do.
async fn ensure() -> Result<i32> {
    // A watchdog that starts a supervisor with default settings because the real
    // configuration is broken would hide the break and point the service at the wrong
    // installation. Refuse instead; the next pass will try again after the operator
    // fixes the file.
    let config = match Config::load() {
        Ok(config) => config,
        Err(error) => {
            tracing::error!(%error, "the Phoenix configuration could not be loaded");
            return Ok(1);
        }
    };
    let paths = service_paths(&config);

    // A sanctioned stop is a decision, not a failure. The supervisor leaves the marker
    // behind precisely so every repair layer stands down until an operator starts it.
    if stop_requested(&paths) {
        tracing::info!("a stop was requested; the watchdog is standing down");
        return Ok(0);
    }

    // The datastore comes first: the supervisor's server cannot open the store until
    // it is answering, so a store that is down is a service that cannot start.
    if let Some(store) = store_server(&config)? {
        match store.ensure_running().await {
            Ok(true) => {}
            Ok(false) => tracing::info!("the datastore server was not answering; it was started"),
            Err(error) => {
                tracing::error!(%error, "the datastore server could not be started");
                return Ok(1);
            }
        }
    }

    // A crash loop is also a decision: the supervisor stopped restarting a server that
    // keeps failing, so the cause stays visible. Repeating the same start every minute
    // would hide it again. After the cooldown a single new attempt is allowed, and a
    // healthy probe clears the marker for good. The tray is repaired either way: it is
    // an independent surface, and a dead icon during a crash loop only makes the
    // failure harder to see.
    let mut supervisor_repair = true;
    let journal = SupervisorJournal::load(&paths.journal_file).journal;
    if let Some(crash_loop) = &journal.crash_loop {
        let age = chrono::Utc::now().signed_duration_since(crash_loop.detected_at);
        let cooldown = chrono::Duration::seconds(crash_loop_cooldown(&config).as_secs() as i64);
        if age < cooldown {
            let remaining = (cooldown - age).num_seconds().max(0);
            tracing::info!(
                remaining_seconds = remaining,
                "the service is in a crash-loop cooldown; the watchdog is standing down"
            );
            supervisor_repair = false;
        } else {
            tracing::info!("the crash-loop cooldown has expired; trying one new supervisor");
        }
    }

    if supervisor_repair {
        let (record, _) = PidRecord::load(&paths.pid_file);
        // A supervisor Phoenix cannot identify is still a supervisor: it may be the one
        // this pass is about to replace, seen from a context that is not allowed to
        // read it. Treating it as absent would start a second one beside it.
        let running = record.as_ref().filter(|record| {
            !matches!(
                process_identity(record.pid),
                ProcessIdentity::Gone | ProcessIdentity::Other
            )
        });
        match running {
            Some(record) => {
                if heartbeat_is_stale(&paths, hung_threshold(&config)) {
                    match process_identity(record.pid) {
                        ProcessIdentity::Phoenix => {
                            tracing::warn!(
                                pid = record.pid,
                                "the supervisor is alive but stopped refreshing its heartbeat; restarting it"
                            );
                        }
                        _ => {
                            // The supervisor is hung but cannot be confirmed as Phoenix.
                            // Killing a process Phoenix cannot identify is worse than
                            // leaving a hung one, so the pass reports it instead.
                            tracing::error!(
                                pid = record.pid,
                                "the supervisor stopped refreshing its heartbeat but could not be identified; it was left alone"
                            );
                            return Ok(1);
                        }
                    }
                    let _ = request_stop(&paths);
                    let grace = Duration::from_secs(
                        config
                            .service
                            .shutdown_grace_seconds
                            .max(5)
                            .saturating_add(10),
                    );
                    if !wait_for_exit(record.pid, grace).await {
                        // The pid named Phoenix when the pass began, but it may have
                        // exited while the grace period ran and the number may now
                        // belong to another program. Never signal a pid that is no
                        // longer identifiable as Phoenix.
                        if !process_is_phoenix(record.pid) {
                            tracing::info!(
                                pid = record.pid,
                                "the hung supervisor exited before it had to be killed"
                            );
                        } else {
                            tracing::warn!(
                                pid = record.pid,
                                "the supervisor did not stop within its grace period; killing it"
                            );
                            if let Err(error) =
                                phoenix_supervisor::process::force_kill_pid(record.pid)
                            {
                                tracing::error!(
                                    %error,
                                    pid = record.pid,
                                    "the hung supervisor could not be killed"
                                );
                                return Ok(1);
                            }
                            if !wait_for_exit(record.pid, Duration::from_secs(10)).await {
                                tracing::error!(
                                    pid = record.pid,
                                    "the hung supervisor is still running"
                                );
                                return Ok(1);
                            }
                        }
                    }
                    // The pid file is left in place on purpose: it still records the
                    // server pid, and the next supervisor uses it to stop an orphan.
                    clear_heartbeat(&paths);
                    if let Err(error) = start_supervisor() {
                        tracing::error!(%error, "the supervisor could not be started");
                        return Ok(1);
                    }
                    tracing::info!("the supervisor was restarted");
                }
            }
            None => {
                // A live lock holder means a supervisor is starting or its pid file
                // was lost. Starting a second one would only make the race louder.
                // A holder Phoenix cannot identify still counts: it may be a
                // supervisor that is on its way up.
                let lock_holder = std::fs::read_to_string(&paths.lock_file)
                    .ok()
                    .and_then(|raw| raw.trim().parse::<u32>().ok())
                    .filter(|pid| process_is_alive(*pid));
                if lock_holder.is_none() {
                    // A server that is answering without a supervisor is not one this
                    // pass can repair: a new supervisor would only fail to bind the
                    // port, and its restart loop would hide the real owner. The one
                    // exception is a server recorded in the pid file, because the new
                    // supervisor knows how to stop that orphan first.
                    let recorded_server = record
                        .as_ref()
                        .and_then(|record| record.server_pid)
                        .is_some_and(process_is_alive);
                    if !recorded_server && server_answering(&config).await {
                        tracing::info!(
                            "the server is answering but no supervisor is running; leaving it alone"
                        );
                    } else {
                        if record.is_some() {
                            tracing::info!("the supervisor is not running; starting it");
                        } else {
                            tracing::info!("no supervisor is running; starting one");
                        }
                        if let Err(error) = start_supervisor() {
                            tracing::error!(%error, "the supervisor could not be started");
                            return Ok(1);
                        }
                        tracing::info!("the supervisor was started");
                    }
                }
            }
        }
    }

    if let Err(error) = ensure_tray() {
        tracing::error!(%error, "the tray could not be checked");
        return Ok(1);
    }
    Ok(0)
}

/// How long a supervisor may go without a heartbeat before it is treated as hung.
///
/// The threshold is derived from the health settings rather than fixed: a supervisor
/// whose health checks and startup grace are generous must not be killed for doing
/// exactly what it was configured to do. The floor keeps a tiny configuration from
/// declaring a supervised restart a hang; the cap keeps a pathological one from
/// disabling the watchdog.
fn hung_threshold(config: &Config) -> Duration {
    let interval = config.service.health_check_interval_seconds.max(1);
    let failures = u64::from(config.service.health_check_failure_threshold.max(1));
    let grace = config.service.startup_grace_seconds;
    Duration::from_secs(
        interval
            .saturating_mul(failures.saturating_add(2))
            .saturating_add(grace)
            .clamp(90, 1800),
    )
}

/// How long a crash loop is left alone before one new attempt is made.
fn crash_loop_cooldown(config: &Config) -> Duration {
    Duration::from_secs(config.service.restart_window_seconds.clamp(600, 3600))
}

/// Wait for a process to disappear, up to a bound.
async fn wait_for_exit(pid: u32, timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if !process_is_alive(pid) {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Start the supervisor without waiting for it.
///
/// On Windows the Task Scheduler is asked first: it starts the installed copy as its
/// own task, so the supervisor outlives this one-shot pass and the scheduler keeps a
/// handle it can reason about. The detached spawn is the fallback for a manual
/// installation and for the other platforms.
fn start_supervisor() -> Result<()> {
    if cfg!(windows) && run_tool("schtasks", &["/Run", "/TN", SUPERVISOR_TASK]).is_ok() {
        return Ok(());
    }
    let exe = std::env::current_exe().context("the Phoenix program could not be located")?;
    let working_dir =
        std::env::current_dir().context("the Phoenix workspace could not be located")?;
    let args = vec!["service".to_string(), "run".to_string()];
    crate::server::tray::spawn_detached_with_env(
        &exe.to_string_lossy(),
        &args,
        &working_dir,
        &config_environment(),
    )
    .context("the supervisor could not be started")?;
    Ok(())
}

/// Bring the tray back when it was registered and died, without overriding a quit.
fn ensure_tray() -> Result<()> {
    if !cfg!(windows) {
        return Ok(());
    }
    if !crate::server::tray::autostart_installed() {
        return Ok(());
    }
    if crate::server::tray::stop_marker().is_file() {
        // The operator quit the icon. A later logon or `phoenix tray` clears the
        // marker; the watchdog must not undo an explicit decision.
        return Ok(());
    }
    if crate::server::tray::pid_alive() {
        return Ok(());
    }
    crate::server::tray::ensure_running()?;
    tracing::info!("the tray was not running and was restarted");
    Ok(())
}

/// Whether the Windows watchdog task is registered.
fn watchdog_registered() -> bool {
    std::process::Command::new("schtasks")
        .args(["/Query", "/TN", WINDOWS_WATCHDOG_TASK])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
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

/// Whether something is answering on the configured HTTP surface.
async fn server_answering(config: &Config) -> bool {
    let Ok(probe) = health_probe(config) else {
        return false;
    };
    probe.probe().await.state != HealthState::Unreachable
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
            let command = registration
                .command
                .clone()
                .context("the task registration has no command")?;
            run_tool(
                "schtasks",
                &[
                    "/Create",
                    "/TN",
                    SUPERVISOR_TASK,
                    "/TR",
                    &command,
                    "/SC",
                    "ONLOGON",
                    "/RL",
                    "LIMITED",
                    "/F",
                ],
            )?;
            if start {
                run_tool("schtasks", &["/Run", "/TN", SUPERVISOR_TASK])?;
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
            let _ = run_tool("schtasks", &["/End", "/TN", SUPERVISOR_TASK]);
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
            let _ = run_tool("schtasks", &["/End", "/TN", SUPERVISOR_TASK]);
        }
        ServiceManager::Container | ServiceManager::Manual => {}
    }
}

/// Run an operating system tool and report what it said when it failed.
pub(crate) fn run_tool(program: &str, arguments: &[&str]) -> Result<()> {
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
        .and_then(|()| phoenix_supervisor::logs::open_for_append(path));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The registry's answer is read by shape, not by its words.
    #[test]
    fn the_registry_path_is_read_by_shape() {
        let output = "\r\nHKEY_CURRENT_USER\\Environment\r\n    Path    REG_EXPAND_SZ    C:\\Python312\\;C:\\Tools\\with space\\;C:\\Python312\\\r\n\r\n";
        assert_eq!(
            registry_path_entries(output),
            vec![
                "C:\\Python312\\".to_string(),
                "C:\\Tools\\with space\\".to_string(),
            ],
            "the entries are read in order and the duplicate is dropped"
        );
    }

    #[test]
    fn a_registry_answer_without_a_path_reads_as_nothing() {
        assert!(registry_path_entries("").is_empty());
        assert!(registry_path_entries("HKEY_CURRENT_USER\\Environment\r\n").is_empty());
        assert!(registry_path_entries("    Path    REG_DWORD    0x1\r\n").is_empty());
    }
}
