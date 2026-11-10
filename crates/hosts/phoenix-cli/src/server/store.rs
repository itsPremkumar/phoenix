//! The shared datastore the always-on service keeps alive.
//!
//! The embedded datastore allows one process per directory, so the always-on service
//! and every other Phoenix process cannot both hold it. While the service runs, the
//! agent's own turn has no memory, no threads and no goals, and a dozen operator
//! surfaces cannot read the state at all.
//!
//! A local server has no such limit. The service starts it, watches it, and every
//! process — the supervisor, the server, the agent, the operator's commands — connects
//! to it over the loopback socket.
//!
//! The server is registered as its own task, so the state outlives the supervisor:
//! an operator who stops the service can still read the threads, the memory and the
//! goals from the command line.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use phoenix_config::Config;

use crate::server::service::service_paths;

/// The Windows task that runs the datastore server.
pub(crate) const STORE_TASK: &str = "com.phoenix.store";

/// The environment variable the server reads its password from.
const SERVER_PASSWORD_VARIABLE: &str = "SURREAL_PASS";

/// Where the server's password comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PasswordSource {
    /// An environment variable, expanded when the task runs.
    Environment(String),
    /// A file, read when the task runs.
    File(String),
    /// A literal, written into the launcher.
    Literal(String),
}

/// The datastore server the service keeps alive.
#[derive(Debug, Clone)]
pub(crate) struct StoreServer {
    /// The program that runs the server.
    program: PathBuf,
    /// The arguments it is run with.
    args: Vec<String>,
    /// Where the password comes from, when the server needs one.
    password: Option<PasswordSource>,
    /// The URL that answers when the server is up.
    health_url: String,
    /// Where the launcher that runs the server is written.
    launcher: PathBuf,
}

impl StoreServer {
    /// Build the server the configuration asks for.
    ///
    /// `None` means the installation does not want a shared datastore: the embedded
    /// one is enough when only one Phoenix process ever runs.
    pub(crate) fn from_config(config: &Config, base: &Path) -> Result<Option<Self>> {
        let store = &config.service.store;
        if !store.enabled {
            return Ok(None);
        }
        let program = PathBuf::from(store.program.trim());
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
            // Without a password the server accepts unauthenticated access on the
            // loopback socket, which is the same posture the embedded datastore had:
            // only this machine's user could reach the directory.
            args.push("--unauthenticated".to_string());
        }
        args.push(format!("surrealkv://{}", path.display()));
        let paths = service_paths(config);
        Ok(Some(Self {
            program,
            args,
            password,
            health_url: format!("http://{}/health", store.bind.trim()),
            launcher: paths.service_dir.join(format!("{STORE_TASK}.cmd")),
        }))
    }
    /// Whether the server is answering.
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

    /// The action the Windows task runs.
    ///
    /// It is a single quoted path, because that is the shape Task Scheduler stores
    /// without reinterpreting it.
    pub(crate) fn task_action(&self) -> String {
        format!("cmd /d /c \"{}\"", self.launcher.display())
    }

    /// Write the launcher that runs the server.
    ///
    /// The launcher holds the *reference* to the secret, not the secret: the server
    /// reads its password from the environment when the task runs.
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
                script.push_str(&format!(
                    "set \"{SERVER_PASSWORD_VARIABLE}={}\"\r\n",
                    name.trim()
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
            // A path with a space in it is one argument, not two.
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

    /// Register the task that runs the server.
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

    /// Start the server if it is not answering.
    ///
    /// The task is the server's home: asking it to run is the same as asking Windows
    /// to start it, and the task survives the supervisor.
    pub(crate) async fn ensure_running(&self) -> Result<bool> {
        if !cfg!(windows) {
            return Ok(false);
        }
        if self.is_healthy().await {
            return Ok(true);
        }
        self.write_launcher()?;
        crate::server::service::run_tool("schtasks", &["/Run", "/TN", STORE_TASK])?;
        Ok(false)
    }

    /// Remove the task and the launcher.
    pub(crate) fn remove_task(&self) -> Result<()> {
        if cfg!(windows) {
            let _ =
                crate::server::service::run_tool("schtasks", &["/Delete", "/TN", STORE_TASK, "/F"]);
        }
        let _ = std::fs::remove_file(&self.launcher);
        Ok(())
    }
}

/// Where the configured password comes from.
fn password_source(password: &str) -> Option<PasswordSource> {
    if password.is_empty() {
        return None;
    }
    if let Some(name) = password.strip_prefix("env:") {
        return Some(PasswordSource::Environment(name.trim().to_string()));
    }
    if let Some(path) = password.strip_prefix("file:") {
        return Some(PasswordSource::File(path.trim().to_string()));
    }
    Some(PasswordSource::Literal(password.to_string()))
}

/// Resolve a configured path against the configuration's directory.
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
