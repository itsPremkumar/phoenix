//! Git Worktree and Isolated Workspace Directory Manager.

use std::path::PathBuf;
use std::process::Command;
use tracing::{info, warn};

#[derive(Debug, Clone)]
pub struct WorktreeManager {
    base_work_dir: PathBuf,
    repo_root: PathBuf,
}

impl WorktreeManager {
    /// Plan an isolated location without filesystem or Git side effects. The
    /// production host verifies and prepares it after durable assignment admission.
    pub fn planned_worktree_path(&self, ticket_slug: &str) -> Result<PathBuf, String> {
        if ticket_slug.is_empty()
            || ticket_slug.len() > 128
            || !ticket_slug
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err("worktree slug must be bounded ASCII without path separators".into());
        }
        let base = if self.base_work_dir.is_absolute() {
            self.base_work_dir.clone()
        } else {
            self.repo_root.join(&self.base_work_dir)
        };
        Ok(base.join(ticket_slug))
    }

    pub fn repo_root(&self) -> &std::path::Path {
        &self.repo_root
    }

    pub fn new(repo_root: impl Into<PathBuf>, base_work_dir: impl Into<PathBuf>) -> Self {
        Self {
            repo_root: repo_root.into(),
            base_work_dir: base_work_dir.into(),
        }
    }

    /// Prepares an isolated worktree directory for a ticket.
    /// E.g. `<base_work_dir>/<ticket_slug>`.
    pub fn prepare_worktree(&self, ticket_slug: &str) -> Result<PathBuf, String> {
        let worktree_path = self.base_work_dir.join(ticket_slug);
        if worktree_path.exists() {
            info!(path = ?worktree_path, "worktree directory already exists, reusing");
            return Ok(worktree_path);
        }

        std::fs::create_dir_all(&self.base_work_dir)
            .map_err(|e| format!("failed to create base work directory: {e}"))?;

        let branch_name = format!("superagent/{}", ticket_slug);

        info!(path = ?worktree_path, branch = %branch_name, "creating isolated git worktree");

        // Execute: git worktree add <path> -b <branch>
        let output = Command::new("git")
            .current_dir(&self.repo_root)
            .args([
                "worktree",
                "add",
                "-B",
                &branch_name,
                worktree_path.to_str().unwrap_or_default(),
            ])
            .output()
            .map_err(|e| format!("failed to spawn git worktree command: {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            warn!(stderr = %stderr, "git worktree add failed, creating standalone directory fallback");
            std::fs::create_dir_all(&worktree_path)
                .map_err(|e| format!("failed to create fallback directory: {e}"))?;
        }

        Ok(worktree_path)
    }

    /// Cleans up and prunes a worktree when a ticket completes.
    pub fn cleanup_worktree(&self, ticket_slug: &str) -> Result<(), String> {
        let worktree_path = self.base_work_dir.join(ticket_slug);
        if !worktree_path.exists() {
            return Ok(());
        }

        info!(path = ?worktree_path, "cleaning up git worktree");

        let _ = Command::new("git")
            .current_dir(&self.repo_root)
            .args([
                "worktree",
                "remove",
                "--force",
                worktree_path.to_str().unwrap_or_default(),
            ])
            .output();

        let _ = Command::new("git")
            .current_dir(&self.repo_root)
            .args(["worktree", "prune"])
            .output();

        if worktree_path.exists() {
            let _ = std::fs::remove_dir_all(&worktree_path);
        }

        Ok(())
    }
}
