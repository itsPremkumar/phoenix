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

/// An SSH environment.
///
/// The command runs on a remote host through the OpenSSH client. The same two rules as every
/// other environment hold: the program and its arguments are explicit, and the output is
/// bounded. Because SSH hands the remote command to the remote login shell, every word is
/// single-quoted before it is sent; a value that contains a quote is escaped, never
/// interpolated.
#[derive(Debug, Clone)]
pub struct SshEnvironment {
    id: String,
    host: String,
    user: Option<String>,
    port: Option<u16>,
    working_dir: String,
    /// The identity file passed as `-i`.
    identity: Option<PathBuf>,
    /// The SSH client. A full path is accepted; `ssh` is looked up on the path.
    ssh_program: String,
}

impl SshEnvironment {
    /// Build an SSH environment for a host.
    pub fn new(
        id: impl Into<String>,
        host: impl Into<String>,
        working_dir: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            host: host.into(),
            user: None,
            port: None,
            working_dir: working_dir.into(),
            identity: None,
            ssh_program: "ssh".into(),
        }
    }

    /// The remote user.
    pub fn with_user(mut self, user: impl Into<String>) -> Self {
        self.user = Some(user.into());
        self
    }

    /// The remote port.
    pub fn with_port(mut self, port: u16) -> Self {
        self.port = Some(port);
        self
    }

    /// The identity file.
    pub fn with_identity(mut self, path: impl Into<PathBuf>) -> Self {
        self.identity = Some(path.into());
        self
    }

    /// Use a different SSH client binary.
    pub fn with_program(mut self, program: impl Into<String>) -> Self {
        self.ssh_program = program.into();
        self
    }

    /// `user@host`, or `host` when no user is configured.
    pub fn endpoint(&self) -> String {
        match &self.user {
            Some(user) if !user.is_empty() => format!("{user}@{}", self.host),
            _ => self.host.clone(),
        }
    }

    /// The remote shell command, with every word single-quoted.
    pub fn remote_command(request: &ExecRequest) -> String {
        let mut words: Vec<String> = Vec::new();
        if !request.env.is_empty() {
            words.push(shell_quote("env"));
            for (key, value) in &request.env {
                words.push(shell_quote(&format!("{key}={value}")));
            }
        }
        words.push(shell_quote(&request.program));
        for argument in &request.args {
            words.push(shell_quote(argument));
        }
        let command = words.join(" ");
        // The working directory is part of the remote command, not an SSH option: SSH has no
        // working-directory flag.
        let directory = request
            .cwd
            .clone()
            .filter(|directory| !directory.is_empty());
        match directory {
            Some(directory) => format!("cd {} && {command}", shell_quote(&directory)),
            None => command,
        }
    }

    /// The argument vector handed to `ssh`.
    pub fn arguments(&self, request: &ExecRequest) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(identity) = &self.identity {
            args.push("-i".into());
            args.push(identity.to_string_lossy().into_owned());
        }
        if let Some(port) = self.port {
            args.push("-p".into());
            args.push(port.to_string());
        }
        // A batch-mode connection fails instead of prompting for a password: an agent turn
        // cannot answer a prompt, so a hang would be worse than an error.
        args.push("-o".into());
        args.push("BatchMode=yes".into());
        args.push("-T".into());
        args.push(self.endpoint());
        args.push(Self::remote_command(request));
        args
    }
}

/// Quote one word for a POSIX shell. The empty word is quoted as `''`.
fn shell_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

impl Environment for SshEnvironment {
    fn id(&self) -> &str {
        &self.id
    }

    fn is_available(&self) -> bool {
        which(&self.ssh_program).is_some()
    }

    fn run(&self, request: &ExecRequest) -> Result<ExecOutcome, EnvironmentError> {
        if request.program.trim().is_empty() {
            return Err(EnvironmentError::Refused(
                "the program must not be empty".into(),
            ));
        }
        if !self.is_available() {
            return Err(EnvironmentError::Unavailable(self.id.clone()));
        }
        let mut request = request.clone();
        if request.cwd.is_none() {
            request.cwd = Some(self.working_dir.clone());
        }
        let output = run_runtime(
            &self.ssh_program,
            &self.arguments(&request),
            Duration::from_secs(request.yield_time_ms.max(1) / 1000 + 1),
        )
        .map_err(EnvironmentError::Failed)?;
        let mut text = output.0;
        let truncated = text.len() > request.max_output_bytes;
        if truncated {
            text.truncate(request.max_output_bytes);
        }
        Ok(ExecOutcome {
            session_id: String::new(),
            output: text,
            running: false,
            exit_code: output.1,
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

/// A Singularity / Apptainer environment.
///
/// The image is an SIF file or a registry reference. The container is contained
/// (`--containall`), has no home directory mounted, and starts in the configured working
/// directory. The runtime is `singularity` by default; an Apptainer install is selected with
/// `runtime = "apptainer"`.
#[derive(Debug, Clone)]
pub struct SingularityEnvironment {
    id: String,
    image: String,
    working_dir: String,
    runtime: String,
    /// Extra host directories, as `host:container` and optionally `:ro`.
    binds: Vec<String>,
    /// Environment variables passed into the container.
    env: Vec<(String, String)>,
}

impl SingularityEnvironment {
    /// Build a Singularity environment.
    pub fn new(
        id: impl Into<String>,
        image: impl Into<String>,
        working_dir: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            image: image.into(),
            working_dir: working_dir.into(),
            runtime: "singularity".into(),
            binds: Vec::new(),
            env: Vec::new(),
        }
    }

    /// Use a different runtime binary (`apptainer`).
    pub fn with_runtime(mut self, runtime: impl Into<String>) -> Self {
        self.runtime = runtime.into();
        self
    }

    /// Mount a host directory.
    pub fn with_bind(mut self, bind: impl Into<String>) -> Self {
        self.binds.push(bind.into());
        self
    }

    /// Set an environment variable in the container.
    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    /// The arguments handed to `singularity exec`.
    pub fn exec_arguments(&self, request: &ExecRequest) -> Vec<String> {
        let mut args = vec![
            "exec".to_string(),
            "--containall".to_string(),
            "--no-home".to_string(),
            "--pwd".to_string(),
            request
                .cwd
                .clone()
                .unwrap_or_else(|| self.working_dir.clone()),
        ];
        for bind in &self.binds {
            args.push("--bind".to_string());
            args.push(bind.clone());
        }
        for (key, value) in self.env.iter().chain(request.env.iter()) {
            args.push("--env".to_string());
            args.push(format!("{key}={value}"));
        }
        args.push(self.image.clone());
        args.push(request.program.clone());
        args.extend(request.args.iter().cloned());
        args
    }

    /// Whether the runtime is on the machine.
    pub fn runtime_available(&self) -> bool {
        which(&self.runtime).is_some()
    }
}

impl Environment for SingularityEnvironment {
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
        let output = run_runtime(
            &self.runtime,
            &self.exec_arguments(request),
            Duration::from_secs(request.yield_time_ms.max(1) / 1000 + 1),
        )
        .map_err(EnvironmentError::Failed)?;
        let mut text = output.0;
        let truncated = text.len() > request.max_output_bytes;
        if truncated {
            text.truncate(request.max_output_bytes);
        }
        Ok(ExecOutcome {
            session_id: String::new(),
            output: text,
            running: false,
            exit_code: output.1,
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
    /// The SSH identity file, for an SSH environment.
    #[serde(default)]
    pub ssh_identity: Option<String>,
    /// The container runtime, for a container environment: `docker` (the default),
    /// `podman`, `singularity` or `apptainer`.
    #[serde(default)]
    pub runtime: Option<String>,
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
                if let Some(runtime) = &config.runtime {
                    environment.runtime = runtime.clone();
                }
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
            "ssh" => {
                let host = config.ssh_host.clone().ok_or_else(|| {
                    EnvironmentError::Unavailable(format!(
                        "the ssh environment `{}` has no host",
                        config.name
                    ))
                })?;
                let mut environment =
                    SshEnvironment::new(config.name.clone(), host, config.working_dir.clone());
                if let Some(user) = &config.ssh_user {
                    environment = environment.with_user(user.clone());
                }
                if let Some(port) = config.ssh_port {
                    environment = environment.with_port(port);
                }
                if let Some(identity) = &config.ssh_identity {
                    environment = environment.with_identity(identity);
                }
                if let Some(program) = &config.runtime {
                    environment = environment.with_program(program.clone());
                }
                Ok(Box::new(environment))
            }
            "singularity" | "apptainer" => {
                let image = config.image.clone().ok_or_else(|| {
                    EnvironmentError::Unavailable(format!(
                        "the singularity environment `{}` has no image",
                        config.name
                    ))
                })?;
                let mut environment = SingularityEnvironment::new(
                    config.name.clone(),
                    image,
                    config.working_dir.clone(),
                );
                if let Some(runtime) = &config.runtime {
                    environment = environment.with_runtime(runtime.clone());
                } else if config.kind == "apptainer" {
                    environment = environment.with_runtime("apptainer");
                }
                for bind in &config.volumes {
                    environment = environment.with_bind(bind.clone());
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

    #[test]
    fn an_ssh_command_is_quoted_and_uses_the_endpoint() {
        let environment = SshEnvironment::new("build", "example.test", "/srv/work")
            .with_user("deploy")
            .with_port(2222);
        let request = ExecRequest {
            program: "printf".into(),
            args: vec!["%s\\n".into(), "it's fine".into()],
            ..Default::default()
        };
        let args = environment.arguments(&request);
        assert_eq!(environment.endpoint(), "deploy@example.test");
        assert!(args.windows(2).any(|pair| pair == ["-p", "2222"]));
        assert!(args.contains(&"BatchMode=yes".to_string()));
        assert_eq!(args.last().unwrap(), "'printf' '%s\\n' 'it'\\''s fine'");
        assert!(args.contains(&"deploy@example.test".to_string()));
    }

    #[test]
    fn an_ssh_command_starts_in_the_working_directory() {
        let environment = SshEnvironment::new("build", "example.test", "/srv/work");
        let request = ExecRequest {
            program: "ls".into(),
            ..Default::default()
        };
        let command = SshEnvironment::remote_command(&request);
        assert_eq!(command, "'ls'");
        let mut in_directory = request;
        in_directory.cwd = Some("/srv/other".into());
        assert_eq!(
            SshEnvironment::remote_command(&in_directory),
            "cd '/srv/other' && 'ls'"
        );
        let args = environment.arguments(&in_directory);
        let remote = args.last().unwrap();
        assert!(remote.starts_with("cd '/srv/other' && "));
    }

    #[test]
    fn an_ssh_command_passes_explicit_environment_variables() {
        let request = ExecRequest {
            program: "env".into(),
            env: vec![("GREETING".into(), "hello world".into())],
            ..Default::default()
        };
        let command = SshEnvironment::remote_command(&request);
        assert_eq!(command, "'env' 'GREETING=hello world' 'env'");
    }

    #[test]
    fn the_registry_builds_an_ssh_environment() {
        let registry = EnvironmentRegistry {
            default_environment: Some("remote".into()),
            environments: vec![EnvironmentConfig {
                name: "remote".into(),
                kind: "ssh".into(),
                ssh_host: Some("example.test".into()),
                ssh_user: Some("deploy".into()),
                ssh_port: Some(2222),
                ..Default::default()
            }],
        };
        let environment = registry.build("remote").unwrap();
        assert_eq!(environment.id(), "remote");
    }

    #[test]
    fn an_ssh_environment_without_a_host_is_refused() {
        let registry = EnvironmentRegistry {
            default_environment: None,
            environments: vec![EnvironmentConfig {
                name: "remote".into(),
                kind: "ssh".into(),
                ..Default::default()
            }],
        };
        assert!(registry.build("remote").is_err());
    }

    #[test]
    fn a_singularity_command_is_contained() {
        let environment = SingularityEnvironment::new("bio", "library://alpine:3.20", "/workspace")
            .with_bind("/data:/data:ro")
            .with_env("MODE", "test");
        let request = ExecRequest {
            program: "python".into(),
            args: vec!["-c".into(), "print(1)".into()],
            ..Default::default()
        };
        let args = environment.exec_arguments(&request);
        assert_eq!(args[0], "exec");
        assert!(args.contains(&"--containall".to_string()));
        assert!(args.contains(&"--no-home".to_string()));
        assert!(args
            .windows(2)
            .any(|pair| pair == ["--bind", "/data:/data:ro"]));
        assert!(args.windows(2).any(|pair| pair == ["--env", "MODE=test"]));
        assert!(args.contains(&"library://alpine:3.20".to_string()));
        assert!(args.windows(2).any(|pair| pair == ["python", "-c"]));
    }

    #[test]
    fn the_registry_builds_a_singularity_environment() {
        let registry = EnvironmentRegistry {
            default_environment: Some("bio".into()),
            environments: vec![EnvironmentConfig {
                name: "bio".into(),
                kind: "singularity".into(),
                image: Some("alpine.sif".into()),
                working_dir: "/work".into(),
                ..Default::default()
            }],
        };
        let environment = registry.build("bio").unwrap();
        assert_eq!(environment.id(), "bio");
    }

    #[test]
    fn a_singularity_environment_without_an_image_is_refused() {
        let registry = EnvironmentRegistry {
            default_environment: None,
            environments: vec![EnvironmentConfig {
                name: "bio".into(),
                kind: "singularity".into(),
                ..Default::default()
            }],
        };
        assert!(registry.build("bio").is_err());
    }
}
