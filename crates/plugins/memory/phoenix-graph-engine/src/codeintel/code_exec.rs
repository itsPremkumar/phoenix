use std::path::{Path, PathBuf};
use std::time::Duration;

use phoenix_core::{RiskLevel, ToolSpec};
use serde_json::{json, Value};

pub const EXECUTE_CODE_TOOL: &str = "execute_code";

pub const SHELL_ENV_ALLOWLIST: &[&str] = &[
    "PATH", "HOME", "USER", "LOGNAME", "SHELL", "TERM", "LANG", "LC_ALL", "LC_CTYPE", "TMPDIR",
    "TEMP", "TMP",
];

pub const MAX_CODE_BYTES: usize = 128 * 1024;

pub const DEFAULT_TIMEOUT_MS: u64 = 30_000;

pub const MAX_OUTPUT_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Python,
    Node,
}

impl Language {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "python" | "python3" | "py" => Some(Self::Python),
            "node" | "nodejs" | "javascript" | "js" => Some(Self::Node),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Python => "py",
            Self::Node => "js",
        }
    }
}

#[derive(Debug, Clone)]
pub struct KernelConfig {
    pub python: String,
    pub node: String,
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
}

impl Default for KernelConfig {
    fn default() -> Self {
        Self {
            python: if cfg!(windows) { "python" } else { "python3" }.into(),
            node: "node".into(),
            timeout_ms: DEFAULT_TIMEOUT_MS,
            max_output_bytes: MAX_OUTPUT_BYTES,
        }
    }
}

impl KernelConfig {
    fn program(&self, language: Language) -> &str {
        match language {
            Language::Python => &self.python,
            Language::Node => &self.node,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeRun {
    pub output: String,
    pub exit_code: Option<i32>,
    pub truncated: bool,
    pub duration_ms: u64,
}

pub fn spec() -> ToolSpec {
    ToolSpec::new(
        EXECUTE_CODE_TOOL,
        "Run a short program in a fresh Python or Node process and return its output. Each call is a new process: state does not persist between calls. The working directory is the workspace root (or `cwd`). Use it for calculations, data transforms and scripted checks; use the shell tools for long-running or interactive commands.",
        json!({"type":"object","properties":{
            "code":{"type":"string","maxLength":131072,"description":"The program text"},
            "language":{"type":"string","enum":["python","node"],"description":"The interpreter; defaults to python"},
            "cwd":{"type":"string","description":"Optional workspace-relative working directory"},
            "timeout_ms":{"type":"integer","minimum":100,"maximum":120000,"description":"How long the program may run; defaults to 30000"}
        },"required":["code"],"additionalProperties":false}),
        RiskLevel::Destructive,
    )
    .with_timeout_ms(125_000)
    .with_max_output_bytes(MAX_OUTPUT_BYTES)
    .with_categories(&["code", "process"])
}

pub async fn run(
    root: &Path,
    config: &KernelConfig,
    code: &str,
    language: Language,
    timeout_ms: Option<u64>,
    cwd: Option<&str>,
) -> Result<CodeRun, String> {
    if code.trim().is_empty() {
        return Err("`code` must not be empty".into());
    }
    if code.len() > MAX_CODE_BYTES {
        return Err(format!("`code` must be at most {MAX_CODE_BYTES} bytes"));
    }
    let program = config.program(language).to_string();
    if program_on_path(&program).is_none() {
        return Err(format!(
            "the {language:?} interpreter `{program}` is not on the path; set the interpreter in [tools]"
        ));
    }
    let working_dir = match cwd {
        Some(cwd) => {
            // Canonicalize both sides so `..`, absolute paths and symlinks
            // cannot escape the workspace root.
            let canonical_root = std::fs::canonicalize(root)
                .map_err(|error| format!("could not resolve the workspace root: {error}"))?;
            let candidate = if std::path::Path::new(cwd).is_absolute() {
                std::path::PathBuf::from(cwd)
            } else {
                canonical_root.join(cwd)
            };
            let resolved = std::fs::canonicalize(&candidate).map_err(|_| {
                format!("`cwd` is not a directory inside the workspace: {cwd}")
            })?;
            if !resolved.starts_with(&canonical_root) {
                return Err(format!(
                    "`cwd` escapes the workspace: {cwd}"
                ));
            }
            resolved
        }
        None => root.to_path_buf(),
    };
    let directory = root.join(".phoenix").join("exec");
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("could not create the code directory: {error}"))?;
    let path = directory.join(format!(
        "code-{}.{}",
        uuid::Uuid::new_v4(),
        language.extension()
    ));
    std::fs::write(&path, code).map_err(|error| format!("could not write the program: {error}"))?;
    let timeout =
        Duration::from_millis(timeout_ms.unwrap_or(config.timeout_ms).clamp(100, 120_000));
    let started = std::time::Instant::now();
    let result = run_program(
        &program,
        &path,
        &working_dir,
        config.max_output_bytes,
        timeout,
    )
    .await;
    let _ = std::fs::remove_file(&path);
    let mut run = result?;
    run.duration_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
    Ok(run)
}

async fn run_program(
    program: &str,
    path: &Path,
    working_dir: &Path,
    max_output_bytes: usize,
    timeout: Duration,
) -> Result<CodeRun, String> {
    let mut command = tokio::process::Command::new(program);
    command
        .arg(path)
        .current_dir(working_dir)
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    command.env_clear();
    for key in SHELL_ENV_ALLOWLIST {
        if let Ok(value) = std::env::var(key) {
            command.env(key, value);
        }
    }
    let child = command
        .spawn()
        .map_err(|error| format!("could not start `{program}`: {error}"))?;
    let output = match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => return Err(format!("`{program}` failed: {error}")),
        Err(_) => {
            return Err(format!(
                "the program timed out after {} ms",
                timeout.as_millis()
            ));
        }
    };
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    if !output.stderr.is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&String::from_utf8_lossy(&output.stderr));
    }
    let truncated = text.len() > max_output_bytes;
    if truncated {
        text.truncate(max_output_bytes);
    }
    Ok(CodeRun {
        output: text,
        exit_code: output.status.code(),
        truncated,
        duration_ms: 0,
    })
}

pub fn program_on_path(program: &str) -> Option<PathBuf> {
    let candidate = PathBuf::from(program);
    if candidate.components().count() > 1 {
        return candidate.is_file().then_some(candidate);
    }
    let path_var = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&path_var) {
        for extension in executable_extensions() {
            let candidate = directory.join(format!("{program}{extension}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn executable_extensions() -> &'static [&'static str] {
    if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    }
}

pub fn render(run: &CodeRun) -> (String, Value) {
    let mut text = run.output.clone();
    if text.is_empty() {
        text = "(no output)".into();
    }
    if let Some(code) = run.exit_code {
        if code != 0 {
            text.push_str(&format!("\n[exit code {code}]"));
        }
    }
    let structured = json!({
        "output": run.output,
        "exit_code": run.exit_code,
        "truncated": run.truncated,
        "duration_ms": run.duration_ms,
    });
    (text, structured)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_root() -> tempfile::TempDir {
        tempfile::tempdir().expect("a temporary workspace")
    }

    #[test]
    fn the_spec_is_opt_in_and_destructive() {
        let spec = spec();
        assert_eq!(spec.name, EXECUTE_CODE_TOOL);
        assert_eq!(spec.risk, RiskLevel::Destructive);
        assert_eq!(spec.input_schema["required"], json!(["code"]));
    }

    #[test]
    fn a_language_alias_is_accepted() {
        assert_eq!(Language::parse("py"), Some(Language::Python));
        assert_eq!(Language::parse("JavaScript"), Some(Language::Node));
        assert_eq!(Language::parse("ruby"), None);
    }

    #[tokio::test]
    async fn empty_code_is_refused() {
        let root = temporary_root();
        let error = run(
            root.path(),
            &KernelConfig::default(),
            "  ",
            Language::Python,
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(error.contains("must not be empty"));
    }

    #[tokio::test]
    async fn an_unknown_cwd_is_refused() {
        let root = temporary_root();
        if program_on_path("node").is_none() {
            return;
        }
        let error = run(
            root.path(),
            &KernelConfig::default(),
            "console.log(1)",
            Language::Node,
            None,
            Some("does-not-exist"),
        )
        .await
        .unwrap_err();
        assert!(error.contains("not a directory"));
    }

    #[tokio::test]
    async fn node_code_runs_and_its_output_comes_back() {
        if program_on_path("node").is_none() {
            return;
        }
        let root = temporary_root();
        let run = run(
            root.path(),
            &KernelConfig::default(),
            r#"console.log("hello from node")"#,
            Language::Node,
            None,
            None,
        )
        .await
        .unwrap();
        assert!(run.output.contains("hello from node"), "{}", run.output);
        assert_eq!(run.exit_code, Some(0));
        assert!(!run.truncated);
    }

    #[tokio::test]
    async fn python_code_runs_when_the_interpreter_is_present() {
        let config = KernelConfig::default();
        if program_on_path(&config.python).is_none() {
            return;
        }
        let root = temporary_root();
        let run = run(
            root.path(),
            &config,
            "print(6 * 7)",
            Language::Python,
            None,
            None,
        )
        .await
        .unwrap();
        assert!(run.output.contains("42"), "{}", run.output);
        assert_eq!(run.exit_code, Some(0));
    }

    #[tokio::test]
    async fn a_non_zero_exit_is_reported() {
        if program_on_path("node").is_none() {
            return;
        }
        let root = temporary_root();
        let run = run(
            root.path(),
            &KernelConfig::default(),
            r#"console.error("bad"); process.exit(3)"#,
            Language::Node,
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(run.exit_code, Some(3));
        assert!(run.output.contains("bad"));
        let (rendered, structured) = render(&run);
        assert!(rendered.contains("[exit code 3]"));
        assert_eq!(structured["exit_code"], 3);
    }

    #[tokio::test]
    async fn a_program_that_runs_too_long_is_killed() {
        if program_on_path("node").is_none() {
            return;
        }
        let root = temporary_root();
        let error = run(
            root.path(),
            &KernelConfig::default(),
            "setTimeout(() => {}, 60_000)",
            Language::Node,
            Some(100),
            None,
        )
        .await
        .unwrap_err();
        assert!(error.contains("timed out"), "{error}");
    }

    #[tokio::test]
    async fn the_output_is_bounded() {
        if program_on_path("node").is_none() {
            return;
        }
        let root = temporary_root();
        let mut config = KernelConfig::default();
        config.max_output_bytes = 64;
        let run = run(
            root.path(),
            &config,
            r#"console.log("y".repeat(10_000))"#,
            Language::Node,
            None,
            None,
        )
        .await
        .unwrap();
        assert!(run.truncated);
        assert!(run.output.len() <= 64);
    }

    #[tokio::test]
    async fn the_program_file_is_removed() {
        if program_on_path("node").is_none() {
            return;
        }
        let root = temporary_root();
        run(
            root.path(),
            &KernelConfig::default(),
            "console.log(1)",
            Language::Node,
            None,
            None,
        )
        .await
        .unwrap();
        let directory = root.path().join(".phoenix").join("exec");
        let leftovers: Vec<_> = std::fs::read_dir(directory)
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert!(leftovers.is_empty());
    }

    #[tokio::test]
    async fn a_missing_interpreter_is_reported_by_name() {
        let root = temporary_root();
        let config = KernelConfig {
            python: "definitely-not-a-python".into(),
            ..KernelConfig::default()
        };
        let error = run(
            root.path(),
            &config,
            "print(1)",
            Language::Python,
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(error.contains("definitely-not-a-python"));
    }
}
