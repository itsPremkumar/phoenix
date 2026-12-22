use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use async_trait::async_trait;
use phoenix_durable_core::{Ctx, ExecOutcome, ExecutionEnv, FileEntry, FileListing, HarnessError};
use tokio::io::AsyncReadExt;

const DEFAULT_MAX_OUTPUT_BYTES: usize = 256 * 1024;
/// How long a killed child gets to exit before the wait is abandoned.
const KILLED_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
/// How long the pipe readers get to finish after the child exits or is killed.
const DRAIN_GRACE: std::time::Duration = std::time::Duration::from_secs(2);
/// Safety net for a hung child process. Deliberately generous so a real
/// long-running command (a build, a full test suite) is not killed by the
/// default; callers that need a tighter bound pass their own value through
/// `ProcessEnv::new`, `ProcessEnv::shared_with_timeout` or
/// `ProcessEnvFactory::with_limits`.
pub const DEFAULT_EXEC_TIMEOUT_MS: u64 = 600_000;
const MAX_LIST_ENTRIES: usize = 10_000;

#[derive(Debug)]
pub struct ProcessEnv {
    env_id: String,
    root: PathBuf,
    cwd_hint: Option<String>,
    max_output_bytes: usize,
    exec_timeout_ms: u64,
}

impl ProcessEnv {
    pub fn new(
        root: impl Into<PathBuf>,
        cwd_hint: Option<String>,
        max_output_bytes: usize,
        exec_timeout_ms: u64,
    ) -> Self {
        Self {
            env_id: format!("process-{}", phoenix_durable_core::new_id()),
            root: root.into(),
            cwd_hint,
            max_output_bytes: max_output_bytes.max(1024),
            exec_timeout_ms: exec_timeout_ms.max(1_000),
        }
    }

    pub fn shared(root: impl Into<PathBuf>) -> Arc<Self> {
        Arc::new(Self::new(
            root,
            None,
            DEFAULT_MAX_OUTPUT_BYTES,
            DEFAULT_EXEC_TIMEOUT_MS,
        ))
    }

    /// A shared environment with an explicit execution deadline.
    pub fn shared_with_timeout(root: impl Into<PathBuf>, exec_timeout_ms: u64) -> Arc<Self> {
        Arc::new(Self::new(
            root,
            None,
            DEFAULT_MAX_OUTPUT_BYTES,
            exec_timeout_ms,
        ))
    }

    fn resolve(&self, path: &str) -> Result<PathBuf, HarnessError> {
        let candidate = Path::new(path);
        let joined = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            self.root.join(candidate)
        };
        let root_canon = self
            .root
            .canonicalize()
            .map_err(|e| HarnessError::NoEnvironment(format!("env root unavailable: {e}")))?;
        let resolved = if joined.exists() {
            joined
                .canonicalize()
                .map_err(|e| HarnessError::NoEnvironment(format!("path unavailable: {e}")))?
        } else {
            let mut existing = joined.clone();
            while !existing.exists() {
                existing = existing
                    .parent()
                    .ok_or_else(|| HarnessError::NoEnvironment("path escapes the jail".into()))?
                    .to_path_buf();
            }
            let existing = existing
                .canonicalize()
                .map_err(|e| HarnessError::NoEnvironment(format!("path unavailable: {e}")))?;
            let tail = joined
                .strip_prefix(&existing)
                .map_err(|_| HarnessError::NoEnvironment("path escapes the jail".into()))?;
            existing.join(tail)
        };
        if !resolved.starts_with(&root_canon) {
            return Err(HarnessError::NoEnvironment(format!(
                "path `{path}` escapes the environment jail"
            )));
        }
        Ok(resolved)
    }

    fn truncate(&self, bytes: &[u8]) -> (String, bool) {
        let truncated = bytes.len() > self.max_output_bytes;
        let cut = bytes.get(..self.max_output_bytes).unwrap_or(bytes);
        (String::from_utf8_lossy(cut).to_string(), truncated)
    }
}

#[async_trait]
impl ExecutionEnv for ProcessEnv {
    fn id(&self) -> &str {
        &self.env_id
    }

    async fn exec(
        &self,
        argv: Vec<String>,
        cwd: Option<String>,
        ctx: &Ctx,
    ) -> Result<ExecOutcome, HarnessError> {
        let Some(program) = argv.first().cloned() else {
            return Err(HarnessError::NoEnvironment("empty argv".into()));
        };
        let rest: Vec<String> = argv.iter().skip(1).cloned().collect();

        let workdir = self.resolve(
            cwd.or_else(|| self.cwd_hint.clone())
                .unwrap_or_default()
                .as_str(),
        )?;
        let mut command = tokio::process::Command::new(program);
        command
            .args(rest)
            .current_dir(&workdir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);

        let started = Instant::now();
        let mut child = command
            .spawn()
            .map_err(|e| HarnessError::NoEnvironment(format!("cannot spawn: {e}")))?;
        let stdout_sink = Arc::new(Mutex::new(Vec::new()));
        let stderr_sink = Arc::new(Mutex::new(Vec::new()));
        let mut stdout_task = tokio::spawn(drain(child.stdout.take(), Arc::clone(&stdout_sink)));
        let mut stderr_task = tokio::spawn(drain(child.stderr.take(), Arc::clone(&stderr_sink)));

        let mut timed_out = false;
        let deadline = tokio::time::sleep(std::time::Duration::from_millis(self.exec_timeout_ms));
        tokio::pin!(deadline);
        let status = tokio::select! {
            () = ctx.cancel.cancelled() => {
                drop(child.start_kill());
                stdout_task.abort();
                stderr_task.abort();
                return Err(HarnessError::Commit("process cancelled".into()));
            }
            () = &mut deadline => {
                // Only the direct child is killed; grandchildren it spawned can
                // outlive the deadline and hold the inherited pipes open. A
                // process-group kill would be the real fix (follow-up).
                timed_out = true;
                drop(child.start_kill());
                drop(tokio::time::timeout(KILLED_WAIT, child.wait()).await);
                None
            }
            result = child.wait() => Some(result
                .map_err(|e| HarnessError::NoEnvironment(format!("process failed: {e}")))?),
        };

        let drained = tokio::time::timeout(DRAIN_GRACE, async {
            drop((&mut stdout_task).await);
            drop((&mut stderr_task).await);
        })
        .await
        .is_ok();
        if !drained {
            stdout_task.abort();
            stderr_task.abort();
        }

        let stdout_bytes = take_sink(&stdout_sink);
        let stderr_bytes = take_sink(&stderr_sink);
        let (stdout, stdout_truncated) = self.truncate(&stdout_bytes);
        let (stderr, _) = self.truncate(&stderr_bytes);
        Ok(ExecOutcome {
            stdout,
            stderr,
            exit_code: status.and_then(|status| status.code()),
            truncated: stdout_truncated,
            timed_out,
            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        })
    }

    async fn read_file(&self, path: &str, _ctx: &Ctx) -> Result<Vec<u8>, HarnessError> {
        let resolved = self.resolve(path)?;
        tokio::fs::read(&resolved)
            .await
            .map_err(|e| HarnessError::NoEnvironment(format!("cannot read `{path}`: {e}")))
    }

    async fn write_file(&self, path: &str, bytes: &[u8], _ctx: &Ctx) -> Result<(), HarnessError> {
        let resolved = self.resolve(path)?;
        if let Some(parent) = resolved.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| HarnessError::NoEnvironment(format!("cannot create parent: {e}")))?;
        }
        tokio::fs::write(&resolved, bytes)
            .await
            .map_err(|e| HarnessError::NoEnvironment(format!("cannot write `{path}`: {e}")))
    }

    async fn list_files(&self, root: &str, _ctx: &Ctx) -> Result<FileListing, HarnessError> {
        let resolved = self.resolve(root)?;
        let gitignore = load_gitignore(&resolved);
        let mut entries = Vec::new();
        let mut truncated = false;
        let walker = walkdir::WalkDir::new(&resolved)
            .follow_links(false)
            .max_depth(16);
        for item in walker {
            let Ok(item) = item else {
                continue;
            };
            if item.depth() == 0 {
                continue;
            }
            let rel = item
                .path()
                .strip_prefix(&resolved)
                .unwrap_or(item.path())
                .to_string_lossy()
                .replace('\\', "/");
            let is_dir = item.file_type().is_dir();
            let name = item.file_name().to_string_lossy().to_string();
            if !is_dir && name.starts_with('.') {
                continue;
            }
            if is_dir && (name == ".git" || name == "target" || name == "node_modules") {
                continue;
            }
            if gitignore.matches(&rel) {
                continue;
            }
            if entries.len() >= MAX_LIST_ENTRIES {
                truncated = true;
                break;
            }
            entries.push(FileEntry {
                path: rel,
                is_dir,
                size: item.metadata().ok().filter(|_| !is_dir).map(|m| m.len()),
            });
        }
        Ok(FileListing { entries, truncated })
    }

    async fn cleanup(&self, _ctx: &Ctx) {}
}

struct GitIgnore {
    patterns: Vec<String>,
}

impl GitIgnore {
    fn matches(&self, rel: &str) -> bool {
        self.patterns.iter().any(|pattern| {
            rel == pattern
                || rel.starts_with(&format!("{pattern}/"))
                || rel.ends_with(pattern)
                    && rel
                        .strip_suffix(pattern)
                        .is_some_and(|prefix| prefix.ends_with('/'))
        })
    }
}

fn load_gitignore(dir: &Path) -> GitIgnore {
    let mut patterns = Vec::new();
    let ignore_file = dir.join(".gitignore");
    if let Ok(content) = std::fs::read_to_string(&ignore_file) {
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
                continue;
            }
            let pattern = line
                .trim_start_matches('/')
                .trim_end_matches('/')
                .to_string();
            if !pattern.is_empty() {
                patterns.push(pattern);
            }
        }
    }
    GitIgnore { patterns }
}

/// Reads `stream` to the end, appending into `sink` so the caller can still
/// take the bytes collected so far if the task is aborted or the pipe stalls.
async fn drain<R>(stream: Option<R>, sink: Arc<Mutex<Vec<u8>>>)
where
    R: tokio::io::AsyncRead + Unpin,
{
    let Some(mut stream) = stream else {
        return;
    };
    let mut chunk = [0u8; 8192];
    loop {
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                let mut guard = sink
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard.extend_from_slice(chunk.get(..read).unwrap_or_default());
            }
        }
    }
}

fn take_sink(sink: &Arc<Mutex<Vec<u8>>>) -> Vec<u8> {
    let mut guard = sink
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    std::mem::take(&mut *guard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_keeps_short_output_and_cuts_long_output() {
        let env = ProcessEnv::new(".", None, 1024, 1_000);
        let (text, truncated) = env.truncate(b"short");
        assert_eq!(text, "short");
        assert!(!truncated);

        let long = "x".repeat(2_000);
        let (text, truncated) = env.truncate(long.as_bytes());
        assert_eq!(text.len(), 1024);
        assert!(truncated);
    }

    fn sleeper_argv() -> Vec<String> {
        if cfg!(windows) {
            vec![
                "cmd".to_string(),
                "/c".to_string(),
                "echo started> marker.txt & ping -n 11 127.0.0.1 >nul & echo finished>> marker.txt"
                    .to_string(),
            ]
        } else {
            vec![
                "sh".to_string(),
                "-c".to_string(),
                "echo started > marker.txt; sleep 10; echo finished >> marker.txt".to_string(),
            ]
        }
    }

    #[tokio::test]
    async fn a_timed_out_command_is_killed_and_reported() {
        let root = tempfile::tempdir().unwrap();
        let env = ProcessEnv::new(root.path(), None, 64 * 1024, 1_000);
        let started = Instant::now();
        let outcome = env
            .exec(sleeper_argv(), None, &Ctx::background())
            .await
            .unwrap();
        assert!(outcome.timed_out, "the deadline must be reported");
        assert_eq!(outcome.exit_code, None);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "the 1s timeout must fire promptly, took {:?}",
            started.elapsed()
        );

        let marker = || std::fs::read_to_string(root.path().join("marker.txt")).unwrap_or_default();
        assert!(
            marker().contains("started"),
            "the child must have run: {}",
            marker()
        );
        // The child needs 10s to write `finished`; 2s after the timeout is far
        // too early for a live child, so the absence is not a race.
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        assert!(
            !marker().contains("finished"),
            "the child must be gone, but it finished: {}",
            marker()
        );
    }

    #[tokio::test]
    async fn a_timed_out_command_keeps_the_output_it_produced() {
        let root = tempfile::tempdir().unwrap();
        let env = ProcessEnv::new(root.path(), None, 64 * 1024, 1_000);
        let argv = if cfg!(windows) {
            vec![
                "cmd".to_string(),
                "/c".to_string(),
                "echo partial line & ping -n 11 127.0.0.1 >nul".to_string(),
            ]
        } else {
            vec![
                "sh".to_string(),
                "-c".to_string(),
                "echo partial line; sleep 10".to_string(),
            ]
        };
        let outcome = env.exec(argv, None, &Ctx::background()).await.unwrap();
        assert!(outcome.timed_out, "the deadline must be reported");
        assert!(
            outcome.stdout.contains("partial line"),
            "the output produced before the kill must survive: {:?}",
            outcome.stdout
        );
    }
}
