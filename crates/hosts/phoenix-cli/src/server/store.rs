use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use phoenix_config::Config;

use crate::server::service::service_paths;

pub(crate) const STORE_TASK: &str = "com.phoenix.store";

const SERVER_PASSWORD_VARIABLE: &str = "SURREAL_PASS";
const STORE_DATA_DIR_NAME: &str = "surreal-data";

/// How many SurrealDB runs the launcher allows before it exits non-zero.
/// The cap keeps a permanently broken store surfacing as a failed task
/// instead of an endless loop, so the watchdog and the supervisor's
/// crash-loop policy stay in charge of the terminal failure.
const STORE_RESTART_ATTEMPTS: u32 = 5;

/// Seconds the launcher waits between restarts. `ping -n <n + 1> 127.0.0.1`
/// is the console-safe sleep: unlike `timeout`, it does not need a console,
/// so it also works when the task runs without one.
const STORE_RESTART_DELAY_SECONDS: u32 = 2;

/// How long a store health probe waits for each HTTP request before treating
/// the store as unhealthy.
const STORE_HEALTH_PROBE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
enum PasswordSource {
    Environment(String),
    File(String),
    Literal(String),
}

#[derive(Debug, Clone)]
pub(crate) struct StoreServer {
    program: PathBuf,
    args: Vec<String>,
    password: Option<PasswordSource>,
    health_url: String,
    version_url: String,
    /// The server release this build's SDK and schema are tested against.
    /// `/health` alone cannot tell the pinned server from any other one
    /// listening on the same port.
    expected_version: String,
    startup_timeout: Duration,
    check_interval: Duration,
    seed_import: Option<PathBuf>,
    launcher: PathBuf,
    /// Handoff marker for the supervisor's orphan reaper. The sidecar writes
    /// its PID here on spawn and removes it on graceful shutdown (SL-12).
    pid_marker: PathBuf,
}

/// Resolved fields for a supervised store server, however they were chosen.
struct StoreParts {
    program: PathBuf,
    path: PathBuf,
    bind: String,
    username: String,
    password: String,
    seed_import: Option<PathBuf>,
}

impl StoreServer {
    pub(crate) fn from_config(config: &Config, base: &Path) -> Result<Option<Self>> {
        let store = &config.service.store;
        match store.enabled {
            // Explicit opt-out: never supervise a store.
            Some(false) => Ok(None),
            // Explicit opt-in: values come from `[service.store]`, with centralized fallbacks.
            // Program/bind may be derived (pinned version / loopback endpoint) to avoid duplication.
            Some(true) => {
                let configured_program = store.program.trim();
                let program = if configured_program.is_empty() {
                    crate::server::surreal_sidecar::find_surreal_executable(
                        phoenix_config::versions::surrealdb_version(),
                    )
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "service.store is enabled but no store program was configured and no pinned SurrealDB {} binary was found",
                            phoenix_config::versions::surrealdb_version()
                        )
                    })?
                } else {
                    resolve_versioned_store_program(PathBuf::from(
                        phoenix_security::expand_env_placeholders(configured_program),
                    ))?
                };
                let env_endpoint = std::env::var("PHOENIX_SURREAL_ENDPOINT")
                    .ok()
                    .filter(|value| !value.trim().is_empty());
                let bind = if store.bind.trim().is_empty() {
                    effective_endpoint(config, env_endpoint.as_deref())
                        .as_deref()
                        .and_then(loopback_bind)
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "service.store is enabled but bind is empty and no loopback database.surreal.endpoint was available to derive it"
                            )
                        })?
                } else {
                    store.bind.trim().to_string()
                };
                let username = if !store.username.trim().is_empty() {
                    store.username.trim().to_string()
                } else {
                    config.database.surreal.username.clone().unwrap_or_default()
                };
                let password = if !store.password.trim().is_empty() {
                    store.password.trim().to_string()
                } else {
                    config.database.surreal.password.clone().unwrap_or_default()
                };
                let paths = service_paths(config);
                let configured_path =
                    (!store.path.trim().is_empty()).then(|| resolve_path(store.path.trim(), base));
                let path = managed_data_path(configured_path, &paths.home, appdata_dir().as_deref())
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "service.store is enabled but no store path was configured and no existing managed SurrealDB data directory was found"
                        )
                    })?;
                Ok(Some(Self::build(
                    config,
                    StoreParts {
                        program,
                        path,
                        bind,
                        username,
                        password,
                        seed_import: resolve_seed_import(
                            seed_env_override(),
                            base,
                            current_exe_dir().as_deref(),
                        ),
                    },
                )))
            }
            // No `[service.store]` opt-in or opt-out (P0): when the
            // configured endpoint is loopback ws://, supervise the managed
            // external store by default so a dead SurrealDB is restarted by
            // its scheduled task instead of taking the service down with it.
            None => {
                let paths = service_paths(config);
                let discovered = if store.program.trim().is_empty() {
                    crate::server::surreal_sidecar::find_surreal_executable(
                        phoenix_config::versions::surrealdb_version(),
                    )
                } else {
                    None
                };
                let env_endpoint = std::env::var("PHOENIX_SURREAL_ENDPOINT")
                    .ok()
                    .filter(|value| !value.trim().is_empty());
                match managed_parts(
                    config,
                    base,
                    &paths.home,
                    appdata_dir().as_deref(),
                    env_endpoint.as_deref(),
                    discovered,
                )? {
                    Some(mut parts) => {
                        parts.seed_import = resolve_seed_import(
                            seed_env_override(),
                            base,
                            current_exe_dir().as_deref(),
                        );
                        Ok(Some(Self::build(config, parts)))
                    }
                    None => {
                        if let Some(endpoint) = effective_endpoint(config, env_endpoint.as_deref())
                        {
                            if loopback_bind(&endpoint).is_some() {
                                tracing::warn!(
                                    %endpoint,
                                    "loopback SurrealDB endpoint but no managed store program was found; the store will not be supervised"
                                );
                            }
                        }
                        Ok(None)
                    }
                }
            }
        }
    }

    fn build(config: &Config, parts: StoreParts) -> Self {
        // The pinned component binary takes bare `start`; the older shim
        // nests it under `db` (see surreal_sidecar::command_prefix).
        let mut args: Vec<String> = crate::server::surreal_sidecar::command_prefix(&parts.program)
            .iter()
            .map(|part| (*part).to_string())
            .collect();
        args.push("start".to_string());
        args.extend([
            "--log".to_string(),
            "warn".to_string(),
            "--bind".to_string(),
            parts.bind.clone(),
        ]);
        if !parts.username.trim().is_empty() {
            args.push("--user".to_string());
            args.push(parts.username.trim().to_string());
        }
        let password = password_source(parts.password.trim());
        if password.is_none() {
            args.push("--unauthenticated".to_string());
        }
        args.push(format!("surrealkv://{}", parts.path.display()));
        let paths = service_paths(config);
        Self {
            program: parts.program,
            args,
            password,
            health_url: format!("http://{}/health", parts.bind),
            version_url: format!("http://{}/version", parts.bind),
            expected_version: phoenix_config::versions::surrealdb_version().to_string(),
            startup_timeout: Duration::from_secs(config.service.store.startup_seconds),
            check_interval: Duration::from_secs(config.service.store.check_interval_seconds),
            seed_import: parts.seed_import,
            launcher: paths.service_dir.join(format!("{STORE_TASK}.cmd")),
            pid_marker: paths.service_dir.join(phoenix_supervisor::SIDECAR_PID_FILE),
        }
    }
    pub(crate) async fn is_healthy(&self) -> bool {
        let Ok(client) = reqwest::Client::builder()
            .timeout(STORE_HEALTH_PROBE_TIMEOUT)
            .build()
        else {
            return false;
        };
        let health = client
            .get(&self.health_url)
            .send()
            .await
            .map(|response| response.status().is_success())
            .unwrap_or(false);
        if !health {
            return false;
        }
        // Any SurrealDB answers /health. Accept only the pinned release: the
        // scheduled task must not report a foreign server (or a stale one from
        // another install) as the managed store.
        let Ok(response) = client.get(&self.version_url).send().await else {
            return false;
        };
        if !response.status().is_success() {
            return false;
        }
        let Ok(reported) = response.text().await else {
            return false;
        };
        version_matches(&self.expected_version, &reported)
    }

    pub(crate) fn task_action(&self) -> String {
        format!("cmd /d /c \"{}\"", self.launcher.display())
    }

    pub(crate) fn write_launcher(&self) -> Result<()> {
        let log_dir = self
            .launcher
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        std::fs::create_dir_all(&log_dir).with_context(|| {
            format!(
                "the datastore launcher directory {} could not be created",
                log_dir.display()
            )
        })?;
        prune_store_logs(&log_dir, 14);
        let log_name = dated_store_log_name(chrono::Local::now().naive_local());
        let log_path = log_dir.join(&log_name);
        let seed_log_path = log_dir.join(seed_store_log_name(&log_name));
        let mut script = String::from("@echo off\r\n");
        match &self.password {
            Some(PasswordSource::Environment(name)) => {
                let name = name.trim().replace('%', "%%");
                script.push_str(&format!("set \"{SERVER_PASSWORD_VARIABLE}=%{name}%\"\r\n"));
            }
            Some(PasswordSource::File(path)) => {
                script.push_str(&format!(
                    "for /f \"usebackq delims=\" %%p in (\"{}\") do set \"{SERVER_PASSWORD_VARIABLE}=%%p\"\r\n",
                    path
                ));
            }
            Some(PasswordSource::Literal(value)) => {
                script.push_str(&format!("set \"{SERVER_PASSWORD_VARIABLE}={value}\"\r\n"));
            }
            None => {}
        }
        if cfg!(windows) {
            if let Some(seed) = &self.seed_import {
                script.push_str(&format!(
                    "start \"\" /B powershell -NoProfile -ExecutionPolicy Bypass -File \"{}\" >>\"{}\" 2>&1\r\n",
                    seed.display(),
                    seed_log_path.display()
                ));
            }
        }
        // Keep the store alive between watchdog ticks: the launcher restarts
        // SurrealDB in place instead of exiting and waiting up to a minute for
        // the scheduled task to run again. The seed line above stays outside
        // the loop because it must run once per launcher start.
        script.push_str(":store_restart\r\n");
        script.push_str("set /a store_attempts+=1\r\n");
        script.push_str(&format!("\"{}\"", self.program.display()));
        for argument in &self.args {
            script.push(' ');
            if argument.contains(' ') && !argument.starts_with('"') {
                script.push_str(&format!("\"{argument}\""));
            } else {
                script.push_str(argument);
            }
        }
        script.push_str(&format!(" >>\"{}\" 2>&1\r\n", log_path.display()));
        script.push_str(&format!(
            "if %store_attempts% geq {STORE_RESTART_ATTEMPTS} exit /b 1\r\n"
        ));
        script.push_str(&format!(
            "ping -n {} 127.0.0.1 >nul\r\n",
            STORE_RESTART_DELAY_SECONDS + 1
        ));
        script.push_str("goto store_restart\r\n");
        std::fs::write(&self.launcher, script).with_context(|| {
            format!(
                "the datastore launcher could not be written to {}",
                self.launcher.display()
            )
        })?;
        Ok(())
    }

    pub(crate) fn register_task(&self, boot: bool) -> Result<()> {
        if !cfg!(windows) {
            return Ok(());
        }
        self.write_launcher()?;
        let arguments = task_registration_args(&self.task_action(), boot);
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        crate::server::service::run_tool("schtasks", &arguments)?;
        crate::server::service::apply_durable_task_settings(STORE_TASK).with_context(|| {
            format!(
                "the {STORE_TASK} task was registered, but its settings could not be made durable"
            )
        })
    }

    /// Drop a marker left by a sidecar that was killed before its `Drop` ran.
    /// Never touch a marker whose PID still belongs to a live Phoenix process.
    fn clear_stale_sidecar_marker(&self) {
        let Ok(raw) = std::fs::read_to_string(&self.pid_marker) else {
            return;
        };
        let Ok(pid) = raw.trim().parse::<u32>() else {
            let _ = std::fs::remove_file(&self.pid_marker);
            return;
        };
        use phoenix_supervisor::state::ProcessIdentity;
        if matches!(
            phoenix_supervisor::state::process_identity(pid),
            ProcessIdentity::Gone | ProcessIdentity::Other
        ) {
            let _ = std::fs::remove_file(&self.pid_marker);
        }
    }

    pub(crate) async fn ensure_running(&self) -> Result<bool> {
        if !cfg!(windows) {
            return Ok(false);
        }
        if self.is_healthy().await {
            return Ok(true);
        }
        self.clear_stale_sidecar_marker();
        self.write_launcher()?;
        crate::server::service::run_tool("schtasks", &["/Run", "/TN", STORE_TASK])?;
        let deadline = tokio::time::Instant::now() + self.startup_timeout;
        loop {
            if self.is_healthy().await {
                return Ok(false);
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                anyhow::bail!(
                    "SurrealDB {} did not become healthy at {} within {} seconds",
                    self.expected_version,
                    self.health_url,
                    self.startup_timeout.as_secs()
                );
            }
            tokio::time::sleep(self.check_interval.min(deadline - now)).await;
        }
    }

    pub(crate) fn remove_task(&self) -> Result<()> {
        if cfg!(windows) {
            let _ =
                crate::server::service::run_tool("schtasks", &["/Delete", "/TN", STORE_TASK, "/F"]);
        }
        self.clear_stale_sidecar_marker();
        let _ = std::fs::remove_file(&self.launcher);
        Ok(())
    }
}

/// The `schtasks /Create` arguments for the datastore task. A boot-scope
/// service registers its store at boot under the same SYSTEM/HIGHEST
/// principal as the supervisor (mirroring `install_watchdog`); a per-user
/// service keeps the interactive logon trigger with limited rights.
fn task_registration_args(action: &str, boot: bool) -> Vec<String> {
    let mut arguments: Vec<String> = vec![
        "/Create".to_string(),
        "/TN".to_string(),
        STORE_TASK.to_string(),
        "/TR".to_string(),
        action.to_string(),
        "/SC".to_string(),
        if boot { "ONSTART" } else { "ONLOGON" }.to_string(),
    ];
    if boot {
        arguments.extend(["/RU", "SYSTEM", "/RL", "HIGHEST"].map(str::to_string));
    } else {
        arguments.extend(["/RL", "LIMITED"].map(str::to_string));
    }
    arguments.push("/F".to_string());
    arguments
}

/// `/version` answers `surrealdb-<version>` (or `<version> for windows on x86_64`):
/// compare the dotted version token exactly, so `1.2.10` never satisfies a
/// `1.2.3` pin and a foreign release is never accepted.
fn version_matches(expected: &str, reported: &str) -> bool {
    !expected.is_empty()
        && reported
            .split(|character: char| !(character.is_ascii_digit() || character == '.'))
            .any(|token| token.trim_matches('.') == expected)
}

/// Compatibility shim: classifies through the shared canonical reference
/// parser, preserving the original PasswordSource variants and values.
fn password_source(password: &str) -> Option<PasswordSource> {
    if password.is_empty() {
        return None;
    }
    match phoenix_security::classify_reference(password) {
        phoenix_security::SecretReference::Environment(name) => {
            Some(PasswordSource::Environment(name))
        }
        phoenix_security::SecretReference::File(path) => Some(PasswordSource::File(path)),
        phoenix_security::SecretReference::Literal(_) => {
            Some(PasswordSource::Literal(password.to_string()))
        }
    }
}

/// If `program` is a versioned SurrealDB component binary
/// (`.../components/db/<version>/surreal-db.exe`) whose version differs from the pinned runtime
/// version, prefer the installed pinned binary. The pinned version (`config/versions.json`) is the
/// single source of truth; a stale versioned path in config must not pin the service to an old
/// server (health checks already reject non-pinned versions, which would otherwise loop forever).
/// Non-component/custom paths are returned unchanged.
fn resolve_versioned_store_program(program: PathBuf) -> Result<PathBuf> {
    let pinned = phoenix_config::versions::surrealdb_version();
    let Some(file_name) = program.file_name().and_then(|name| name.to_str()) else {
        return Ok(program);
    };
    if !file_name.eq_ignore_ascii_case("surreal-db.exe")
        && !file_name.eq_ignore_ascii_case("surreal-db")
    {
        return Ok(program);
    }
    let Some(version_dir) = program.parent() else {
        return Ok(program);
    };
    let Some(version_name) = version_dir.file_name().and_then(|name| name.to_str()) else {
        return Ok(program);
    };
    let Some(db_dir) = version_dir.parent() else {
        return Ok(program);
    };
    let is_component_layout = db_dir
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("db"))
        && db_dir
            .parent()
            .and_then(|name| name.file_name())
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("components"));
    if !is_component_layout {
        return Ok(program);
    }
    if version_name == pinned {
        return Ok(program);
    }
    let pinned_program = db_dir.join(pinned).join(file_name);
    if pinned_program.is_file() {
        tracing::warn!(
            configured = %program.display(),
            pinned,
            resolved = %pinned_program.display(),
            "configured SurrealDB component version differs from pinned version; using pinned installed binary"
        );
        return Ok(pinned_program);
    }
    anyhow::bail!(
        "configured SurrealDB component {} uses version {version_name}, but this Phoenix build pins {pinned} and the pinned binary {} was not found; install the pinned SurrealDB version or update the store program path",
        program.display(),
        pinned_program.display()
    );
}

fn resolve_path(path: &str, base: &Path) -> PathBuf {
    let candidate = PathBuf::from(path);
    if candidate.is_absolute() {
        return candidate;
    }
    base.join(candidate)
}

/// The effective SurrealDB endpoint: the `PHOENIX_SURREAL_ENDPOINT`
/// override handed in by the caller wins (the canonical
/// `apply_env_overrides` precedence in phoenix-surreal-engine), then
/// `database.surreal.endpoint`. Loaded configs already fold the env
/// override into the field, so the two agree on the live path.
fn effective_endpoint(config: &Config, env_endpoint: Option<&str>) -> Option<String> {
    env_endpoint
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string)
        .or_else(|| {
            config
                .database
                .surreal
                .endpoint
                .clone()
                .filter(|value| !value.trim().is_empty())
        })
}

/// The bind authority (`host:port`) for a loopback ws/wss endpoint, or
/// `None` for any non-loopback (or unparseable) endpoint. A missing port
/// defaults to SurrealDB's 8000.
fn loopback_bind(endpoint: &str) -> Option<String> {
    let (_, authority) = endpoint.trim().split_once("://")?;
    let authority = authority.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, rest) = rest.split_once(']')?;
        let port = rest.strip_prefix(':').and_then(|p| p.parse::<u16>().ok());
        (format!("[{host}]"), port)
    } else {
        match authority.split_once(':') {
            Some((host, port)) => (host.to_string(), port.parse::<u16>().ok()),
            None => (authority.to_string(), None),
        }
    };
    let host_lower = host.to_ascii_lowercase();
    let bare = host_lower
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(host_lower.as_str());
    let is_loopback = bare == "localhost"
        || bare.ends_with(".localhost")
        || bare
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if !is_loopback {
        return None;
    }
    Some(format!(
        "{host}:{}",
        port.unwrap_or(phoenix_config::ports::surreal_port())
    ))
}

fn appdata_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from)
}

/// Data directory for the managed-default store (P0 split-brain guard), in
/// resolution order: (1) an explicitly configured `store.path` that exists,
/// (2) the per-user `%APPDATA%\phoenix\surreal-data` that exists, then the
/// state home's `surreal-data` (the `service_paths` derivation) that
/// exists. Returns `None` when no existing directory resolves: the managed
/// default never invents a fresh empty store beside the real one â€” only an
/// explicit `enabled=true` may point SurrealDB at a not-yet-existing path.
fn managed_data_path(
    configured: Option<PathBuf>,
    home: &Path,
    appdata: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(existing) = configured.filter(|candidate| candidate.is_dir()) {
        return Some(existing);
    }
    if let Some(existing) = appdata
        .map(|base| base.join("phoenix").join(STORE_DATA_DIR_NAME))
        .filter(|candidate| candidate.is_dir())
    {
        return Some(existing);
    }
    let home_data = home.join(STORE_DATA_DIR_NAME);
    home_data.is_dir().then_some(home_data)
}

/// Resolve the managed-default store parts (P0). An explicit
/// `[service.store]` program wins, bind comes from the loopback endpoint,
/// credentials come from `[service.store]` or else `database.surreal`, and
/// the data directory must already exist (see `managed_data_path`).
/// Returns `None` unless the effective endpoint is loopback, a program is
/// available, and an existing data directory resolves.
fn managed_parts(
    config: &Config,
    base: &Path,
    home: &Path,
    appdata: Option<&Path>,
    env_endpoint: Option<&str>,
    discovered_program: Option<PathBuf>,
) -> Result<Option<StoreParts>> {
    let store = &config.service.store;
    let Some(endpoint) = effective_endpoint(config, env_endpoint) else {
        return Ok(None);
    };
    let Some(bind) = loopback_bind(&endpoint) else {
        return Ok(None);
    };
    let program = if !store.program.trim().is_empty() {
        resolve_versioned_store_program(PathBuf::from(phoenix_security::expand_env_placeholders(
            store.program.trim(),
        )))?
    } else {
        let Some(discovered_program) = discovered_program else {
            return Ok(None);
        };
        discovered_program
    };
    let configured_path =
        (!store.path.trim().is_empty()).then(|| resolve_path(store.path.trim(), base));
    let Some(path) = managed_data_path(configured_path, home, appdata) else {
        return Ok(None);
    };
    let username = if !store.username.trim().is_empty() {
        store.username.trim().to_string()
    } else {
        config.database.surreal.username.clone().unwrap_or_default()
    };
    let password = if !store.password.trim().is_empty() {
        store.password.trim().to_string()
    } else {
        config.database.surreal.password.clone().unwrap_or_default()
    };
    Ok(Some(StoreParts {
        program,
        path,
        bind,
        username,
        password,
        seed_import: None,
    }))
}

fn seed_env_override() -> Option<PathBuf> {
    std::env::var_os("PHOENIX_SEED_IMPORT").map(PathBuf::from)
}

fn current_exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
}

/// Generation-time seed-import resolution for the launcher: the first
/// existing candidate wins â€” the `PHOENIX_SEED_IMPORT` override, then
/// `seed/import.ps1` under the configuration directory, then under up to
/// five ancestors of the executable directory. The seed script health-waits
/// for the store itself; the launcher only launches it.
fn resolve_seed_import(
    env_override: Option<PathBuf>,
    base: &Path,
    exe_dir: Option<&Path>,
) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(override_path) = env_override {
        candidates.push(override_path);
    }
    candidates.push(base.join("seed").join("import.ps1"));
    if let Some(dir) = exe_dir {
        candidates.extend(
            dir.ancestors()
                .take(5)
                .map(|ancestor| ancestor.join("seed").join("import.ps1")),
        );
    }
    candidates.into_iter().find(|candidate| candidate.is_file())
}

/// Dated store log file name (`store-YYYYMMDD-HHMMSS.log`); lexicographic
/// order matches chronological order, which the prune relies on.
fn dated_store_log_name(now: chrono::NaiveDateTime) -> String {
    format!("store-{}.log", now.format("%Y%m%d-%H%M%S"))
}

/// The seed import's own log name (`store-<stamp>-seed.log`). It keeps the
/// `store-` prefix and `.log` suffix, so `prune_store_logs` covers it too.
fn seed_store_log_name(store_log_name: &str) -> String {
    let stem = store_log_name
        .strip_suffix(".log")
        .unwrap_or(store_log_name);
    format!("{stem}-seed.log")
}

/// Delete all but the newest `keep` dated store logs in `dir`
/// (best-effort: listing/removal errors are ignored).
fn prune_store_logs(dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut logs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("store-") && name.ends_with(".log"))
        })
        .collect();
    logs.sort();
    let excess = logs.len().saturating_sub(keep);
    for stale in logs.into_iter().take(excess) {
        let _ = std::fs::remove_file(stale);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_config::StoreServiceConfig;

    fn config_with_store(password: &str) -> Config {
        let mut config = Config::default();
        config.service.store = StoreServiceConfig {
            enabled: Some(true),
            program: r"C:\phoenix\bin\surreal.exe".to_string(),
            path: r"C:\phoenix\phoenix.surrealdb".to_string(),
            bind: "127.0.0.1:8000".to_string(),
            username: "root".to_string(),
            password: password.to_string(),
            startup_seconds: 30,
            check_interval_seconds: 15,
        };
        config
    }

    #[test]
    fn a_store_that_is_not_asked_for_is_none() {
        // Premise updated for the P0 managed-store default: the absence of
        // `[service.store]` no longer means "no store" by itself â€” a
        // loopback endpoint plus an existing data dir and a resolvable
        // program now resolves `Some(..)` (see
        // `a_loopback_endpoint_without_a_store_section_resolves_the_managed_store`).
        // This default config is still `None` because no loopback endpoint
        // resolves at all. Injected candidates keep the real
        // `%APPDATA%`, env and `PATH` out of the assertion.
        let home = tempfile::tempdir().expect("state home");
        let config = Config::default();
        let parts = managed_parts(
            &config,
            home.path(),
            home.path(),
            None,
            None,
            Some(home.path().join("surreal-db.exe")),
        )
        .expect("managed parts lookup");
        assert!(
            parts.is_none(),
            "no configured loopback endpoint means no managed store"
        );
    }

    #[test]
    fn the_password_never_reaches_the_launcher_as_a_value() {
        let config = config_with_store("env:PHOENIX_SURREAL_PASSWORD");
        let store = StoreServer::from_config(&config, Path::new("."))
            .expect("the store builds")
            .expect("the store exists");
        let launcher = store.launcher.clone();
        store.write_launcher().expect("the launcher is written");
        let script = std::fs::read_to_string(&launcher).expect("the launcher reads");
        assert!(
            script.contains("set \"SURREAL_PASS=%PHOENIX_SURREAL_PASSWORD%\""),
            "the launcher must expand the reference: {script}"
        );
        assert!(
            !script.contains("--pass"),
            "the password must not be an argument: {script}"
        );
    }

    #[test]
    fn a_store_without_a_password_runs_unauthenticated() {
        let config = config_with_store("");
        let store = StoreServer::from_config(&config, Path::new("."))
            .expect("the store builds")
            .expect("the store exists");
        assert!(
            store
                .args
                .iter()
                .any(|argument| argument == "--unauthenticated"),
            "a store without a password must say so: {:?}",
            store.args
        );
    }

    #[test]
    fn store_startup_and_probe_intervals_follow_configuration() {
        let mut config = config_with_store("");
        config.service.store.startup_seconds = 120;
        config.service.store.check_interval_seconds = 7;
        let store = StoreServer::from_config(&config, Path::new("."))
            .expect("the store builds")
            .expect("the store exists");
        assert_eq!(store.startup_timeout, Duration::from_secs(120));
        assert_eq!(store.check_interval, Duration::from_secs(7));
    }

    #[test]
    fn a_stale_sidecar_marker_is_cleared_but_a_live_one_is_kept() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = StoreServer {
            program: PathBuf::new(),
            args: Vec::new(),
            password: None,
            health_url: String::new(),
            version_url: String::new(),
            expected_version: String::new(),
            startup_timeout: Duration::from_secs(30),
            check_interval: Duration::from_secs(1),
            seed_import: None,
            launcher: dir.path().join("store.cmd"),
            pid_marker: dir.path().join("sidecar.pid"),
        };
        std::fs::write(&store.pid_marker, "0\n").expect("stale marker");
        store.clear_stale_sidecar_marker();
        assert!(
            !store.pid_marker.exists(),
            "a dead sidecar marker is removed"
        );

        std::fs::write(&store.pid_marker, std::process::id().to_string()).expect("live marker");
        store.clear_stale_sidecar_marker();
        assert!(
            store.pid_marker.exists(),
            "a live sidecar marker must be left for the supervisor"
        );
    }

    fn config_with_endpoint(endpoint: Option<&str>) -> Config {
        let mut config = Config::default();
        config.database.surreal.endpoint = endpoint.map(str::to_string);
        config.database.surreal.username = Some("root".to_string());
        config.database.surreal.password = Some("env:P0_STORE_PASSWORD".to_string());
        config
    }

    #[test]
    fn a_loopback_endpoint_without_a_store_section_resolves_the_managed_store() {
        let home = tempfile::tempdir().expect("state home");
        std::fs::create_dir_all(home.path().join("surreal-data")).expect("existing data dir");
        let program = home.path().join("surreal-db.exe");
        let config = config_with_endpoint(Some("ws://127.0.0.1:8000"));
        let parts = managed_parts(
            &config,
            home.path(),
            home.path(),
            None,
            None,
            Some(program.clone()),
        )
        .expect("managed parts lookup")
        .expect("managed parts for a loopback endpoint");
        assert_eq!(parts.path, home.path().join("surreal-data"));
        assert_eq!(parts.bind, "127.0.0.1:8000");
        assert_eq!(parts.program, program);
        assert_eq!(parts.username, "root");
        assert_eq!(parts.password, "env:P0_STORE_PASSWORD");
    }

    #[test]
    fn an_existing_appdata_data_dir_wins_over_an_absent_state_home_one() {
        let home = tempfile::tempdir().expect("state home");
        let appdata = tempfile::tempdir().expect("appdata");
        let roaming = appdata.path().join("phoenix").join("surreal-data");
        std::fs::create_dir_all(&roaming).expect("existing roaming data dir");
        let config = config_with_endpoint(Some("ws://localhost:8000"));
        let parts = managed_parts(
            &config,
            home.path(),
            home.path(),
            Some(appdata.path()),
            None,
            Some(home.path().join("surreal-db.exe")),
        )
        .expect("managed parts lookup")
        .expect("managed parts via the roaming data dir");
        assert_eq!(
            parts.path, roaming,
            "never invent an empty store beside the real one"
        );
        assert_eq!(parts.bind, "localhost:8000");
    }

    #[test]
    fn an_explicit_store_opt_out_is_never_supervised() {
        let mut config = config_with_store("");
        config.service.store.enabled = Some(false);
        config.database.surreal.endpoint = Some("ws://127.0.0.1:8000".to_string());
        let store = StoreServer::from_config(&config, Path::new(".")).expect("the store builds");
        assert!(store.is_none(), "enabled=false is an explicit opt-out");
    }

    #[test]
    fn a_remote_endpoint_is_never_supervised() {
        let home = tempfile::tempdir().expect("state home");
        let config = config_with_endpoint(Some("ws://db.example.com:8000"));
        let parts = managed_parts(
            &config,
            home.path(),
            home.path(),
            None,
            None,
            Some(home.path().join("surreal-db.exe")),
        )
        .expect("managed parts lookup");
        assert!(parts.is_none(), "a remote endpoint runs its own store");
    }

    #[test]
    fn explicit_program_and_path_win_over_managed_defaults() {
        let home = tempfile::tempdir().expect("state home");
        std::fs::create_dir_all(home.path().join("surreal-data")).expect("existing data dir");
        let explicit_dir = tempfile::tempdir().expect("explicit data dir");
        let explicit_data = explicit_dir.path().join("data.surrealdb");
        std::fs::create_dir_all(&explicit_data).expect("existing explicit data dir");
        let mut config = config_with_endpoint(Some("ws://127.0.0.1:8000"));
        config.service.store.program = r"C:\explicit\surreal-db.exe".to_string();
        config.service.store.path = explicit_data.to_string_lossy().into_owned();
        let parts = managed_parts(
            &config,
            home.path(),
            home.path(),
            None,
            None,
            Some(home.path().join("discovered.exe")),
        )
        .expect("managed parts lookup")
        .expect("managed parts with explicit program/path");
        assert_eq!(parts.program, PathBuf::from(r"C:\explicit\surreal-db.exe"));
        assert_eq!(
            parts.path, explicit_data,
            "an existing configured path is resolution step (1)"
        );
        assert_eq!(
            parts.bind, "127.0.0.1:8000",
            "bind still follows the endpoint"
        );
    }

    #[test]
    fn a_missing_configured_path_falls_back_to_the_existing_appdata_dir() {
        let home = tempfile::tempdir().expect("state home");
        let appdata = tempfile::tempdir().expect("appdata");
        let roaming = appdata.path().join("phoenix").join("surreal-data");
        std::fs::create_dir_all(&roaming).expect("existing roaming data dir");
        let mut config = config_with_endpoint(Some("ws://127.0.0.1:8000"));
        // Resolution step (1) requires existence in the managed default:
        // a configured-but-missing path (the archived repo
        // `phoenix.surrealdb`) must not be used as-is.
        config.service.store.path = home
            .path()
            .join("missing.surrealdb")
            .to_string_lossy()
            .into_owned();
        let parts = managed_parts(
            &config,
            home.path(),
            home.path(),
            Some(appdata.path()),
            None,
            Some(home.path().join("surreal-db.exe")),
        )
        .expect("managed parts lookup")
        .expect("managed parts via the roaming data dir");
        assert_eq!(parts.path, roaming);
    }

    #[test]
    fn the_appdata_data_dir_wins_over_the_state_home_one() {
        let home = tempfile::tempdir().expect("state home");
        let appdata = tempfile::tempdir().expect("appdata");
        std::fs::create_dir_all(home.path().join("surreal-data")).expect("existing home data dir");
        let roaming = appdata.path().join("phoenix").join("surreal-data");
        std::fs::create_dir_all(&roaming).expect("existing roaming data dir");
        let config = config_with_endpoint(Some("ws://127.0.0.1:8000"));
        let parts = managed_parts(
            &config,
            home.path(),
            home.path(),
            Some(appdata.path()),
            None,
            Some(home.path().join("surreal-db.exe")),
        )
        .expect("managed parts lookup")
        .expect("managed parts with both data dirs present");
        assert_eq!(
            parts.path, roaming,
            "APPDATA resolution (2) precedes the state-home candidate"
        );
    }

    #[test]
    fn a_default_without_any_existing_data_dir_is_none() {
        // Split-brain guard: with no explicit enable the managed default
        // must never invent a fresh empty store directory.
        let home = tempfile::tempdir().expect("state home");
        let appdata = tempfile::tempdir().expect("appdata");
        let config = config_with_endpoint(Some("ws://127.0.0.1:8000"));
        let parts = managed_parts(
            &config,
            home.path(),
            home.path(),
            Some(appdata.path()),
            None,
            Some(home.path().join("surreal-db.exe")),
        )
        .expect("managed parts lookup");
        assert!(
            parts.is_none(),
            "no existing data directory resolves to no managed store"
        );
    }

    #[test]
    fn a_default_without_a_resolvable_program_is_none() {
        let home = tempfile::tempdir().expect("state home");
        std::fs::create_dir_all(home.path().join("surreal-data")).expect("existing data dir");
        let config = config_with_endpoint(Some("ws://127.0.0.1:8000"));
        let parts = managed_parts(&config, home.path(), home.path(), None, None, None)
            .expect("managed parts lookup");
        assert!(
            parts.is_none(),
            "an unresolvable program cannot be supervised"
        );
    }

    #[test]
    fn resolve_versioned_store_program_keeps_non_component_path_unchanged(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let custom = dir.path().join("custom").join("surreal-db.exe");
        std::fs::create_dir_all(custom.parent().ok_or("custom path should have a parent")?)?;
        std::fs::write(&custom, b"custom")?;

        let resolved = resolve_versioned_store_program(custom.clone())?;
        assert_eq!(resolved, custom);
        Ok(())
    }

    #[test]
    fn resolve_versioned_store_program_keeps_pinned_component_path_unchanged(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let pinned = phoenix_config::versions::surrealdb_version();
        let pinned_bin = dir
            .path()
            .join(".surrealdb")
            .join("components")
            .join("db")
            .join(pinned)
            .join("surreal-db.exe");
        std::fs::create_dir_all(
            pinned_bin
                .parent()
                .ok_or("pinned path should have a parent")?,
        )?;
        std::fs::write(&pinned_bin, b"pinned")?;

        let resolved = resolve_versioned_store_program(pinned_bin.clone())?;
        assert_eq!(resolved, pinned_bin);
        Ok(())
    }

    #[test]
    fn resolve_versioned_store_program_resolves_stale_component_path_to_pinned(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let pinned = phoenix_config::versions::surrealdb_version();
        let db_root = dir.path().join(".surrealdb").join("components").join("db");
        let stale_dir = db_root.join("0.0.0-stale");
        let pinned_dir = db_root.join(pinned);
        std::fs::create_dir_all(&stale_dir)?;
        std::fs::create_dir_all(&pinned_dir)?;
        let stale_bin = stale_dir.join("surreal-db.exe");
        let pinned_bin = pinned_dir.join("surreal-db.exe");
        std::fs::write(&stale_bin, b"stale")?;
        std::fs::write(&pinned_bin, b"pinned")?;

        let resolved = resolve_versioned_store_program(stale_bin)?;
        assert_eq!(resolved, pinned_bin);
        Ok(())
    }

    #[test]
    fn stale_versioned_component_path_fails_fast_when_pinned_binary_is_missing(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let pinned = phoenix_config::versions::surrealdb_version();
        let stale_bin = dir
            .path()
            .join(".surrealdb")
            .join("components")
            .join("db")
            .join("0.0.0-stale")
            .join("surreal-db.exe");
        let Err(error) = resolve_versioned_store_program(stale_bin) else {
            return Err("expected stale component without installed pinned binary to fail".into());
        };
        let message = error.to_string();
        assert!(
            message.contains("0.0.0-stale") && message.contains(pinned),
            "error should name both configured and pinned versions: {message}"
        );
        Ok(())
    }

    #[test]
    fn loopback_binds_cover_localhost_ipv6_and_the_default_port() {
        let expected = format!("127.0.0.1:{}", phoenix_config::ports::surreal_port());
        assert_eq!(loopback_bind("ws://127.0.0.1"), Some(expected));
        assert_eq!(
            loopback_bind("ws://localhost"),
            Some(format!(
                "localhost:{}",
                phoenix_config::ports::surreal_port()
            ))
        );
        assert_eq!(
            loopback_bind("ws://[::1]:9000").as_deref(),
            Some("[::1]:9000")
        );
        assert_eq!(
            loopback_bind("ws://user:pass@127.0.0.1:8000/ns").as_deref(),
            Some("127.0.0.1:8000")
        );
        assert_eq!(
            loopback_bind("ws://127.0.0.2:8000").as_deref(),
            Some("127.0.0.2:8000"),
            "the whole 127.0.0.0/8 range is loopback"
        );
        assert_eq!(
            loopback_bind("ws://phoenix.localhost:8000").as_deref(),
            Some("phoenix.localhost:8000")
        );
        assert_eq!(loopback_bind("ws://10.0.0.5:8000"), None);
        assert_eq!(loopback_bind("not a url"), None);
    }

    #[test]
    fn build_prefixes_db_start_for_the_shim_and_bare_start_for_the_component() {
        let mut shim = config_with_store("");
        shim.service.store.program = r"C:\bin\surreal.exe".to_string();
        let shim_store = StoreServer::from_config(&shim, Path::new("."))
            .expect("builds")
            .expect("exists");
        assert_eq!(shim_store.args[..2], ["db", "start"]);

        let mut component = config_with_store("");
        component.service.store.program = r"C:\bin\surreal-db.exe".to_string();
        let component_store = StoreServer::from_config(&component, Path::new("."))
            .expect("builds")
            .expect("exists");
        assert_eq!(component_store.args[0], "start");
        assert_eq!(component_store.args[1], "--log");

        let mut upper = config_with_store("");
        upper.service.store.program = r"C:\bin\SURREAL-DB.EXE".to_string();
        let upper_store = StoreServer::from_config(&upper, Path::new("."))
            .expect("builds")
            .expect("exists");
        assert_eq!(upper_store.args[0], "start");
    }

    #[test]
    fn a_system_service_registers_the_store_task_at_boot() {
        let args = task_registration_args("cmd /d /c \"store.cmd\"", true);
        assert!(args.windows(2).any(|pair| pair == ["/SC", "ONSTART"]));
        assert!(args.windows(2).any(|pair| pair == ["/RU", "SYSTEM"]));
        assert!(!args.iter().any(|arg| arg == "ONLOGON"));
    }

    #[test]
    fn a_user_service_registers_the_store_task_at_logon() {
        let args = task_registration_args("cmd /d /c \"store.cmd\"", false);
        assert!(args.windows(2).any(|pair| pair == ["/SC", "ONLOGON"]));
        assert!(!args.iter().any(|arg| arg == "ONSTART"));
    }

    fn launcher_store(dir: &Path, seed_import: Option<PathBuf>) -> StoreServer {
        StoreServer {
            program: dir.join("surreal-db.exe"),
            args: vec!["start".to_string(), "--log".to_string(), "warn".to_string()],
            password: None,
            health_url: String::new(),
            version_url: String::new(),
            expected_version: String::new(),
            startup_timeout: Duration::from_secs(30),
            check_interval: Duration::from_secs(1),
            seed_import,
            launcher: dir.join("store.cmd"),
            pid_marker: dir.join("sidecar.pid"),
        }
    }

    #[test]
    fn the_launcher_redirects_to_a_dated_log_and_seeds_before_the_server(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let seed = dir.path().join("seed").join("import.ps1");
        let seed_parent = seed
            .parent()
            .ok_or_else(|| std::io::Error::other("seed path has no parent"))?;
        std::fs::create_dir_all(seed_parent)?;
        std::fs::write(&seed, "")?;
        let store = launcher_store(dir.path(), Some(seed.clone()));
        store.write_launcher()?;
        let script = std::fs::read_to_string(store.launcher.clone())?;
        assert!(
            script.contains(">>\""),
            "server output is redirected to the dated log: {script}"
        );
        assert!(
            script.contains("store-"),
            "the redirect names a dated store log: {script}"
        );
        let seed_line = format!(
            "start \"\" /B powershell -NoProfile -ExecutionPolicy Bypass -File \"{}\"",
            seed.display()
        );
        let seed_at = script
            .find(&seed_line)
            .ok_or_else(|| std::io::Error::other("seed line is missing"))?;
        let program_at = script
            .find("surreal-db.exe")
            .ok_or_else(|| std::io::Error::other("server program line is missing"))?;
        assert!(
            seed_at < program_at,
            "seed launches before the server: {script}"
        );
        let label_at = script
            .find(":store_restart")
            .ok_or_else(|| std::io::Error::other("the restart label is missing"))?;
        assert!(
            seed_at < label_at,
            "the seed runs once, outside the restart loop: {script}"
        );
        let redirect_target = |marker: &str| -> Result<&str, std::io::Error> {
            script
                .lines()
                .find(|line| line.contains(marker))
                .and_then(|line| line.split(">>\"").nth(1))
                .and_then(|target| target.split('"').next())
                .ok_or_else(|| std::io::Error::other("the line does not redirect to a log"))
        };
        let seed_redirect = redirect_target("powershell")?;
        let server_redirect = redirect_target("surreal-db.exe")?;
        assert_ne!(
            seed_redirect, server_redirect,
            "the seed import must not share the server's log handle: {script}"
        );
        assert!(
            seed_redirect.ends_with("-seed.log"),
            "the seed log is named after the server log: {script}"
        );
        assert!(
            !script.contains("Wait-Process"),
            "no wait primitive in the template: {script}"
        );
        assert!(
            !script.contains("Start-Sleep"),
            "no sleep primitive in the template: {script}"
        );

        let bare = launcher_store(dir.path(), None);
        bare.write_launcher()?;
        let bare_script = std::fs::read_to_string(bare.launcher.clone())?;
        assert!(
            !bare_script.contains("powershell"),
            "no seed line without a seed import: {bare_script}"
        );
        Ok(())
    }

    #[test]
    fn the_launcher_restarts_the_store_in_a_bounded_loop() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let store = launcher_store(dir.path(), None);
        store.write_launcher()?;
        let script = std::fs::read_to_string(store.launcher.clone())?;
        let label_at = script
            .find(":store_restart")
            .ok_or_else(|| std::io::Error::other("the restart label is missing"))?;
        let attempt_at = script
            .find("set /a store_attempts+=1")
            .ok_or_else(|| std::io::Error::other("the loop does not count attempts"))?;
        let program_at = script
            .find("surreal-db.exe")
            .ok_or_else(|| std::io::Error::other("server program line is missing"))?;
        let cap_at = script
            .find("if %store_attempts% geq 5 exit /b 1")
            .ok_or_else(|| std::io::Error::other("the retry cap is missing"))?;
        let sleep_at = script
            .find("ping -n 3 127.0.0.1 >nul")
            .ok_or_else(|| std::io::Error::other("the retry delay is missing"))?;
        let goto_at = script
            .find("goto store_restart")
            .ok_or_else(|| std::io::Error::other("the retry loop does not restart"))?;
        assert!(
            label_at < attempt_at && attempt_at < program_at,
            "the attempt counter and the server run inside the loop: {script}"
        );
        assert!(
            program_at < cap_at && cap_at < sleep_at && sleep_at < goto_at,
            "the capped retry follows the server run: {script}"
        );
        Ok(())
    }

    #[test]
    fn seed_resolution_prefers_env_then_base_then_exe_ancestors() {
        let base = tempfile::tempdir().expect("base dir");
        let exe = tempfile::tempdir().expect("exe dir");
        assert_eq!(
            resolve_seed_import(None, base.path(), Some(exe.path())),
            None
        );

        let base_seed = base.path().join("seed").join("import.ps1");
        std::fs::create_dir_all(base_seed.parent().expect("seed parent")).expect("seed dir");
        std::fs::write(&base_seed, "").expect("seed script");
        let ancestor_seed = exe.path().join("seed").join("import.ps1");
        std::fs::create_dir_all(ancestor_seed.parent().expect("seed parent")).expect("seed dir");
        std::fs::write(&ancestor_seed, "").expect("seed script");
        assert_eq!(
            resolve_seed_import(None, base.path(), Some(exe.path())),
            Some(base_seed.clone()),
            "the configuration directory beats exe ancestors"
        );

        let env_seed = base.path().join("custom-seed.ps1");
        std::fs::write(&env_seed, "").expect("env seed script");
        assert_eq!(
            resolve_seed_import(Some(env_seed.clone()), base.path(), Some(exe.path())),
            Some(env_seed),
            "the env override wins when it exists"
        );
        assert_eq!(
            resolve_seed_import(
                Some(base.path().join("missing.ps1")),
                base.path(),
                Some(exe.path())
            ),
            Some(base_seed),
            "a missing env override falls through to the base candidate"
        );
    }

    #[test]
    fn dated_log_names_sort_chronologically_and_prune_keeps_the_newest() {
        let stamp =
            chrono::NaiveDateTime::parse_from_str("2026-12-05 09:30:15", "%Y-%m-%d %H:%M:%S")
                .expect("valid stamp");
        assert_eq!(dated_store_log_name(stamp), "store-20261205-093015.log");

        let dir = tempfile::tempdir().expect("a temporary directory");
        for index in 0..17 {
            let name = format!("store-20261205-09{:02}00.log", index);
            std::fs::write(dir.path().join(name), "").expect("log file");
        }
        std::fs::write(dir.path().join("keep.txt"), "").expect("unrelated file");
        prune_store_logs(dir.path(), 14);
        let remaining: Vec<String> = std::fs::read_dir(dir.path())
            .expect("read dir")
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.starts_with("store-"))
            .collect();
        assert_eq!(remaining.len(), 14);
        assert!(remaining.iter().all(|name| !name.ends_with("090000.log")));
        assert!(
            dir.path().join("keep.txt").exists(),
            "unrelated files survive the prune"
        );
    }

    #[test]
    fn the_store_serves_the_configured_directory() {
        let config = config_with_store("");
        let store = StoreServer::from_config(&config, Path::new("C:\\phoenix"))
            .expect("the store builds")
            .expect("the store exists");
        assert!(
            store
                .args
                .iter()
                .any(|argument| argument == r"surrealkv://C:\phoenix\phoenix.surrealdb"),
            "the store must serve the configured directory: {:?}",
            store.args
        );
    }

    async fn serve_health_and_version(
        version_body: &'static str,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind a probe server");
        let address = listener.local_addr().expect("probe address");
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buffer = [0_u8; 1024];
                    let Ok(read) = socket.read(&mut buffer).await else {
                        return;
                    };
                    let request = String::from_utf8_lossy(&buffer[..read]);
                    let body = if request.starts_with("GET /health ") {
                        "OK"
                    } else if request.starts_with("GET /version ") {
                        version_body
                    } else {
                        ""
                    };
                    let status = if body.is_empty() {
                        "404 Not Found"
                    } else {
                        "200 OK"
                    };
                    let response = format!(
                        "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });
        (format!("127.0.0.1:{}", address.port()), handle)
    }

    fn probe_store(authority: &str, expected: &str) -> StoreServer {
        StoreServer {
            program: PathBuf::new(),
            args: Vec::new(),
            password: None,
            health_url: format!("http://{authority}/health"),
            version_url: format!("http://{authority}/version"),
            expected_version: expected.to_string(),
            startup_timeout: Duration::from_secs(30),
            check_interval: Duration::from_secs(1),
            seed_import: None,
            launcher: PathBuf::from("store.cmd"),
            pid_marker: PathBuf::from("sidecar.pid"),
        }
    }

    #[test]
    fn a_version_token_must_match_exactly() {
        assert!(version_matches("1.2.3", "surrealdb-1.2.3"));
        assert!(version_matches("1.2.3", "1.2.3 for windows on x86_64"));
        assert!(!version_matches("1.2.3", "surrealdb-1.2.10"));
        assert!(!version_matches("1.2.3", "surrealdb-0.9.9"));
        assert!(!version_matches("1.2.3", ""));
        assert!(!version_matches("", "surrealdb-1.2.3"));
    }

    #[tokio::test]
    async fn health_accepts_only_the_pinned_server_version() {
        let (authority, task) = serve_health_and_version("surrealdb-4.0.1").await;
        assert!(probe_store(&authority, "4.0.1").is_healthy().await);
        task.abort();

        let (authority, task) = serve_health_and_version("surrealdb-3.3.5").await;
        assert!(
            !probe_store(&authority, "4.0.1").is_healthy().await,
            "a different SurrealDB on the same port is not the managed store"
        );
        task.abort();
    }
}
