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

impl StoreServer {
    pub(crate) fn from_config(config: &Config, base: &Path) -> Result<Option<Self>> {
        let store = &config.service.store;
        if !store.enabled {
            return Ok(None);
        }
        let program = PathBuf::from(phoenix_security::expand_env_placeholders(
            store.program.trim(),
        ));
        let path = resolve_path(store.path.trim(), base);
        let mut args = vec![
            "start".to_string(),
            "--log".to_string(),
            "warn".to_string(),
            "--bind".to_string(),
            store.bind.trim().to_string(),
        ];
        if !store.username.trim().is_empty() {
            args.push("--user".to_string());
            args.push(store.username.trim().to_string());
        }
        let password = password_source(store.password.trim());
        if password.is_none() {
            args.push("--unauthenticated".to_string());
        }
        args.push(format!("surrealkv://{}", path.display()));
        let paths = service_paths(config);
        Ok(Some(Self {
            program,
            args,
            password,
            health_url: format!("http://{}/health", store.bind.trim()),
            startup_timeout: Duration::from_secs(store.startup_seconds),
            check_interval: Duration::from_secs(store.check_interval_seconds),
            launcher: paths.service_dir.join(format!("{STORE_TASK}.cmd")),
            pid_marker: paths
                .service_dir
                .join(phoenix_supervisor::SIDECAR_PID_FILE),
        }))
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
                script.push_str(&format!(
                    "set \"{SERVER_PASSWORD_VARIABLE}=%{name}%\"\r\n"
                ));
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

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_config::StoreServiceConfig;

    fn config_with_store(password: &str) -> Config {
        let mut config = Config::default();
        config.service.store = StoreServiceConfig {
            enabled: true,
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
        let config = Config::default();
        let store = StoreServer::from_config(&config, Path::new(".")).expect("the store builds");
        assert!(
            store.is_none(),
            "an installation that did not ask for one gets none"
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
        assert!(!store.pid_marker.exists(), "a dead sidecar marker is removed");

        std::fs::write(&store.pid_marker, std::process::id().to_string()).expect("live marker");
        store.clear_stale_sidecar_marker();
        assert!(
            store.pid_marker.exists(),
            "a live sidecar marker must be left for the supervisor"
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
}
