use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result};
use phoenix_config::{Config, RestartPolicy, ServiceScope};
use phoenix_supervisor::journal::SupervisorJournal;
use phoenix_supervisor::service::{
    render, render_task_scheduler_watchdog_for, windows_task_launcher, write_registration,
    Registration, ServiceManager, ServiceSpec, WINDOWS_WATCHDOG_TASK,
};
use phoenix_supervisor::state::{
    clear_heartbeat, heartbeat_is_stale, load_scope, process_identity, process_is_alive,
    process_is_phoenix, process_is_stale, request_stop, save_scope, stop_request_ttl,
    stop_requested, PidRecord, ProcessIdentity, ServicePaths,
};
use phoenix_supervisor::{
    HealthProbe, HealthReport, HealthState, LazyStore, ServiceReport, ServiceState, Supervisor,
    SupervisorConfig, SupervisorOutcome,
};
use tokio_util::sync::CancellationToken;

use crate::cli::{ServiceArgs, ServiceSubcommand};

pub(crate) const SUPERVISOR_TASK: &str = "com.phoenix.agent";

/// SL-11: explicit escape hatch for a single command when `service.enabled`
/// is false. There is no CLI flag in `ServiceArgs`, so the override is an
/// explicit environment flag rather than a hidden behaviour change.
const SERVICE_FORCE_ENV: &str = "PHOENIX_SERVICE_FORCE";

fn force_requested(value: Option<&str>) -> bool {
    matches!(
        value.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

fn activation_allowed(config: &Config, command: &str) -> bool {
    if config.service.enabled || force_requested(std::env::var(SERVICE_FORCE_ENV).ok().as_deref()) {
        return true;
    }
    eprintln!(
        "service.enabled is false in phoenix.toml; `phoenix service {command}` is disabled; set service.enabled=true (and service.autostart=true) to enable the always-on service, or run `PHOENIX_SERVICE_FORCE=1 phoenix service {command}` to override this once"
    );
    false
}

/// SL-07: boot-time persistence is the out-of-box default, but a per-user tray
/// install is inherently interactive. An explicit `--system` still wins over
/// `--with-tray`.
fn effective_install_system(
    explicit_system: bool,
    with_tray: bool,
    configured: ServiceScope,
) -> bool {
    explicit_system || (!with_tray && configured == ServiceScope::System)
}

#[cfg(windows)]
fn windows_is_elevated() -> bool {
    let output = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    matches!(output, Ok(output) if String::from_utf8_lossy(&output.stdout).trim().eq_ignore_ascii_case("true"))
}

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

pub fn service_paths(config: &Config) -> ServicePaths {
    let configured_home = phoenix_supervisor::state::state_home();
    let explicit_home = std::env::var_os("PHOENIX_HOME").is_some();
    let scope =
        load_scope(&ServicePaths::new(configured_home.clone())).unwrap_or(config.service.scope);
    let home = service_state_home(
        configured_home,
        explicit_home,
        scope,
        phoenix_supervisor::service::system_state_home(),
    );
    let log_dir = if config.service.log_dir.trim().is_empty() {
        home.join("logs")
    } else {
        PathBuf::from(config.service.log_dir.trim())
    };
    ServicePaths::with_log_dir(home, log_dir)
}

fn service_state_home(
    configured_home: PathBuf,
    explicit_home: bool,
    scope: ServiceScope,
    system_home: Option<PathBuf>,
) -> PathBuf {
    if !explicit_home && scope == ServiceScope::System {
        if let Some(system_home) = system_home {
            return system_home;
        }
    }
    configured_home
}

fn supervisor_config(config: &Config, program: PathBuf) -> SupervisorConfig {
    let environment = config_environment();
    let state_home = service_paths(config).home;
    let token = config
        .server
        .api_token
        .as_ref()
        .map(|token| token.expose().to_string());
    // The supervisor opens its datastore on the first recovery/escalation use,
    // never before the server child is spawned: the full repository open
    // (connect, migration preflight, owner repair) used to delay every service
    // start. A failed open is logged by the supervisor and keeps the same
    // fallbacks as a host with no store at all.
    let store_config = config.clone();
    let store = LazyStore::lazy(std::sync::Arc::new(move || {
        let config = store_config.clone();
        Box::pin(async move {
            crate::ops::exec::open_store(&config, false)
                .await
                .map(|(store, _)| std::sync::Arc::new(store))
                .map_err(|error| format!("{error:#}"))
        })
    }));
    SupervisorConfig {
        service: config.service.clone(),
        program,
        args: vec!["serve".to_string()],
        env: environment,
        current_dir: std::env::current_dir().ok(),
        health_base_url: crate::config::server_base_url(config),
        api_token: token,
        database_path: if config.database.engine == phoenix_config::DatabaseEngine::Surreal {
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
        state_home,
        // The supervisor escalates through the datastore when the gateway is
        // dying: the lazily-opened store lets crash-loop and health escalations
        // land in the operator's inbox instead of vanishing into a log file
        // nobody reads at 4am, without paying for the open before the server
        // child has even started.
        store,
    }
}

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

async fn run_supervisor(no_restart: bool) -> Result<i32> {
    let config = Config::load()?;
    refresh_windows_path();
    let program = std::env::current_exe().context("the Phoenix program could not be located")?;
    let mut service = config.service.clone();
    // SL-11: `service.enabled` gates activation/repair from install/start/
    // ensure. An explicit `service run` is already the operator's decision,
    // so the supervisor itself never refuses to run.
    service.enabled = true;
    if no_restart {
        service.restart_policy = RestartPolicy::Never;
    }
    let mut supervisor_config = supervisor_config(&config, program);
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

fn config_environment() -> Vec<(String, String)> {
    let mut environment = Vec::new();
    if let Ok(value) = std::env::var("PHOENIX_SERVICE_STARTUP_GRACE_SECONDS") {
        environment.push(("PHOENIX_SERVICE_STARTUP_GRACE_SECONDS".to_string(), value));
    }
    if let Ok(path) = phoenix_config::Config::discover_path() {
        let absolute = std::path::absolute(&path).unwrap_or(path);
        environment.push(("PHOENIX_CONFIG".to_string(), absolute.display().to_string()));
    }
    // A system-scope task runs as SYSTEM, whose APPDATA is not the operator's
    // profile directory. Pass the model profile path, never its contents, so
    // startup and the CLI resolve the same model and evaluation selections.
    if let Ok(sources) = phoenix_config::model_config::discover() {
        let absolute = std::path::absolute(&sources.operator).unwrap_or(sources.operator);
        environment.push((
            phoenix_config::model_config::ENV_OPERATOR.to_string(),
            absolute.display().to_string(),
        ));
    }
    environment
}

fn installed_path(paths: &ServicePaths) -> PathBuf {
    paths.home.join("bin").join(if cfg!(windows) {
        "phoenix.exe"
    } else {
        "phoenix"
    })
}

fn install_program(paths: &ServicePaths) -> Result<PathBuf> {
    let source = std::env::current_exe().context("the Phoenix program could not be located")?;
    install_binary(&source, &installed_path(paths))
}

fn program_for_start(
    source: &std::path::Path,
    target: &std::path::Path,
    supervisor_running: bool,
) -> Result<PathBuf> {
    if source != target && target.is_file() && supervisor_running {
        // A live service may have the target executable mapped. Keep `start`
        // idempotent; `restart` stops it first and then deploys the new binary.
        return Ok(target.to_path_buf());
    }
    install_binary(source, target)
}

fn install_binary(source: &std::path::Path, target: &std::path::Path) -> Result<PathBuf> {
    if source == target {
        return Ok(target.to_path_buf());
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
    // Stage a versioned copy next to the canonical path, then swap it in with
    // a rename on the same filesystem. The old binary is kept as
    // `phoenix.previous` for rollback. We never delete unrelated `phoenix*`
    // files: a registered task could still point at them (SL-08).
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default();
    let extension = if cfg!(windows) { ".exe" } else { "" };
    let staged = bin_dir.join(format!(
        "phoenix-{}-{stamp}{extension}",
        phoenix_core::VERSION
    ));
    std::fs::copy(source, &staged)
        .with_context(|| format!("the program could not be staged at {}", staged.display()))?;
    let previous = bin_dir.join(format!("phoenix.previous{extension}"));
    if target.is_file() {
        let _ = std::fs::remove_file(&previous);
        if let Err(error) = std::fs::rename(&target, &previous) {
            let _ = std::fs::remove_file(&staged);
            return Err(error).context("the previous install could not be kept for rollback");
        }
    }
    match std::fs::rename(&staged, &target) {
        Ok(()) => Ok(target.to_path_buf()),
        Err(error) => {
            if previous.is_file() {
                let _ = std::fs::rename(&previous, &target);
            }
            let _ = std::fs::remove_file(&staged);
            Err(error).with_context(|| {
                format!("the program could not be installed at {}", target.display())
            })
        }
    }
}

fn scope_of(system: bool) -> ServiceScope {
    if system {
        ServiceScope::System
    } else {
        ServiceScope::User
    }
}

fn persisted_system(config: &Config, paths: &ServicePaths) -> bool {
    let user_scope = if std::env::var_os("PHOENIX_HOME").is_none()
        && paths.home != phoenix_supervisor::state::state_home()
    {
        load_scope(&ServicePaths::new(phoenix_supervisor::state::state_home()))
    } else {
        None
    };
    load_scope(paths)
        .or(user_scope)
        .unwrap_or(config.service.scope)
        == ServiceScope::System
}

/// A supervisor still running from a service home other than the one being
/// installed. Windows has a single `com.phoenix.agent` task name, but the tray
/// fallback can start a supervisor from the per-user home beside a SYSTEM one;
/// activating an install while that process lives leaves two servers fighting
/// for the same port.
fn foreign_supervisor(config: &Config) -> Option<(PathBuf, u32)> {
    let local = service_paths(config).home;
    running_supervisor_any_scope().filter(|(home, _)| *home != local)
}

/// Every service home a supervisor could be running from: this installation's
/// home, the system-wide home, and the per-user home.
pub(crate) fn supervisor_homes() -> Vec<PathBuf> {
    let mut homes = vec![phoenix_supervisor::state::state_home()];
    if let Some(system) = phoenix_supervisor::service::system_state_home() {
        if !homes.contains(&system) {
            homes.push(system);
        }
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let user = PathBuf::from(appdata).join("phoenix");
        if !homes.contains(&user) {
            homes.push(user);
        }
    }
    homes
}

/// The supervisor pid recorded in one service home's lock, if it is alive.
pub(crate) fn running_supervisor(home: &Path) -> Option<u32> {
    let paths = ServicePaths::new(home.to_path_buf());
    let pid = std::fs::read_to_string(&paths.lock_file)
        .ok()?
        .trim()
        .parse::<u32>()
        .ok()?;
    process_is_alive(pid).then_some(pid)
}

/// Any live supervisor on this machine, whichever scope started it.
pub(crate) fn running_supervisor_any_scope() -> Option<(PathBuf, u32)> {
    supervisor_homes()
        .into_iter()
        .find_map(|home| running_supervisor(&home).map(|pid| (home, pid)))
}

fn registration(config: &Config, system: bool) -> Result<Registration> {
    Ok(registration_for(config, system, installed_path(&service_paths(config)))?.1)
}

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
        system,
    );
    let registration = render(manager, &spec);
    Ok((spec, registration))
}

fn watchdog_registration_for(
    config: &Config,
    program: PathBuf,
    system: bool,
) -> (ServiceSpec, Registration) {
    let spec = service_spec(
        config,
        program,
        vec!["service".to_string(), "ensure".to_string()],
        WINDOWS_WATCHDOG_TASK,
        system,
    );
    let registration = render_task_scheduler_watchdog_for(&spec);
    (spec, registration)
}

fn service_spec(
    config: &Config,
    program: PathBuf,
    args: Vec<String>,
    label: &str,
    system: bool,
) -> ServiceSpec {
    let paths = service_paths(config);
    let mut spec = ServiceSpec {
        program,
        args,
        working_dir: std::env::current_dir().ok(),
        environment: config_environment(),
        restart_policy: config.service.restart_policy,
        restart_seconds: config.service.backoff_max_ms / 1000,
        scope: scope_of(system),
        user: None,
        label: label.to_string(),
        log_dir: Some(paths.log_dir.clone()),
        launcher: None,
    };
    spec.launcher = Some(task_launcher_path(&paths, label, &spec));
    spec
}

fn task_launcher_path(paths: &ServicePaths, label: &str, spec: &ServiceSpec) -> PathBuf {
    let contents = windows_task_launcher(spec);
    let name = label.replace('.', "-");
    paths
        .service_dir
        .join(format!("{name}-{}.cmd", content_digest(&contents)))
}

fn content_digest(contents: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in contents.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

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

fn store_server(config: &Config) -> Result<Option<crate::server::store::StoreServer>> {
    let base = configuration_directory();
    crate::server::store::StoreServer::from_config(config, &base)
}

fn configuration_directory() -> std::path::PathBuf {
    match phoenix_config::Config::discover_path() {
        Ok(path) => path
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| std::path::PathBuf::from(".")),
        Err(_) => std::path::PathBuf::from("."),
    }
}

fn install(
    explicit_system: bool,
    no_start: bool,
    print_only: bool,
    with_tray: bool,
) -> Result<i32> {
    let config = Config::load()?;
    let paths = service_paths(&config);
    // SL-11: `enabled` is a real gate now. `--print-only` stays available so an
    // operator can still inspect what would be installed.
    if !print_only && !activation_allowed(&config, "install") {
        return Ok(1);
    }
    // SL-07: boot-time scope is the default. Per-user tray installs stay in
    // user scope, and a missing elevation falls back to the logon task with an
    // actionable message instead of leaving an unregistered machine.
    let mut system = effective_install_system(explicit_system, with_tray, config.service.scope);
    #[cfg(windows)]
    {
        if system && !windows_is_elevated() {
            eprintln!(
                "warning: installing a session-0 SYSTEM/ONSTART task requires an elevated prompt"
            );
            eprintln!(
                "note: right-click Terminal, choose 'Run as administrator', then re-run `phoenix service install --system` for reboot survival; falling back to a per-user logon task for now"
            );
            system = false;
        }
    }
    if !print_only {
        if let Some((home, pid)) = foreign_supervisor(&config) {
            eprintln!(
                "warning: another Phoenix supervisor is running from {} (pid {pid}); \
                 one supervisor per machine is supported. Stop it first with \
                 `phoenix service stop` from that installation, or the two will compete \
                 for port {}.",
                home.display(),
                config.server.port
            );
        }
    }
    let program = if print_only {
        installed_path(&paths)
    } else {
        install_program(&paths)?
    };
    let (mut spec, mut registration) = registration_for(&config, system, program.clone())?;
    let (mut watchdog_spec, watchdog) = watchdog_registration_for(&config, program.clone(), system);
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
    write_task_launcher(&spec)?;
    save_scope(&paths, scope_of(system)).context("the service scope could not be persisted")?;
    if !config.service.enabled {
        println!(
            "note: service.enabled is false; this install was allowed by the explicit {SERVICE_FORCE_ENV} override and will stay disabled after a reboot"
        );
    }
    println!("installed the program at {}", program.display());
    if registration.path.as_os_str().is_empty() {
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
    // Auxiliary registrations are best effort: a missing watchdog task, store
    // task or tray autostart must not prevent the primary service from being
    // activated. The supervisor itself restarts the agent.
    if cfg!(windows) {
        match install_watchdog(&config, &program, system) {
            Ok(()) => println!("registered the {WINDOWS_WATCHDOG_TASK} watchdog task"),
            Err(error) => eprintln!("warning: the watchdog task was not registered: {error}"),
        }
    } else {
        println!(
            "the service manager restarts the supervisor by itself; no watchdog task is needed"
        );
    }
    match store_server(&config) {
        Ok(Some(store)) => match store.register_task(system) {
            Ok(()) => println!(
                "registered the {} datastore task",
                crate::server::store::STORE_TASK
            ),
            Err(error) => eprintln!("warning: the datastore task was not registered: {error}"),
        },
        Ok(None) => {}
        Err(error) => eprintln!("warning: the datastore task could not be configured: {error}"),
    }
    if with_tray {
        if cfg!(windows) {
            match crate::server::tray::install_autostart(&program) {
                Ok(()) => println!("registered the tray to start at login"),
                Err(error) => eprintln!("warning: tray autostart was not registered: {error}"),
            }
        } else {
            println!("the notification-area tray is only available on Windows");
        }
    }
    if no_start && !registers_windows_autostart_without_start(registration.manager) {
        println!("to activate it: {}", registration.activation);
        return Ok(0);
    }
    let start_now = !no_start;
    if let Err(error) = activate(&registration, start_now) {
        if !system {
            return Err(error);
        }
        // SL-07: a machine-wide registration can still be refused (no
        // privileges, policy, or a manager that is not present). Fall back to
        // the per-user task and say plainly what was lost.
        eprintln!("warning: the system-scope registration could not be activated: {error}");
        eprintln!(
            "note: falling back to a per-user logon task; Phoenix will not start after a reboot until someone logs on -- run the install from an elevated prompt (Windows) or as root (systemd) to keep boot-time operation"
        );
        system = false;
        let (fallback_spec, fallback_registration) =
            registration_for(&config, system, program.clone())?;
        write_registration(&fallback_registration).with_context(|| {
            format!(
                "the fallback registration could not be written to {}",
                fallback_registration.path.display()
            )
        })?;
        write_task_launcher(&fallback_spec)?;
        save_scope(&paths, scope_of(system))
            .context("the fallback service scope could not be persisted")?;
        let (fallback_watchdog_spec, _) =
            watchdog_registration_for(&config, program.clone(), system);
        if cfg!(windows) {
            if let Err(error) = install_watchdog(&config, &program, system) {
                eprintln!("warning: the fallback watchdog task was not registered: {error}");
            }
        }
        spec = fallback_spec;
        registration = fallback_registration;
        watchdog_spec = fallback_watchdog_spec;
        activate(&registration, start_now)?;
    }
    if cfg!(windows) {
        // The registration above restores Task Scheduler's default 72-hour
        // execution limit on every /Create; the supervisor must never be
        // killed for running too long.
        if let Err(error) = apply_durable_task_settings(SUPERVISOR_TASK) {
            eprintln!(
                "warning: the {SUPERVISOR_TASK} task settings could not be made durable: {error}"
            );
        }
    }
    // SL-14: after activation, only the launchers referenced by the active
    // tasks are valid. Older digest-named copies are dead weight and can point
    // at a deleted binary.
    let mut keep: Vec<std::path::PathBuf> = Vec::new();
    if let Some(launcher) = spec.launcher.clone() {
        keep.push(launcher);
    }
    if let Some(launcher) = watchdog_spec.launcher.clone() {
        keep.push(launcher);
    }
    prune_stale_launchers(&paths, &keep);
    if no_start {
        println!(
            "the service startup task was registered; the install command did not directly launch Phoenix"
        );
    } else {
        println!("{}", activation_summary(registration.manager));
    }
    Ok(0)
}

fn remove_task_launchers(paths: &ServicePaths) {
    prune_stale_launchers(paths, &[]);
}

fn prune_stale_launchers(paths: &ServicePaths, keep: &[PathBuf]) {
    let Ok(entries) = std::fs::read_dir(&paths.service_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("com-phoenix-")
            && name.ends_with(".cmd")
            && !keep.iter().any(|path| path == &entry.path())
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn install_watchdog(config: &Config, program: &std::path::Path, system: bool) -> Result<()> {
    if !cfg!(windows) {
        return Ok(());
    }
    let (spec, registration) = watchdog_registration_for(config, program.to_path_buf(), system);
    write_task_launcher(&spec)?;
    let command = registration
        .command
        .as_deref()
        .context("the watchdog registration has no command")?;
    let mut arguments = vec![
        "/Create",
        "/TN",
        WINDOWS_WATCHDOG_TASK,
        "/TR",
        command,
        "/SC",
        "MINUTE",
        "/MO",
        "1",
    ];
    if system {
        arguments.extend_from_slice(&["/RU", "SYSTEM", "/RL", "HIGHEST"]);
    } else {
        arguments.extend_from_slice(&["/RL", "LIMITED"]);
    }
    arguments.push("/F");
    run_tool("schtasks", &arguments)
}

/// Make a registered Task Scheduler task durable for an always-on service:
/// no execution time limit (the 72-hour default would kill the supervisor)
/// and a start when a scheduled start was missed (a reboot mid-run).
pub(crate) fn apply_durable_task_settings(task_name: &str) -> Result<()> {
    if !cfg!(windows) {
        return Ok(());
    }
    let script = phoenix_supervisor::service::durable_task_settings_script(task_name);
    run_tool(
        "powershell.exe",
        &["-NoProfile", "-NonInteractive", "-Command", script.as_str()],
    )
}

fn uninstall(system: bool, with_tray: bool) -> Result<i32> {
    let config = Config::load().context("cannot load Phoenix configuration")?;
    let paths = service_paths(&config);
    let system = system || persisted_system(&config, &paths);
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

async fn start() -> Result<i32> {
    let config = Config::load().context("cannot load Phoenix configuration")?;
    if !activation_allowed(&config, "start") {
        return Ok(1);
    }
    let paths = service_paths(&config);
    let source = std::env::current_exe().context("the Phoenix program could not be located")?;
    let target = installed_path(&paths);
    let (record, record_error) = PidRecord::load(&paths.pid_file);
    let (lock_pid, lock_error) = match read_lock_pid(&paths.lock_file) {
        Ok(pid) => (pid, None),
        Err(error) => {
            tracing::warn!(%error, "the supervisor lock could not be used to check service state");
            (None, Some(error.to_string()))
        }
    };
    let service_running = service_process_running(record.as_ref(), lock_pid, process_is_alive);
    if let Some(error) = record_error {
        if !service_running {
            anyhow::bail!(
                "{error}; refusing to replace or start Phoenix because service state is unknown"
            );
        }
        tracing::warn!(%error, "the supervisor PID record is unreadable; a live lock owner or server child was found");
    }
    if let Some(error) = lock_error {
        if !service_running {
            anyhow::bail!("the supervisor lock is unreadable and no live service process could be confirmed: {error}");
        }
        tracing::warn!(%error, "the supervisor lock is unreadable; a live PID record or server child was found");
    }
    let program = program_for_start(&source, &target, service_running)?;
    let mut system = persisted_system(&config, &paths);
    let (spec, registration) = registration_for(&config, system, program.clone())?;
    write_task_launcher(&spec)?;
    if let Some(store) = store_server(&config)? {
        store
            .ensure_running()
            .await
            .context("the datastore did not become healthy before service startup")?;
    }
    if let Err(error) = activate(&registration, true) {
        if !system {
            return Err(error);
        }
        // SL-07: a machine-wide task may have been registered by an older
        // install without the privileges to start it. Fall back rather than
        // leaving the operator with a stopped service and no explanation.
        eprintln!("warning: the system-scope service could not be started: {error}");
        eprintln!(
            "note: falling back to the per-user task; re-install from an elevated prompt (Windows) or as root (systemd) for reboot survival"
        );
        system = false;
        let (fallback_spec, fallback_registration) = registration_for(&config, system, program)?;
        write_task_launcher(&fallback_spec)?;
        save_scope(&paths, scope_of(system))
            .context("the fallback service scope could not be persisted")?;
        activate(&fallback_registration, true)?;
    }
    if activation_starts_service(registration.manager) {
        start_supervisor(&paths, hung_threshold(&config))
            .await
            .context("the service activation did not produce a ready supervisor")?;
    }
    if cfg!(windows) {
        // Refresh existing launchers too: their environment captures state and
        // operator-config paths. Otherwise watchdog repair can start Phoenix
        // with an older profile than the service start command just selected.
        if let Err(error) = apply_durable_task_settings(SUPERVISOR_TASK) {
            eprintln!(
                "warning: the {SUPERVISOR_TASK} task settings could not be made durable: {error}"
            );
        }
        if let Err(error) = install_watchdog(&config, installed_path(&paths).as_path(), system) {
            eprintln!("warning: the watchdog task could not be registered: {error}");
        }
    }
    if activation_starts_service(registration.manager) {
        println!("the service is registered and running");
    } else {
        println!("{}", activation_summary(registration.manager));
    }
    Ok(0)
}

async fn stop() -> Result<i32> {
    let config = Config::load().context("cannot load Phoenix configuration")?;
    let paths = service_paths(&config);
    let (record, record_error) = PidRecord::load(&paths.pid_file);
    if let Some(error) = &record_error {
        tracing::warn!(%error, "the supervisor PID record could not be read; shutdown will use the lock owner when available");
    }
    // The PID record and lock file are published independently. A failed
    // restart can leave a stale PID record beside a live lock; stopping from
    // the record alone then strands the lock holder and its server child.
    let (lock_pid, lock_error) = match read_lock_pid(&paths.lock_file) {
        Ok(pid) => (pid, None),
        Err(error) => {
            tracing::warn!(%error, "the supervisor lock could not be used to identify a process");
            (None, Some(error.to_string()))
        }
    };
    let supervisor_pid =
        select_live_supervisor_pid(record.as_ref().map(|record| record.pid), lock_pid, |pid| {
            !process_is_stale(pid)
        });
    let Some(supervisor_pid) = supervisor_pid else {
        if let Some(error) = record_error {
            eprintln!(
                "the service state is unreadable, so shutdown could not be confirmed: {error}"
            );
            return Ok(1);
        }
        if let Some(error) = lock_error {
            eprintln!(
                "the service lock is unreadable, so shutdown could not be confirmed: {error}"
            );
            return Ok(1);
        }
        ensure_server_stopped(&paths)?;
        if record.is_some() {
            PidRecord::remove(&paths.pid_file)
                .context("the stale supervisor PID record could not be removed")?;
            println!("the service is not running; the stale pid file was removed after child shutdown was confirmed");
        } else {
            println!("the service is not running");
        }
        return Ok(0);
    };
    // SL-15: the request names the supervisor that wrote it and carries a
    // timestamp, so a died-mid-stop supervisor cannot latch a permanent stop.
    let registration = registration(&config, persisted_system(&config, &paths))?;
    request_stop(&paths, Some(supervisor_pid)).context("the stop request could not be written")?;
    if let Err(error) = stop_registration(&registration) {
        tracing::warn!(%error, "the service manager could not stop Phoenix; waiting for its direct stop request");
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(45);
    while std::time::Instant::now() < deadline {
        if process_is_stale(supervisor_pid) {
            ensure_server_stopped(&paths).context(
                "the supervisor exited, but Phoenix child shutdown could not be confirmed",
            )?;
            println!("the service stopped");
            return Ok(0);
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    eprintln!("the service did not stop in time; asking the operating system to stop it");
    if let Err(error) = stop_registration(&registration) {
        tracing::warn!(%error, "the service manager could not force-stop Phoenix");
    }
    if process_is_phoenix(supervisor_pid) {
        match phoenix_supervisor::process::force_kill_pid(supervisor_pid) {
            Ok(()) => {
                if wait_for_exit(supervisor_pid, Duration::from_secs(10)).await {
                    ensure_server_stopped(&paths).context(
                        "the supervisor was force-stopped, but Phoenix child shutdown could not be confirmed",
                    )?;
                    println!("the service was force-stopped after its grace period");
                    return Ok(0);
                }
                tracing::error!(
                    pid = supervisor_pid,
                    "the Phoenix supervisor did not exit after the force-stop request"
                );
            }
            Err(error) => {
                tracing::error!(pid = supervisor_pid, %error, "the Phoenix supervisor could not be force-stopped")
            }
        }
    }
    eprintln!(
        "the service at pid {} is still running; its state is unknown",
        supervisor_pid
    );
    Ok(1)
}

fn read_lock_pid(path: &Path) -> Result<Option<u32>> {
    let contents = match std::fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("the lock file at {} could not be read", path.display()))
        }
    };
    let trimmed = contents.trim();
    if trimmed.is_empty() {
        anyhow::bail!(
            "the lock file at {} is empty, so its supervisor owner cannot be determined",
            path.display()
        );
    }
    let pid = trimmed.parse::<u32>().with_context(|| {
        format!(
            "the lock file at {} does not contain a valid process ID",
            path.display()
        )
    })?;
    if pid == 0 {
        anyhow::bail!(
            "the lock file at {} contains invalid process ID 0",
            path.display()
        );
    }
    Ok(Some(pid))
}

fn live_server_pid(record: Option<&PidRecord>, is_alive: impl Fn(u32) -> bool) -> Option<u32> {
    record
        .and_then(|record| record.server_pid)
        .filter(|pid| is_alive(*pid))
}

fn ensure_server_stopped(paths: &ServicePaths) -> Result<()> {
    let (record, error) = PidRecord::load(&paths.pid_file);
    if let Some(error) = error {
        anyhow::bail!("the server child state could not be read: {error}");
    }
    if let Some(pid) = live_server_pid(record.as_ref(), process_is_alive) {
        anyhow::bail!(
            "the supervisor exited but Phoenix server child pid {pid} is still alive; the stop request did not complete"
        );
    }
    Ok(())
}

fn select_live_supervisor_pid(
    record_pid: Option<u32>,
    lock_pid: Option<u32>,
    is_alive: impl Fn(u32) -> bool,
) -> Option<u32> {
    lock_pid
        .filter(|pid| is_alive(*pid))
        .or_else(|| record_pid.filter(|pid| is_alive(*pid)))
}

fn service_process_running(
    record: Option<&PidRecord>,
    lock_pid: Option<u32>,
    is_alive: impl Fn(u32) -> bool,
) -> bool {
    select_live_supervisor_pid(record.map(|record| record.pid), lock_pid, &is_alive).is_some()
        || live_server_pid(record, is_alive).is_some()
}

async fn status(json: bool) -> Result<i32> {
    let config = Config::load().context("cannot load Phoenix configuration")?;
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
    if let Ok((store, _)) = crate::ops::exec::open_store(&config, false).await {
        if let Ok(active) = store.kill_switch_active().await {
            report.autopilot_suppressed = Some(active);
            if active {
                report.notes.push(
                    "the fleet kill switch is engaged; autopilot ticks are suppressed".to_string(),
                );
            }
        }
    }
    if !config.service.enabled {
        report.notes.push(
            "service.enabled is false; the watchdog stands down and install/start/ensure are disabled (override one command with PHOENIX_SERVICE_FORCE=1); stop/status/logs/health remain available"
                .to_string(),
        );
    }
    match health_probe(&config) {
        Ok(probe) => report.health = Some(probe.probe().await),
        // Keep the failure visible in the report instead of silently
        // attaching no health at all.
        Err(error) => {
            report.health = Some(HealthReport::unreachable(
                "/api/ready",
                format!("the health probe could not be built: {error}"),
            ));
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", report.render());
    }
    Ok(status_exit_code(
        &report.state,
        hung,
        report.health.as_ref(),
    ))
}

/// Exit code of `service status`: a running supervisor whose API is not
/// healthy is a failure even though the process is alive. A stopped or
/// registered service is not failed merely because nothing answers the probe.
fn status_exit_code(state: &ServiceState, hung: bool, health: Option<&HealthReport>) -> i32 {
    let unhealthy_while_running = *state == ServiceState::Running
        && health.is_some_and(|report| !phoenix_supervisor::report::health_is_healthy(report));
    if hung || state.needs_attention() || unhealthy_while_running {
        1
    } else {
        0
    }
}

fn logs(lines: usize) -> Result<i32> {
    let config = Config::load().context("cannot load Phoenix configuration")?;
    let paths = service_paths(&config);
    let files = phoenix_supervisor::logs::list_logs(&paths.log_dir);
    if files.is_empty() {
        println!("there are no logs in {}", paths.log_dir.display());
        return Ok(0);
    }
    for file in files {
        println!("===== {} =====", file.display());
        // SL-16: stream through a BufReader and keep only the requested tail,
        // never loading a multi-megabyte log into a String first.
        match tail_lines(&file, lines) {
            Ok(tail) => {
                for line in tail {
                    println!("{line}");
                }
            }
            Err(error) => eprintln!("could not read {}: {error}", file.display()),
        }
    }
    Ok(0)
}

fn tail_lines(path: &Path, lines: usize) -> std::io::Result<Vec<String>> {
    use std::io::{BufRead, BufReader};

    let mut tail = VecDeque::with_capacity(lines.min(4096));
    if lines == 0 {
        return Ok(Vec::new());
    }
    let file = std::fs::File::open(path)?;
    for line in BufReader::new(file).lines() {
        let line = line?;
        if tail.len() == lines {
            tail.pop_front();
        }
        tail.push_back(line);
    }
    Ok(tail.into())
}

async fn ensure() -> Result<i32> {
    let config = match Config::load() {
        Ok(config) => config,
        Err(error) => {
            tracing::error!(%error, "the Phoenix configuration could not be loaded");
            return Ok(1);
        }
    };
    let paths = service_paths(&config);

    // SL-11: the watchdog is the automatic path. When the master switch is
    // off it stands down; it never silently repairs a service the operator
    // disabled. Explicit `service start` (or the env override) remains the
    // way back.
    if !config.service.enabled && !force_requested(std::env::var(SERVICE_FORCE_ENV).ok().as_deref())
    {
        tracing::info!(
            "service.enabled is false; the watchdog is standing down (set service.enabled=true or PHOENIX_SERVICE_FORCE=1 to resume)"
        );
        return Ok(0);
    }

    if stop_requested(
        &paths,
        stop_request_ttl(config.service.shutdown_grace_seconds),
    ) {
        tracing::info!("a stop was requested; the watchdog is standing down");
        return Ok(0);
    }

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

    let mut supervisor_repair = true;
    let journal = SupervisorJournal::load(&paths.journal_file).journal;
    if let Some(crash_loop) = &journal.crash_loop {
        // SL-04/05: both sides read the same persisted deadline. A healthy
        // probe may mark `recovered_at`, but it must not shorten this window.
        let deadline = crash_loop.cooldown_deadline(crash_loop_cooldown(&config).as_secs());
        let remaining = deadline
            .signed_duration_since(chrono::Utc::now())
            .num_seconds();
        if remaining > 0 {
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
        let (record, record_error) = PidRecord::load(&paths.pid_file);
        if let Some(error) = record_error {
            tracing::warn!(%error, "the supervisor PID record could not be read; checking the lock owner");
        }
        let (lock_pid, lock_error) = match read_lock_pid(&paths.lock_file) {
            Ok(pid) => (pid, None),
            Err(error) => {
                tracing::error!(%error, "the supervisor lock could not be read by the watchdog");
                (None, Some(error.to_string()))
            }
        };
        let running = select_live_supervisor_pid(
            record.as_ref().map(|record| record.pid),
            lock_pid,
            process_is_alive,
        );
        match running {
            Some(supervisor_pid) => {
                if heartbeat_is_stale(&paths, hung_threshold(&config)) {
                    match process_identity(supervisor_pid) {
                        ProcessIdentity::Phoenix => {
                            tracing::warn!(
                                pid = supervisor_pid,
                                "the supervisor is alive but stopped refreshing its heartbeat; restarting it"
                            );
                        }
                        _ => {
                            tracing::error!(
                                pid = supervisor_pid,
                                "the supervisor stopped refreshing its heartbeat but could not be identified; it was left alone"
                            );
                            return Ok(1);
                        }
                    }
                    let grace = match request_stop(&paths, Some(supervisor_pid)) {
                        Ok(()) => Duration::from_secs(
                            config
                                .service
                                .shutdown_grace_seconds
                                .max(5)
                                .saturating_add(10),
                        ),
                        Err(error) => {
                            tracing::warn!(
                                %error,
                                pid = supervisor_pid,
                                "the supervisor stop request could not be recorded; checking for exit before force kill"
                            );
                            Duration::ZERO
                        }
                    };
                    if !wait_for_exit(supervisor_pid, grace).await {
                        if !process_is_phoenix(supervisor_pid) {
                            tracing::info!(
                                pid = supervisor_pid,
                                "the hung supervisor exited before it had to be killed"
                            );
                        } else {
                            tracing::warn!(
                                pid = supervisor_pid,
                                "the supervisor did not stop within its grace period; killing it"
                            );
                            if let Err(error) =
                                phoenix_supervisor::process::force_kill_pid(supervisor_pid)
                            {
                                tracing::error!(
                                    %error,
                                    pid = supervisor_pid,
                                    "the hung supervisor could not be killed"
                                );
                                return Ok(1);
                            }
                            if !wait_for_exit(supervisor_pid, Duration::from_secs(10)).await {
                                tracing::error!(
                                    pid = supervisor_pid,
                                    "the hung supervisor is still running"
                                );
                                return Ok(1);
                            }
                        }
                    }
                    if let Err(error) = clear_heartbeat(&paths) {
                        tracing::warn!(%error, "the stale supervisor heartbeat could not be cleared before restart");
                    }
                    if let Err(error) = start_supervisor(&paths, hung_threshold(&config)).await {
                        tracing::error!(%error, "the supervisor could not be started");
                        return Ok(1);
                    }
                    tracing::info!("the supervisor is running after watchdog recovery");
                }
            }
            None => {
                if let Some(error) = lock_error {
                    tracing::error!(%error, "the watchdog cannot safely determine whether a supervisor is running");
                    return Ok(1);
                }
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
                    if let Err(error) = start_supervisor(&paths, hung_threshold(&config)).await {
                        tracing::error!(%error, "the supervisor could not be started");
                        return Ok(1);
                    }
                    tracing::info!("the supervisor is running");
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

fn crash_loop_cooldown(config: &Config) -> Duration {
    Duration::from_secs(config.service.restart_window_seconds.clamp(600, 3600))
}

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

// The supervisor publishes its first heartbeat before it starts the server.
// This bounds task-dispatch and process-start delay without waiting through
// the server's separate startup grace period.
const SUPERVISOR_STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const SUPERVISOR_SCHEDULED_START_TIMEOUT: Duration = Duration::from_secs(5);
const SUPERVISOR_STARTUP_POLL: Duration = Duration::from_millis(100);

async fn start_supervisor(paths: &ServicePaths, heartbeat_max_age: Duration) -> Result<()> {
    let previous_heartbeat = read_heartbeat_stamp(paths)?;
    if supervisor_startup_confirmed(paths, previous_heartbeat, heartbeat_max_age)? {
        return Ok(());
    }
    let scheduled = if cfg!(windows) {
        match run_tool("schtasks", &["/Run", "/TN", SUPERVISOR_TASK]) {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(%error, "the scheduled supervisor could not be started; trying a direct launch");
                false
            }
        }
    } else {
        false
    };
    let startup_deadline = std::time::Instant::now() + SUPERVISOR_STARTUP_TIMEOUT;
    if scheduled
        && wait_until_ready(
            SUPERVISOR_SCHEDULED_START_TIMEOUT,
            SUPERVISOR_STARTUP_POLL,
            || supervisor_startup_confirmed(paths, previous_heartbeat, heartbeat_max_age),
        )
        .await?
    {
        return Ok(());
    }
    if scheduled {
        tracing::warn!(
            timeout_seconds = SUPERVISOR_SCHEDULED_START_TIMEOUT.as_secs(),
            "the scheduler accepted the supervisor start but no ready process appeared; trying a direct launch"
        );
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
    .context("the supervisor launcher could not be started")?;

    let remaining = startup_deadline.saturating_duration_since(std::time::Instant::now());
    let ready = wait_until_ready(remaining, SUPERVISOR_STARTUP_POLL, || {
        supervisor_startup_confirmed(paths, previous_heartbeat, heartbeat_max_age)
    })
    .await?;
    if !ready {
        anyhow::bail!(
            "the supervisor did not publish a live process lock and fresh heartbeat within {} seconds",
            SUPERVISOR_STARTUP_TIMEOUT.as_secs()
        );
    }
    Ok(())
}

fn read_heartbeat_stamp(paths: &ServicePaths) -> Result<Option<i64>> {
    let raw = match std::fs::read_to_string(&paths.heartbeat_file) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| {
                format!(
                    "the supervisor heartbeat could not be read from {}",
                    paths.heartbeat_file.display()
                )
            });
        }
    };
    match raw.trim().parse::<i64>() {
        Ok(stamp) => Ok(Some(stamp)),
        Err(error) => {
            tracing::warn!(
                path = %paths.heartbeat_file.display(),
                %error,
                "the supervisor heartbeat had an invalid timestamp"
            );
            Ok(None)
        }
    }
}

fn supervisor_startup_confirmed(
    paths: &ServicePaths,
    after_heartbeat: Option<i64>,
    heartbeat_max_age: Duration,
) -> Result<bool> {
    let raw_pid = match std::fs::read_to_string(&paths.lock_file) {
        Ok(raw_pid) => raw_pid,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(error).with_context(|| {
                format!(
                    "the supervisor lock could not be read from {}",
                    paths.lock_file.display()
                )
            });
        }
    };
    let pid = match raw_pid.trim().parse::<u32>() {
        Ok(pid) => pid,
        Err(error) => {
            tracing::warn!(path = %paths.lock_file.display(), %error, "the supervisor lock has an invalid PID");
            return Ok(false);
        }
    };
    if !process_is_alive(pid) {
        return Ok(false);
    }
    if process_identity(pid) != ProcessIdentity::Phoenix {
        return Ok(false);
    }
    let Some(heartbeat_stamp) = read_heartbeat_stamp(paths)? else {
        return Ok(false);
    };
    let age_millis = chrono::Utc::now()
        .timestamp_millis()
        .saturating_sub(heartbeat_stamp);
    let Ok(age_millis) = u64::try_from(age_millis) else {
        return Ok(false);
    };
    if Duration::from_millis(age_millis) > heartbeat_max_age {
        return Ok(false);
    }
    Ok(after_heartbeat.is_none_or(|previous| heartbeat_stamp > previous) && process_is_alive(pid))
}

async fn wait_until_ready(
    timeout: Duration,
    poll_interval: Duration,
    mut ready: impl FnMut() -> Result<bool>,
) -> Result<bool> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if ready()? {
            return Ok(true);
        }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Ok(false);
        }
        tokio::time::sleep(remaining.min(poll_interval)).await;
    }
}

fn ensure_tray() -> Result<()> {
    if !cfg!(windows) {
        return Ok(());
    }
    if !crate::server::tray::autostart_installed() {
        return Ok(());
    }
    if crate::server::tray::stop_marker().is_file() {
        return Ok(());
    }
    if crate::server::tray::pid_alive() {
        return Ok(());
    }
    crate::server::tray::ensure_running()?;
    tracing::info!("the tray was not running and was restarted");
    Ok(())
}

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

async fn server_answering(config: &Config) -> bool {
    let Ok(probe) = health_probe(config) else {
        return false;
    };
    probe.probe().await.state != HealthState::Unreachable
}

fn health_probe(config: &Config) -> Result<HealthProbe> {
    let token = config
        .server
        .api_token
        .as_ref()
        .map(|token| token.expose().to_string());
    HealthProbe::new(
        &crate::config::server_base_url(config),
        Duration::from_secs(config.service.health_check_timeout_seconds.max(1)),
        token,
    )
    .map_err(|error| anyhow::anyhow!(error))
}

/// `Container` and `Manual` managers only print activation instructions: they
/// never start a process. Callers must not report "starting" for those hosts.
fn activation_starts_service(manager: ServiceManager) -> bool {
    !matches!(manager, ServiceManager::Container | ServiceManager::Manual)
}

/// Windows task activation creates an ONSTART/ONLOGON registration without
/// launching Phoenix. `--no-start` must still run that activation so the task
/// exists for the next boot or login.
fn registers_windows_autostart_without_start(manager: ServiceManager) -> bool {
    matches!(
        manager,
        ServiceManager::WindowsTaskScheduler | ServiceManager::WindowsOnStartTask
    )
}

fn activation_summary(manager: ServiceManager) -> &'static str {
    if activation_starts_service(manager) {
        "the service is registered and starting"
    } else {
        "the service is registered but this host does not start it automatically; follow the activation instructions printed above"
    }
}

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
        ServiceManager::WindowsTaskScheduler | ServiceManager::WindowsOnStartTask => {
            let command = registration
                .command
                .clone()
                .context("the task registration has no command")?;
            let onstart = registration.manager == ServiceManager::WindowsOnStartTask;
            if !onstart {
                eprintln!(
                    "warning: this user task starts only after an interactive logon; use --system for boot-time operation"
                );
            }
            let mut arguments = vec![
                "/Create",
                "/TN",
                SUPERVISOR_TASK,
                "/TR",
                command.as_str(),
                "/SC",
                if onstart { "ONSTART" } else { "ONLOGON" },
            ];
            if onstart {
                arguments.extend_from_slice(&["/RU", "SYSTEM", "/RL", "HIGHEST"]);
            } else {
                arguments.extend_from_slice(&["/RL", "LIMITED"]);
            }
            arguments.push("/F");
            run_tool("schtasks", &arguments)?;
            if start {
                if onstart {
                    // Starting a SYSTEM task from an unelevated shell can be
                    // refused; the task will still start at the next boot.
                    if let Err(error) = run_tool("schtasks", &["/Run", "/TN", SUPERVISOR_TASK]) {
                        eprintln!("warning: the boot task was registered but could not be started now: {error}");
                    }
                } else {
                    run_tool("schtasks", &["/Run", "/TN", SUPERVISOR_TASK])?;
                }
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

fn stop_registration(registration: &Registration) -> Result<()> {
    match registration.manager {
        ServiceManager::SystemdUser => run_tool("systemctl", &["--user", "stop", "phoenix"]),
        ServiceManager::SystemdSystem => run_tool("systemctl", &["stop", "phoenix"]),
        ServiceManager::Launchd => run_tool("launchctl", &["stop", "com.phoenix.agent"]),
        ServiceManager::WindowsTaskScheduler | ServiceManager::WindowsOnStartTask => {
            run_tool("schtasks", &["/End", "/TN", SUPERVISOR_TASK])
        }
        ServiceManager::Container | ServiceManager::Manual => Ok(()),
    }
}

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
        ServiceManager::WindowsTaskScheduler | ServiceManager::WindowsOnStartTask => {
            let _ = run_tool("schtasks", &["/End", "/TN", SUPERVISOR_TASK]);
        }
        ServiceManager::Container | ServiceManager::Manual => {}
    }
}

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

#[derive(Clone)]
pub struct TeeWriter {
    /// SL-02: the supervisor log goes through a size-gated rotating writer so
    /// it cannot grow without bound across months of unattended operation.
    file: Option<std::sync::Arc<parking_lot::Mutex<phoenix_supervisor::logs::RotatingWriter>>>,
}

impl TeeWriter {
    pub fn with_file(path: &std::path::Path) -> Self {
        let (max_bytes, max_files) = Config::load()
            .map(|config| (config.service.log_max_bytes, config.service.log_max_files))
            .unwrap_or_else(|_| {
                let defaults = phoenix_config::ServiceConfig::default();
                (defaults.log_max_bytes, defaults.log_max_files)
            });
        let log =
            phoenix_supervisor::logs::RotatingLog::new(path.to_path_buf(), max_bytes, max_files);
        let file = match phoenix_supervisor::logs::RotatingWriter::open(log) {
            Ok(writer) => Some(std::sync::Arc::new(parking_lot::Mutex::new(writer))),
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

    fn health_report(state: HealthState) -> HealthReport {
        HealthReport {
            state,
            checked_at: chrono::Utc::now(),
            latency_ms: 1,
            status_code: None,
            route: "/api/ready".to_string(),
            detail: String::new(),
        }
    }

    #[tokio::test]
    async fn supervisor_startup_wait_requires_readiness_and_stops_at_deadline(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut observations = 0;
        let ready = wait_until_ready(Duration::from_secs(1), Duration::from_millis(1), || {
            observations += 1;
            Ok(observations == 3)
        })
        .await?;
        assert!(ready);
        assert_eq!(observations, 3);
        let ready =
            wait_until_ready(Duration::ZERO, Duration::from_millis(1), || Ok(false)).await?;
        assert!(
            !ready,
            "a launcher must not be considered ready without a readiness signal"
        );
        Ok(())
    }

    #[tokio::test]
    async fn an_acknowledged_schedule_without_readiness_can_retry_directly(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let scheduled_ready =
            wait_until_ready(Duration::ZERO, SUPERVISOR_STARTUP_POLL, || Ok(false)).await?;
        assert!(!scheduled_ready);

        let mut direct_observations = 0;
        let direct_ready =
            wait_until_ready(Duration::from_secs(1), SUPERVISOR_STARTUP_POLL, || {
                direct_observations += 1;
                Ok(direct_observations == 1)
            })
            .await?;
        assert!(direct_ready);
        assert_eq!(direct_observations, 1);
        Ok(())
    }

    #[test]
    fn startup_readiness_rejects_a_heartbeat_at_its_baseline() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let paths = ServicePaths::new(directory.path().to_path_buf());
        paths.ensure_directories()?;
        let pid = std::process::id();
        std::fs::write(&paths.lock_file, format!("{pid}\n"))?;
        let previous = chrono::Utc::now().timestamp_millis();
        std::fs::write(&paths.heartbeat_file, format!("{previous}\n"))?;

        assert!(!supervisor_startup_confirmed(
            &paths,
            Some(previous),
            Duration::from_secs(30)
        )?);
        assert!(supervisor_startup_confirmed(
            &paths,
            Some(previous.saturating_sub(1)),
            Duration::from_secs(30)
        )?);
        Ok(())
    }

    #[test]
    fn a_running_service_with_an_unhealthy_api_fails_status() {
        assert_eq!(
            status_exit_code(
                &ServiceState::Running,
                false,
                Some(&health_report(HealthState::Healthy))
            ),
            0
        );
        for state in [
            HealthState::Starting,
            HealthState::Degraded,
            HealthState::Unreachable,
        ] {
            assert_eq!(
                status_exit_code(&ServiceState::Running, false, Some(&health_report(state))),
                1,
                "{state:?} must not exit 0 while the process runs"
            );
        }
        assert_eq!(
            status_exit_code(
                &ServiceState::Running,
                true,
                Some(&health_report(HealthState::Healthy))
            ),
            1,
            "a hung supervisor still fails"
        );
    }

    #[test]
    fn a_stopped_service_is_not_failed_by_an_unreachable_health_probe() {
        assert_eq!(
            status_exit_code(
                &ServiceState::Stopped,
                false,
                Some(&health_report(HealthState::Unreachable))
            ),
            0
        );
        assert_eq!(status_exit_code(&ServiceState::Registered, false, None), 0);
        assert_eq!(status_exit_code(&ServiceState::Unknown, false, None), 1);
        assert_eq!(status_exit_code(&ServiceState::CrashLooped, false, None), 1);
    }

    #[test]
    fn system_scope_uses_shared_state_home_but_explicit_home_wins() {
        let user_home = PathBuf::from("operator-home");
        let system_home = PathBuf::from("shared-system-home");
        assert_eq!(
            service_state_home(
                user_home.clone(),
                false,
                ServiceScope::System,
                Some(system_home.clone()),
            ),
            system_home
        );
        assert_eq!(
            service_state_home(
                user_home.clone(),
                true,
                ServiceScope::System,
                Some(PathBuf::from("ignored")),
            ),
            user_home
        );
        assert_eq!(
            service_state_home(
                user_home.clone(),
                false,
                ServiceScope::User,
                Some(system_home)
            ),
            user_home
        );
    }

    #[test]
    fn stopping_falls_back_to_the_live_lock_owner_when_the_pid_record_is_stale() {
        assert_eq!(
            select_live_supervisor_pid(Some(10), Some(20), |pid| pid == 20),
            Some(20)
        );
    }

    #[test]
    fn stopping_prefers_the_live_lock_owner_over_a_stale_pid_record() {
        assert_eq!(
            select_live_supervisor_pid(Some(10), Some(20), |pid| pid == 10 || pid == 20),
            Some(20)
        );
    }

    #[test]
    fn start_preserves_the_installed_binary_for_a_live_lock_or_server_child(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("new-phoenix.exe");
        let target = directory.path().join("phoenix.exe");
        std::fs::write(&source, "new")?;
        std::fs::write(&target, "running")?;
        let record = PidRecord {
            pid: 10,
            started_at: chrono::Utc::now(),
            version: "test".to_string(),
            server_pid: Some(30),
        };

        assert!(service_process_running(Some(&record), Some(20), |pid| pid == 20));
        assert!(service_process_running(Some(&record), None, |pid| pid == 30));
        let program = program_for_start(&source, &target, true)?;

        assert_eq!(program, target);
        assert_eq!(std::fs::read_to_string(&program)?, "running");
        Ok(())
    }

    #[test]
    fn stopping_does_not_target_a_stale_record_or_lock_owner() {
        assert_eq!(
            select_live_supervisor_pid(Some(10), Some(20), |_| false),
            None
        );
    }

    #[test]
    fn stopping_checks_the_recorded_server_child_before_reporting_success() {
        let record = PidRecord {
            pid: 10,
            started_at: chrono::Utc::now(),
            version: "test".to_string(),
            server_pid: Some(20),
        };
        assert_eq!(
            live_server_pid(Some(&record), |pid| pid == 20),
            Some(20),
            "a live child must prevent a successful stop result"
        );
        assert_eq!(live_server_pid(Some(&record), |_| false), None);
        assert_eq!(live_server_pid(None, |_| true), None);
    }

    #[test]
    fn stop_confirmation_rejects_a_live_child_and_damaged_state(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let paths = ServicePaths::new(directory.path().to_path_buf());
        paths.ensure_directories()?;
        let record = PidRecord {
            pid: u32::MAX,
            started_at: chrono::Utc::now(),
            version: "test".to_string(),
            server_pid: Some(std::process::id()),
        };
        record.save(&paths.pid_file)?;
        assert!(ensure_server_stopped(&paths).is_err());

        std::fs::write(&paths.pid_file, "damaged")?;
        assert!(ensure_server_stopped(&paths).is_err());
        Ok(())
    }

    #[test]
    fn stopping_reads_and_validates_the_lock_owner() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let lock_path = directory.path().join("supervisor.lock");
        assert_eq!(read_lock_pid(&lock_path)?, None);
        std::fs::write(&lock_path, "2468\n")?;
        assert_eq!(read_lock_pid(&lock_path)?, Some(2468));
        std::fs::write(&lock_path, "\n")?;
        assert!(read_lock_pid(&lock_path).is_err());
        std::fs::write(&lock_path, "not-a-pid")?;
        assert!(read_lock_pid(&lock_path).is_err());
        std::fs::write(&lock_path, "0")?;
        assert!(read_lock_pid(&lock_path).is_err());
        Ok(())
    }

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

    #[test]
    fn installing_keeps_the_canonical_path_and_the_previous_binary(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin)?;
        let target = bin.join("phoenix");
        let source = dir.path().join("source");
        std::fs::write(&target, "old")?;
        std::fs::write(&source, "new")?;
        let extra = bin.join("phoenix_alt");
        std::fs::write(&extra, "unrelated")?;

        let installed = install_binary(&source, &target)?;
        assert_eq!(
            installed.as_path(),
            target.as_path(),
            "tasks must keep pointing at one path"
        );
        assert_eq!(std::fs::read_to_string(&target)?, "new");
        assert_eq!(
            std::fs::read_to_string(bin.join(format!(
                "phoenix.previous{}",
                if cfg!(windows) { ".exe" } else { "" }
            )))?,
            "old"
        );
        assert!(extra.is_file(), "unrelated phoenix files must be preserved");
        let entries = std::fs::read_dir(&bin)?.collect::<Result<Vec<_>, _>>()?;
        assert!(
            entries
                .iter()
                .all(|entry| !entry.file_name().to_string_lossy().starts_with("phoenix-")),
            "the staged copy was renamed, not left behind"
        );
        Ok(())
    }

    #[test]
    fn start_does_not_replace_a_binary_used_by_a_running_service() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let source = dir.path().join("new-phoenix.exe");
        let target = dir.path().join("phoenix.exe");
        std::fs::write(&source, "new").expect("source binary");
        std::fs::write(&target, "running").expect("installed binary");

        let selected = program_for_start(&source, &target, true).expect("select binary");

        assert_eq!(selected, target);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "running");
        assert!(!dir.path().join("phoenix.previous.exe").exists());
    }

    #[test]
    fn start_refreshes_the_installed_binary_after_the_service_stops() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let source = dir.path().join("new-phoenix.exe");
        let target = dir.path().join("phoenix.exe");
        std::fs::write(&source, "new").expect("source binary");
        std::fs::write(&target, "old").expect("installed binary");

        let selected = program_for_start(&source, &target, false).expect("install binary");

        assert_eq!(selected, target);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("phoenix.previous.exe")).unwrap(),
            "old"
        );
    }

    #[test]
    fn tail_lines_reads_a_bounded_tail() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("supervisor.log");
        std::fs::write(&path, "a\nb\nc\nd\ne\n").expect("write");
        assert_eq!(tail_lines(&path, 2).expect("tail"), vec!["d", "e"]);
        assert!(tail_lines(&path, 0).expect("zero tail").is_empty());
    }

    #[test]
    fn the_installed_scope_is_the_one_loaded_back() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let paths = ServicePaths::new(dir.path().to_path_buf());
        paths.ensure_directories().expect("directories");
        // SL-07: the config default is now system scope; the persisted marker
        // must still win over it (a per-user install stays per-user).
        let mut config = Config::default();
        config.service.scope = ServiceScope::User;
        assert_eq!(persisted_system(&config, &paths), false);
        save_scope(&paths, ServiceScope::System).expect("save");
        assert_eq!(persisted_system(&config, &paths), true);
    }

    #[test]
    fn tray_installs_keep_user_scope_unless_system_is_explicit() {
        assert!(!effective_install_system(false, true, ServiceScope::System));
        assert!(effective_install_system(true, true, ServiceScope::System));
        assert!(effective_install_system(false, false, ServiceScope::System));
        assert!(!effective_install_system(false, false, ServiceScope::User));
    }

    #[test]
    fn the_service_force_override_is_explicit() {
        assert!(!force_requested(None));
        assert!(!force_requested(Some("off")));
        assert!(!force_requested(Some("")));
        for value in ["1", "true", "TRUE", " yes ", "on"] {
            assert!(force_requested(Some(value)), "{value} must be an override");
        }
    }

    #[test]
    fn validation_explains_a_disabled_service_and_the_override(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut config = Config::default();
        config.service.enabled = false;
        let explanation = config
            .service
            .lifecycle_explanation()
            .ok_or("the disabled gate must be explained")?;
        assert!(explanation.contains("service.autostart=false"));
        assert!(explanation.contains("PHOENIX_SERVICE_FORCE=1"));
        assert!(config.service.validate().is_empty());
        Ok(())
    }

    #[test]
    fn manual_managers_do_not_report_a_service_as_starting() {
        for manager in [
            ServiceManager::SystemdUser,
            ServiceManager::SystemdSystem,
            ServiceManager::Launchd,
            ServiceManager::WindowsTaskScheduler,
            ServiceManager::WindowsOnStartTask,
        ] {
            assert!(activation_starts_service(manager), "{manager:?}");
            assert_eq!(
                activation_summary(manager),
                "the service is registered and starting"
            );
        }
        for manager in [ServiceManager::Container, ServiceManager::Manual] {
            assert!(!activation_starts_service(manager), "{manager:?}");
            assert!(
                activation_summary(manager).contains("does not start it automatically"),
                "{manager:?}"
            );
        }
    }

    #[test]
    fn no_start_still_activates_windows_autostart_registration() {
        assert!(registers_windows_autostart_without_start(
            ServiceManager::WindowsTaskScheduler
        ));
        assert!(registers_windows_autostart_without_start(
            ServiceManager::WindowsOnStartTask
        ));
        assert!(!registers_windows_autostart_without_start(
            ServiceManager::SystemdSystem
        ));
        assert!(!registers_windows_autostart_without_start(
            ServiceManager::Launchd
        ));
    }
}
