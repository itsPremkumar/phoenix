#![forbid(unsafe_code)]
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const DEFAULT_TIMEOUT_SECONDS: u64 = 120;

pub const DEFAULT_OUTPUT_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecRequest {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub tty: bool,
    pub yield_time_ms: u64,
    pub max_output_bytes: usize,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecOutcome {
    pub session_id: String,
    pub output: String,
    pub running: bool,
    pub exit_code: Option<i32>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub session_id: String,
    pub program: String,
    pub running: bool,
}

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

pub trait Environment: Send + Sync {
    fn id(&self) -> &str;

    fn run(&self, request: &ExecRequest) -> Result<ExecOutcome, EnvironmentError>;

    fn write_stdin(&self, session: &str, data: &str) -> Result<String, EnvironmentError>;

    fn list_sessions(&self) -> Result<Vec<SessionInfo>, EnvironmentError>;

    fn terminate(&self, session: &str) -> Result<(), EnvironmentError>;

    fn is_available(&self) -> bool {
        true
    }
}

#[derive(Debug, Clone)]
pub struct LocalEnvironment {
    id: String,
    working_dir: PathBuf,
}

impl LocalEnvironment {
    pub fn new(id: impl Into<String>, working_dir: impl Into<PathBuf>) -> Self {
        Self {
            id: id.into(),
            working_dir: working_dir.into(),
        }
    }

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

#[derive(Debug, Clone)]
pub struct DockerEnvironment {
    id: String,
    image: String,
    working_dir: String,
    container: String,
    network: bool,
    volumes: Vec<(PathBuf, String)>,
    env: Vec<(String, String)>,
    runtime: String,
}

impl DockerEnvironment {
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

    pub fn with_network(mut self, enabled: bool) -> Self {
        self.network = enabled;
        self
    }

    pub fn with_volume(mut self, host: impl Into<PathBuf>, container: impl Into<String>) -> Self {
        self.volumes.push((host.into(), container.into()));
        self
    }

    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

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

#[derive(Debug, Clone)]
pub struct SshEnvironment {
    id: String,
    host: String,
    user: Option<String>,
    port: Option<u16>,
    working_dir: String,
    identity: Option<PathBuf>,
    ssh_program: String,
}

impl SshEnvironment {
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

    pub fn with_user(mut self, user: impl Into<String>) -> Self {
        self.user = Some(user.into());
        self
    }

    pub fn with_port(mut self, port: u16) -> Self {
        self.port = Some(port);
        self
    }

    pub fn with_identity(mut self, path: impl Into<PathBuf>) -> Self {
        self.identity = Some(path.into());
        self
    }

    pub fn with_program(mut self, program: impl Into<String>) -> Self {
        self.ssh_program = program.into();
        self
    }

    pub fn endpoint(&self) -> String {
        match &self.user {
            Some(user) if !user.is_empty() => format!("{user}@{}", self.host),
            _ => self.host.clone(),
        }
    }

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
        let directory = request
            .cwd
            .clone()
            .filter(|directory| !directory.is_empty());
        match directory {
            Some(directory) => format!("cd {} && {command}", shell_quote(&directory)),
            None => command,
        }
    }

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
        args.push("-o".into());
        args.push("BatchMode=yes".into());
        args.push("-T".into());
        args.push(self.endpoint());
        args.push(Self::remote_command(request));
        args
    }
}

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

#[derive(Debug, Clone)]
pub struct SingularityEnvironment {
    id: String,
    image: String,
    working_dir: String,
    runtime: String,
    binds: Vec<String>,
    env: Vec<(String, String)>,
}

impl SingularityEnvironment {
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

    pub fn with_runtime(mut self, runtime: impl Into<String>) -> Self {
        self.runtime = runtime.into();
        self
    }

    pub fn with_bind(mut self, bind: impl Into<String>) -> Self {
        self.binds.push(bind.into());
        self
    }

    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EnvironmentRegistry {
    pub default_environment: Option<String>,
    pub environments: Vec<EnvironmentConfig>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EnvironmentConfig {
    pub name: String,
    #[serde(default = "default_environment_kind")]
    pub kind: String,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default = "default_environment_workdir")]
    pub working_dir: String,
    #[serde(default)]
    pub container: Option<String>,
    #[serde(default)]
    pub network: bool,
    #[serde(default)]
    pub volumes: Vec<String>,
    #[serde(default)]
    pub env: Vec<(String, String)>,
    #[serde(default)]
    pub ssh_host: Option<String>,
    #[serde(default)]
    pub ssh_user: Option<String>,
    #[serde(default)]
    pub ssh_port: Option<u16>,
    #[serde(default)]
    pub ssh_identity: Option<String>,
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
                    vec!["-c".into(), "printf 'y%.0s' $(seq 1 5000)".to_string()]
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
