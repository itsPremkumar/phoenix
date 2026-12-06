use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use phoenix_config::Config;

use crate::server::service::service_paths;

pub(crate) const STORE_TASK: &str = "com.phoenix.store";

const SERVER_PASSWORD_VARIABLE: &str = "SURREAL_PASS";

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
    startup_timeout: Duration,
    check_interval: Duration,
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
}

impl StoreServer {
    pub(crate) fn from_config(config: &Config, base: &Path) -> Result<Option<Self>> {
        let store = &config.service.store;
        match store.enabled {
            // Explicit opt-out: never supervise a store.
            Some(false) => Ok(None),
            // Explicit opt-in: every field comes from `[service.store]`
            // (config validation already requires program/path/bind).
            Some(true) => Ok(Some(Self::build(
                config,
                StoreParts {
                    program: PathBuf::from(phoenix_security::expand_env_placeholders(
                        store.program.trim(),
                    )),
                    path: resolve_path(store.path.trim(), base),
                    bind: store.bind.trim().to_string(),
                    username: store.username.trim().to_string(),
                    password: store.password.trim().to_string(),
                },
            ))),
            // No `[service.store]` opt-in or opt-out (P0): when the
            // configured endpoint is loopback ws://, supervise the managed
            // external store by default so a dead SurrealDB is restarted by
            // its scheduled task instead of taking the service down with it.
            None => {
                let paths = service_paths(config);
                let discovered = if store.program.trim().is_empty() {
                    crate::server::surreal_sidecar::find_surreal_executable(
                        &phoenix_config::versions::surrealdb_version(),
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
                ) {
                    Some(parts) => Ok(Some(Self::build(config, parts))),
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
        let mut args = vec![
            "start".to_string(),
            "--log".to_string(),
            "warn".to_string(),
            "--bind".to_string(),
            parts.bind.clone(),
        ];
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
            startup_timeout: Duration::from_secs(config.service.store.startup_seconds),
            check_interval: Duration::from_secs(config.service.store.check_interval_seconds),
            launcher: paths.service_dir.join(format!("{STORE_TASK}.cmd")),
            pid_marker: paths.service_dir.join(phoenix_supervisor::SIDECAR_PID_FILE),
        }
    }
    pub(crate) async fn is_healthy(&self) -> bool {
        let Ok(client) = reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()
        else {
            return false;
        };
        client
            .get(&self.health_url)
            .send()
            .await
            .map(|response| response.status().is_success())
            .unwrap_or(false)
    }

    pub(crate) fn task_action(&self) -> String {
        format!("cmd /d /c \"{}\"", self.launcher.display())
    }

    pub(crate) fn write_launcher(&self) -> Result<()> {
        if let Some(parent) = self.launcher.parent() {
            std::fs::create_dir_all(parent).with_context(|| {
                format!(
                    "the datastore launcher directory {} could not be created",
                    parent.display()
                )
            })?;
        }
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
        script.push_str(&format!("\"{}\"", self.program.display()));
        for argument in &self.args {
            script.push(' ');
            if argument.contains(' ') && !argument.starts_with('"') {
                script.push_str(&format!("\"{argument}\""));
            } else {
                script.push_str(argument);
            }
        }
        script.push_str("\r\n");
        std::fs::write(&self.launcher, script).with_context(|| {
            format!(
                "the datastore launcher could not be written to {}",
                self.launcher.display()
            )
        })?;
        Ok(())
    }

    pub(crate) fn register_task(&self) -> Result<()> {
        if !cfg!(windows) {
            return Ok(());
        }
        self.write_launcher()?;
        crate::server::service::run_tool(
            "schtasks",
            &[
                "/Create",
                "/TN",
                STORE_TASK,
                "/TR",
                &self.task_action(),
                "/SC",
                "ONLOGON",
                "/RL",
                "LIMITED",
                "/F",
            ],
        )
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
                    "SurrealDB did not become healthy at {} within {} seconds",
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
    Some(format!("{host}:{}", port.unwrap_or(8000)))
}

fn appdata_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from)
}

/// Data directory for the managed-default store (P0 split-brain guard), in
/// resolution order: (1) an explicitly configured `store.path` that exists,
/// (2) the per-user `%APPDATA%\phoenix\surreal-data` that exists, then the
/// state home's `surreal-data` (the `service_paths` derivation) that
/// exists. Returns `None` when no existing directory resolves: the managed
/// default never invents a fresh empty store beside the real one — only an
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
        .map(|base| base.join("phoenix").join("surreal-data"))
        .filter(|candidate| candidate.is_dir())
    {
        return Some(existing);
    }
    let home_data = home.join("surreal-data");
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
) -> Option<StoreParts> {
    let store = &config.service.store;
    let endpoint = effective_endpoint(config, env_endpoint)?;
    let bind = loopback_bind(&endpoint)?;
    let program = if !store.program.trim().is_empty() {
        PathBuf::from(phoenix_security::expand_env_placeholders(
            store.program.trim(),
        ))
    } else {
        discovered_program?
    };
    let configured_path =
        (!store.path.trim().is_empty()).then(|| resolve_path(store.path.trim(), base));
    let path = managed_data_path(configured_path, home, appdata)?;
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
    Some(StoreParts {
        program,
        path,
        bind,
        username,
        password,
    })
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
        // `[service.store]` no longer means "no store" by itself — a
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
        );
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
            startup_timeout: Duration::from_secs(30),
            check_interval: Duration::from_secs(1),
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
        );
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
        );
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
        let parts = managed_parts(&config, home.path(), home.path(), None, None, None);
        assert!(
            parts.is_none(),
            "an unresolvable program cannot be supervised"
        );
    }

    #[test]
    fn loopback_binds_cover_localhost_ipv6_and_the_default_port() {
        assert_eq!(
            loopback_bind("ws://127.0.0.1:8000").as_deref(),
            Some("127.0.0.1:8000")
        );
        assert_eq!(
            loopback_bind("ws://localhost").as_deref(),
            Some("localhost:8000")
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
}
