//! `ProcessEnv` — the local execution environment (the `NodeExecutionEnv`
//! analog). Direct child processes with argv only (no shell), bounded output
//! capture, a path jail, and a gitignore-aware bounded directory listing.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use phoenix_durable_core::{Ctx, ExecOutcome, ExecutionEnv, FileEntry, FileListing, HarnessError};

const DEFAULT_MAX_OUTPUT_BYTES: usize = 256 * 1024;
const DEFAULT_EXEC_TIMEOUT_MS: u64 = 120_000;
const MAX_LIST_ENTRIES: usize = 10_000;

/// Local process environment rooted at a jail directory. Paths are resolved
/// against the jail and escapes are rejected — the cwd hint is *not* a
/// security boundary; jail/egress policy layers are.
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

    /// Resolve `path` against the jail; reject traversal outside it.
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
            // Not-yet-created paths: verify the deepest existing ancestor.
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

    fn truncate(&self, bytes: Vec<u8>) -> (String, bool) {
        let truncated = bytes.len() > self.max_output_bytes;
        let cut = if truncated {
            &bytes[..self.max_output_bytes]
        } else {
            &bytes[..]
        };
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
        let args: Vec<String> = argv.iter().skip(1).cloned().collect();

        let workdir = self.resolve(
            cwd.or_else(|| self.cwd_hint.clone())
                .unwrap_or_default()
                .as_str(),
        )?;
        let mut command = tokio::process::Command::new(program);
        command
            .args(args)
            .current_dir(&workdir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);

        let started = Instant::now();
        let child = command
            .spawn()
            .map_err(|e| HarnessError::NoEnvironment(format!("cannot spawn: {e}")))?;
        // `kill_on_drop(true)` means aborting the wait future kills the child.
        let waiter = tokio::spawn(child.wait_with_output());
        tokio::pin!(waiter);
        let output = tokio::select! {
            _ = ctx.cancel.cancelled() => {
                waiter.as_mut().abort();
                return Err(HarnessError::Commit("process cancelled".into()));
            }
            result = &mut waiter => result
                .map_err(|e| HarnessError::NoEnvironment(format!("process failed: {e}")))?
                .map_err(|e| HarnessError::NoEnvironment(format!("process failed: {e}")))?,
        };
        let (stdout, stdout_truncated) = self.truncate(output.stdout);
        let (stderr, _) = self.truncate(output.stderr);
        Ok(ExecOutcome {
            stdout,
            stderr,
            exit_code: output.status.code(),
            truncated: stdout_truncated,
            duration_ms: started.elapsed().as_millis() as u64,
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
            let item = match item {
                Ok(item) => item,
                Err(_) => continue,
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

    async fn cleanup(&self, _ctx: &Ctx) {
        // Nothing persistent to clean for the process env.
    }
}

/// Minimal `.gitignore` support: non-negated path prefixes and exact names.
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
                        .map(|prefix| prefix.ends_with('/'))
                        .unwrap_or(false)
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
