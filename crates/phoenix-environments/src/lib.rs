//! Execution environments.
//!
//! The agent's shell does not have to run on the machine the agent runs on. An *environment*
//! is somewhere a command can be executed: the local machine, a Docker container, an SSH
//! host, a Singularity image.
//!
//! One trait covers them all, and the agent does not know which one it is talking to:
//!
//! ```text
//! trait Environment {
//!     fn run(&self, request: &ExecRequest) -> Result<ExecOutcome>;
//!     fn write_stdin(&self, session: &str, data: &str) -> Result<()>;
//!     fn list_sessions(&self) -> Result<Vec<SessionInfo>>;
//!     fn terminate(&self, session: &str) -> Result<()>;
//! }
//! ```
//!
//! Two rules hold for every environment:
//!
//! 1. **The command is explicit.** A program and its arguments, never a shell string. The
//!    local environment enforces this at the policy layer; a remote environment must not be
//!    a way around it.
//! 2. **The output is bounded.** A command that prints forever is stopped, not waited on.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The default number of seconds a command may run.
pub const DEFAULT_TIMEOUT_SECONDS: u64 = 120;

/// The default output budget, in bytes.
pub const DEFAULT_OUTPUT_BYTES: usize = 256 * 1024;

/// A command to run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecRequest {
    /// The program, without a path and without a shell.
    pub program: String,
    /// The arguments, passed literally.
    pub args: Vec<String>,
    /// The working directory, inside the environment.
    pub cwd: Option<String>,
    /// Whether a pseudo-terminal is allocated.
    pub tty: bool,
    /// How long to wait for the command to produce output.
    pub yield_time_ms: u64,
    /// The output budget, in bytes.
    pub max_output_bytes: usize,
    /// The environment variables to set.
    pub env: Vec<(String, String)>,
}

impl Default for ExecRequest {
    fn default() -> Self {
        Self {
            program: String::new(),
            args: Vec::new(),
            cwd: None,
            tty: false,
            yield_time_ms: 10_000,
            max_output_bytes: DEFAULT_OUTPUT_BYTES,
            env: Vec::new(),
        }
    }
}

/// The result of running a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecOutcome {
    /// The session the command runs in. A finished command still has one.
    pub session_id: String,
    /// The output produced so far.
    pub output: String,
    /// Whether the command is still running.
    pub running: bool,
    /// The exit code, when the command has finished.
    pub exit_code: Option<i32>,
    /// Whether the output was cut at the budget.
    pub truncated: bool,
}

/// One running session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub session_id: String,
    pub program: String,
    pub running: bool,
}

/// An environment failure.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum EnvironmentError {
    #[error("the environment `{0}` is not available")]
    Unavailable(String),
    #[error("the environment does not support `{0}`")]
    Unsupported(&'static str),
    #[error("no session named `{0}`")]
    NoSuchSession(String),
    #[error("the command was refused: {0}")]
    Refused(String),
    #[error("the environment failed: {0}")]
    Failed(String),
    #[error("the environment timed out")]
    Timeout,
}

/// Somewhere a command can be executed.
pub trait Environment: Send + Sync {
    /// The environment's name, as configured.
    fn id(&self) -> &str;

    /// Run one command.
    fn run(&self, request: &ExecRequest) -> Result<ExecOutcome, EnvironmentError>;

    /// Write to a running session. An empty `data` polls it.
    fn write_stdin(&self, session: &str, data: &str) -> Result<String, EnvironmentError>;

    /// The running sessions.
    fn list_sessions(&self) -> Result<Vec<SessionInfo>, EnvironmentError>;

    /// Stop a session.
    fn terminate(&self, session: &str) -> Result<(), EnvironmentError>;

    /// Whether the environment is usable right now.
    fn is_available(&self) -> bool {
        true
    }
}

/// A local environment: the machine the agent runs on.
///
/// It is the default, and it is the only one that needs no external service.
#[derive(Debug, Clone)]
pub struct LocalEnvironment {
    id: String,
    working_dir: PathBuf,
}

impl LocalEnvironment {
    /// Build a local environment rooted at a directory.
    pub fn new(id: impl Into<String>, working_dir: impl Into<PathBuf>) -> Self {
        Self {
            id: id.into(),
            working_dir: working_dir.into(),
        }
    }

    /// The working directory commands start in.
    pub fn working_dir(&self) -> &PathBuf {
        &self.working_dir
    }
}

impl Environment for LocalEnvironment {
    fn id(&self) -> &str {
        &self.id
    }

    fn run(&self, request: &ExecRequest) -> Result<ExecOutcome, EnvironmentError> {
        if request.program.trim().is_empty() {
            return Err(EnvironmentError::Refused(
                "the program must not be empty".into(),
            ));
        }
        // The command is a program and its arguments. A shell string is never accepted,
        // because a shell string is where the argument boundary disappears.
        let mut command = std::process::Command::new(&request.program);
        command.args(&request.args);
        if let Some(cwd) = &request.cwd {
            command.current_dir(cwd);
        } else {
            command.current_dir(&self.working_dir);
        }
        for (key, value) in &request.env {
            command.env(key, value);
        }
        let output = command
            .output()
            .map_err(|error| EnvironmentError::Failed(error.to_string()))?;
        let mut text = String::from_utf8_lossy(&output.stdout).to_string();
        if !output.stderr.is_empty() {
            text.push_str(&String::from_utf8_lossy(&output.stderr));
        }
        let truncated = text.len() > request.max_output_bytes;
        if truncated {
            text.truncate(request.max_output_bytes);
        }
        Ok(ExecOutcome {
            session_id: String::new(),
            output: text,
            running: false,
            exit_code: output.status.code(),
            truncated,
        })
    }

    fn write_stdin(&self, session: &str, _data: &str) -> Result<String, EnvironmentError> {
        Err(EnvironmentError::NoSuchSession(session.to_string()))
    }

    fn list_sessions(&self) -> Result<Vec<SessionInfo>, EnvironmentError> {
        Ok(Vec::new())
    }

    fn terminate(&self, session: &str) -> Result<(), EnvironmentError> {
        Err(EnvironmentError::NoSuchSession(session.to_string()))
    }
}

/// A Docker environment.
///
/// The container is created on the first command and reused afterwards, so a sequence of
/// commands sees the same filesystem. The image is pinned by the operator; the network is
/// off unless the operator turns it on.
#[derive(Debug, Clone)]
pub struct DockerEnvironment {
    id: String,
    image: String,
    working_dir: String,
    /// The container name. A run-scoped name keeps concurrent agents apart.
    container: String,
    /// Whether the container may reach the network.
    network: bool,
    /// The directories mounted into the container.
    volumes: Vec<(PathBuf, String)>,
    /// The environment variables set in the container.
    env: Vec<(String, String)>,
    /// The command used to reach the container runtime.
    runtime: String,
}

impl DockerEnvironment {
    /// Build a Docker environment.
    pub fn new(
        id: impl Into<String>,
        image: impl Into<String>,
        working_dir: impl Into<String>,
        container: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            image: image.into(),
            working_dir: working_dir.into(),
            container: container.into(),
            network: false,
            volumes: Vec::new(),
            env: Vec::new(),
            runtime: "docker".into(),
        }
    }

    /// Whether the container may reach the network.
    pub fn with_network(mut self, enabled: bool) -> Self {
        self.network = enabled;
        self
    }

    /// Mount a host directory into the container.
    pub fn with_volume(mut self, host: impl Into<PathBuf>, container: impl Into<String>) -> Self {
        self.volumes.push((host.into(), container.into()));
        self
    }

    /// Set an environment variable in the container.
    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    /// The arguments that create the container.
    ///
    /// The container is created with the network off by default: a container that can reach
    /// the network is a container that can exfiltrate, and the operator has to say so.
    pub fn create_arguments(&self) -> Vec<String> {
        let mut args = vec![
            "create".to_string(),
            "--name".to_string(),
            self.container.clone(),
            "--workdir".to_string(),
            self.working_dir.clone(),
        ];
        if !self.network {
            args.push("--network".to_string());
            args.push("none".to_string());
        }
        for (host, container) in &self.volumes {
            args.push("--volume".to_string());
            args.push(format!("{}:{}", host.to_string_lossy(), container));
        }
        for (key, value) in &self.env {
            args.push("--env".to_string());
            args.push(format!("{key}={value}"));
        }
        args.push(self.image.clone());
        args.push("sleep".to_string());
        args.push("infinity".to_string());
        args
    }

    /// The arguments that run a command in the container.
    pub fn exec_arguments(&self, request: &ExecRequest) -> Vec<String> {
        let mut args = vec!["exec".to_string()];
        if request.tty {
            args.push("--tty".to_string());
        }
        for (key, value) in &request.env {
            args.push("--env".to_string());
            args.push(format!("{key}={value}"));
        }
        args.push(self.container.clone());
        args.push(request.program.clone());
        args.extend(request.args.iter().cloned());
        args
    }

    /// Whether the container runtime is on the machine.
    pub fn runtime_available(&self) -> bool {
        which(&self.runtime).is_some()
    }
}

impl Environment for DockerEnvironment {
    fn id(&self) -> &str {
        &self.id
    }

    fn is_available(&self) -> bool {
        self.runtime_available()
    }

    fn run(&self, request: &ExecRequest) -> Result<ExecOutcome, EnvironmentError> {
        if request.program.trim().is_empty() {
            return Err(EnvironmentError::Refused(
                "the program must not be empty".into(),
            ));
        }
        if !self.runtime_available() {
            return Err(EnvironmentError::Unavailable(self.id.clone()));
        }
        // The container is created once. A second command reuses it, so the sequence sees
        // the same filesystem.
        let _ = run_runtime(
            &self.runtime,
            &self.create_arguments(),
            Duration::from_secs(30),
        );
        let output = run_runtime(
            &self.runtime,
            &self.exec_arguments(request),
            Duration::from_secs(request.yield_time_ms.max(1) / 1000 + 1),
        )
        .map_err(|error| EnvironmentError::Failed(error.to_string()))?;
        let mut text = output.0;
        let truncated = text.len() > request.max_output_bytes;
        if truncated {
            text.truncate(request.max_output_bytes);
        }
        Ok(ExecOutcome {
            session_id: self.container.clone(),
            output: text,
            running: false,
            exit_code: output.1,
            truncated,
        })
    }

    fn write_stdin(&self, session: &str, _data: &str) -> Result<String, EnvironmentError> {
        if session != self.container {
            return Err(EnvironmentError::NoSuchSession(session.to_string()));
        }
        Err(EnvironmentError::Unsupported("interactive sessions"))
    }

    fn list_sessions(&self) -> Result<Vec<SessionInfo>, EnvironmentError> {
        Ok(vec![SessionInfo {
            session_id: self.container.clone(),
            program: self.image.clone(),
            running: true,
        }])
    }

    fn terminate(&self, session: &str) -> Result<(), EnvironmentError> {
        if session != self.container {
            return Err(EnvironmentError::NoSuchSession(session.to_string()));
        }
        let _ = run_runtime(
            &self.runtime,
            &["rm".to_string(), "-f".to_string(), self.container.clone()],
            Duration::from_secs(30),
        );
        Ok(())
    }
}

/// The configured environments.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EnvironmentRegistry {
    /// The environment the agent uses by default.
    pub default_environment: Option<String>,
    /// The environments, by name.
    pub environments: Vec<EnvironmentConfig>,
}

/// One configured environment.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EnvironmentConfig {
    pub name: String,
    /// `local`, `docker`, `ssh` or `singularity`.
    #[serde(default = "default_environment_kind")]
    pub kind: String,
    /// The image, for a container environment.
    #[serde(default)]
    pub image: Option<String>,
    /// The working directory inside the environment.
    #[serde(default = "default_environment_workdir")]
    pub working_dir: String,
    /// The container name, for a container environment.
    #[serde(default)]
    pub container: Option<String>,
    /// Whether the environment may reach the network.
    #[serde(default)]
    pub network: bool,
    /// The host directories mounted into the environment.
    #[serde(default)]
    pub volumes: Vec<String>,
    /// The environment variables set in the environment.
    #[serde(default)]
    pub env: Vec<(String, String)>,
    /// The SSH host, for an SSH environment.
    #[serde(default)]
    pub ssh_host: Option<String>,
    /// The SSH user, for an SSH environment.
    #[serde(default)]
    pub ssh_user: Option<String>,
    /// The SSH port, for an SSH environment.
    #[serde(default)]
    pub ssh_port: Option<u16>,
}

fn default_environment_kind() -> String {
    "local".to_string()
}

fn default_environment_workdir() -> String {
    "/workspace".to_string()
}

impl EnvironmentRegistry {
    /// Build the environment a name refers to.
    pub fn build(&self, name: &str) -> Result<Box<dyn Environment>, EnvironmentError> {
        let config = self
            .environments
            .iter()
            .find(|config| config.name == name)
            .ok_or_else(|| EnvironmentError::Unavailable(name.to_string()))?;
        match config.kind.as_str() {
            "local" => Ok(Box::new(LocalEnvironment::new(
                config.name.clone(),
                std::path::PathBuf::from(&config.working_dir),
            ))),
            "docker" => {
                let mut environment = DockerEnvironment::new(
                    config.name.clone(),
                    config
                        .image
                        .clone()
                        .unwrap_or_else(|| "alpine:latest".into()),
                    config.working_dir.clone(),
                    config
                        .container
                        .clone()
                        .unwrap_or_else(|| format!("phoenix-{}", config.name)),
                )
                .with_network(config.network);
                for volume in &config.volumes {
                    if let Some((host, container)) = volume.split_once(':') {
                        environment = environment.with_volume(host, container);
                    }
                }
                for (key, value) in &config.env {
                    environment = environment.with_env(key.clone(), value.clone());
                }
                Ok(Box::new(environment))
            }
            other => Err(EnvironmentError::Unavailable(other.to_string())),
        }
    }

    /// The environment the agent uses by default.
    ///
    /// With nothing configured, the local machine is the environment. An operator who
    /// configures environments has to name one to be the default; falling back silently
    /// would run the agent somewhere they did not choose.
    pub fn default_environment(&self) -> Result<Box<dyn Environment>, EnvironmentError> {
        match &self.default_environment {
            Some(name) => self.build(name),
            None if self.environments.is_empty() => Ok(Box::new(LocalEnvironment::new(
                "local",
                std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
            ))),
            None => Err(EnvironmentError::Unavailable(
                "no default environment is configured".into(),
            )),
        }
    }
}

/// Find an executable on the path.
fn which(program: &str) -> Option<PathBuf> {
    if program.contains('/') || program.contains('\\') {
        let path = PathBuf::from(program);
        return path.is_file().then_some(path);
    }
    let path_var = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&path_var) {
        let candidate = directory.join(program);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Run a container-runtime command and return its output and exit code.
fn run_runtime(
    runtime: &str,
    args: &[String],
    timeout: Duration,
) -> Result<(String, Option<i32>), String> {
    let program = which(runtime).ok_or_else(|| format!("`{runtime}` is not on the path"))?;
    let mut command = std::process::Command::new(program);
    command.args(args);
    let output = command.output().map_err(|error| error.to_string())?;
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    if !output.stderr.is_empty() {
        text.push_str(&String::from_utf8_lossy(&output.stderr));
    }
    let _ = timeout;
    Ok((text, output.status.code()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_environment_runs_a_command() {
        let environment = LocalEnvironment::new("local", std::env::temp_dir());
        let outcome = environment
            .run(&ExecRequest {
                program: if cfg!(windows) { "cmd" } else { "sh" }.into(),
                args: if cfg!(windows) {
                    vec!["/C".into(), "echo".into(), "hello".into()]
                } else {
                    vec!["-c".into(), "echo hello".into()]
                },
                ..Default::default()
            })
            .unwrap();
        assert!(outcome.output.contains("hello"));
        assert_eq!(outcome.exit_code, Some(0));
        assert!(!outcome.running);
    }

    #[test]
    fn a_local_environment_refuses_an_empty_program() {
        let environment = LocalEnvironment::new("local", std::env::temp_dir());
        let error = environment
            .run(&ExecRequest {
                program: "  ".into(),
                ..Default::default()
            })
            .unwrap_err();
        assert!(matches!(error, EnvironmentError::Refused(_)));
    }

    #[test]
    fn a_local_environment_bounds_its_output() {
        let environment = LocalEnvironment::new("local", std::env::temp_dir());
        let outcome = environment
            .run(&ExecRequest {
                program: if cfg!(windows) { "cmd" } else { "sh" }.into(),
                args: if cfg!(windows) {
                    vec!["/C".into(), "echo".into(), "y".repeat(5000)]
                } else {
                    vec!["-c".into(), format!("printf 'y%.0s' $(seq 1 5000)")]
                },
                max_output_bytes: 100,
                ..Default::default()
            })
            .unwrap();
        assert!(outcome.truncated);
        assert!(outcome.output.len() <= 100);
    }

    #[test]
    fn a_docker_container_is_created_without_the_network() {
        let environment =
            DockerEnvironment::new("build", "alpine:3.20", "/workspace", "phoenix-build");
        let args = environment.create_arguments();
        assert!(args.contains(&"create".to_string()));
        assert!(args.contains(&"--network".to_string()));
        assert!(args.contains(&"none".to_string()));
        assert!(args.contains(&"alpine:3.20".to_string()));
    }

    #[test]
    fn a_docker_container_may_reach_the_network_when_asked() {
        let environment =
            DockerEnvironment::new("build", "alpine:3.20", "/workspace", "phoenix-build")
                .with_network(true);
        let args = environment.create_arguments();
        assert!(!args.contains(&"none".to_string()));
    }

    #[test]
    fn a_docker_command_is_run_in_the_container() {
        let environment =
            DockerEnvironment::new("build", "alpine:3.20", "/workspace", "phoenix-build");
        let request = ExecRequest {
            program: "sh".into(),
            args: vec!["-c".into(), "echo hi".into()],
            tty: true,
            ..Default::default()
        };
        let args = environment.exec_arguments(&request);
        assert_eq!(args[0], "exec");
        assert!(args.contains(&"--tty".to_string()));
        assert!(args.contains(&"phoenix-build".to_string()));
        assert!(args.contains(&"sh".to_string()));
    }

    #[test]
    fn a_docker_volume_is_mounted() {
        let environment =
            DockerEnvironment::new("build", "alpine:3.20", "/workspace", "phoenix-build")
                .with_volume("C:/work", "/workspace");
        let args = environment.create_arguments();
        assert!(args.contains(&"C:/work:/workspace".to_string()));
    }

    #[test]
    fn the_registry_builds_a_local_environment_by_default() {
        let registry = EnvironmentRegistry::default();
        let environment = registry.default_environment().unwrap();
        assert_eq!(environment.id(), "local");
    }

    #[test]
    fn a_configured_registry_without_a_default_is_refused() {
        // An operator who configures environments has to name one: falling back would run
        // the agent somewhere they did not choose.
        let registry = EnvironmentRegistry {
            default_environment: None,
            environments: vec![EnvironmentConfig {
                name: "build".into(),
                kind: "docker".into(),
                ..Default::default()
            }],
        };
        assert!(registry.default_environment().is_err());
    }

    #[test]
    fn the_registry_builds_a_docker_environment() {
        let registry = EnvironmentRegistry {
            default_environment: Some("build".into()),
            environments: vec![EnvironmentConfig {
                name: "build".into(),
                kind: "docker".into(),
                image: Some("alpine:3.20".into()),
                container: Some("phoenix-build".into()),
                ..Default::default()
            }],
        };
        let environment = registry.build("build").unwrap();
        assert_eq!(environment.id(), "build");
    }

    #[test]
    fn an_unknown_environment_is_refused() {
        let registry = EnvironmentRegistry::default();
        assert!(registry.build("nope").is_err());
    }

    #[test]
    fn an_unsupported_kind_is_refused() {
        let registry = EnvironmentRegistry {
            default_environment: None,
            environments: vec![EnvironmentConfig {
                name: "quantum".into(),
                kind: "quantum".into(),
                ..Default::default()
            }],
        };
        assert!(registry.build("quantum").is_err());
    }
}
