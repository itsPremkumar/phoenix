//! Isolated worktrees and integration.
//!
//! Long-running or risky work is assigned to an isolated git worktree. Phoenix
//! tracks the assignment, the files the work claims to have changed, any
//! conflicts discovered on integration, and the final integration report so the
//! operator can review and merge with confidence.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Lifecycle of a worktree assignment.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum WorktreeStatus {
    /// Worktree created, work not started.
    Provisioned,
    /// Work in progress.
    Active,
    /// Work finished, pending integration.
    Ready,
    /// Integrated into the base branch.
    Integrated,
    /// Conflict detected; needs operator resolution.
    Conflict,
    /// Abandoned/cleaned up.
    Discarded,
}

impl WorktreeStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Provisioned => "provisioned",
            Self::Active => "active",
            Self::Ready => "ready",
            Self::Integrated => "integrated",
            Self::Conflict => "conflict",
            Self::Discarded => "discarded",
        }
    }
    pub fn from_str(value: &str) -> Self {
        match value {
            "active" => Self::Active,
            "ready" => Self::Ready,
            "integrated" => Self::Integrated,
            "conflict" => Self::Conflict,
            "discarded" => Self::Discarded,
            _ => Self::Provisioned,
        }
    }
}

/// A tracked worktree assignment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Worktree {
    /// Phoenix record id (`worktree:<uuid>`).
    pub record_id: String,
    /// Owning goal or run id.
    pub scope_id: String,
    /// Base branch the worktree was forked from.
    pub base_branch: String,
    /// Worktree branch name.
    pub branch: String,
    /// Absolute path to the worktree on disk.
    pub path: String,
    /// Agent/bot assigned to the work.
    pub assignee: Option<String>,
    /// Current status.
    pub status: String,
    /// ISO timestamp.
    pub created_at: String,
}

/// A changed file recorded by the work, with conflict state.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChangedFile {
    /// Phoenix record id (`worktree_change:<uuid>`).
    pub record_id: String,
    /// Owning worktree id.
    pub worktree_id: String,
    /// Repository-relative path.
    pub path: String,
    /// `added` | `modified` | `deleted` | `renamed`.
    pub change: String,
    /// True if this file conflicts with the base branch on integration.
    pub conflicted: bool,
}

/// Final integration outcome.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntegrationReport {
    /// Phoenix record id (`worktree_integration:<uuid>`).
    pub record_id: String,
    /// Owning worktree id.
    pub worktree_id: String,
    /// `clean` | `conflicts` | `aborted`.
    pub outcome: String,
    /// Number of files integrated.
    pub files_integrated: i64,
    /// Number of conflicts.
    pub conflicts: i64,
    /// Human-readable summary.
    pub summary: String,
    /// ISO timestamp.
    pub created_at: String,
}

/// Owner-bound worktree tracking and integration.
#[async_trait]
pub trait WorktreeRepository: Send + Sync {
    /// Return an owner-scoped view of this repository.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn WorktreeRepository>;

    /// Provision a worktree for a scope.
    async fn provision(
        &self,
        scope_id: &str,
        base_branch: &str,
        branch: &str,
        path: &str,
        assignee: Option<&str>,
    ) -> Result<Worktree>;

    /// Assign (or reassign) the agent working the worktree.
    async fn assign(&self, worktree_id: &str, assignee: &str) -> Result<Worktree>;

    /// Move a worktree to a new status.
    async fn set_status(&self, worktree_id: &str, status: WorktreeStatus) -> Result<Worktree>;

    /// Record changed files discovered in the worktree.
    async fn record_changes(
        &self,
        worktree_id: &str,
        changes: &[ChangedFileInput],
    ) -> Result<Vec<ChangedFile>>;

    /// Mark a file conflicted (or clear the flag).
    async fn set_conflict(
        &self,
        worktree_id: &str,
        path: &str,
        conflicted: bool,
    ) -> Result<Option<ChangedFile>>;

    /// Finalise integration with a report.
    async fn integrate(
        &self,
        worktree_id: &str,
        outcome: &str,
        summary: &str,
    ) -> Result<IntegrationReport>;

    /// Fetch a worktree.
    async fn get_worktree(&self, worktree_id: &str) -> Result<Option<Worktree>>;

    /// List worktrees for a scope.
    async fn list_worktrees(&self, scope_id: &str) -> Result<Vec<Worktree>>;

    /// List changed files for a worktree.
    async fn list_changes(&self, worktree_id: &str) -> Result<Vec<ChangedFile>>;
}

/// Input for [`WorktreeRepository::record_changes`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChangedFileInput {
    pub path: String,
    pub change: String,
    #[serde(default)]
    pub conflicted: bool,
}

impl Worktree {
    /// Count how many of the supplied changed files are conflicted.
    pub fn conflict_count(changes: &[ChangedFile]) -> i64 {
        changes.iter().filter(|c| c.conflicted).count() as i64
    }
}

/// Validate an integration outcome string.
pub fn is_valid_outcome(outcome: &str) -> bool {
    matches!(outcome, "clean" | "conflicts" | "aborted")
}

/// Validate a change-type string.
pub fn is_valid_change(change: &str) -> bool {
    matches!(change, "added" | "modified" | "deleted" | "renamed")
}

/// Guard used before persisting worktree metadata.
pub fn validate_worktree(
    scope_id: &str,
    base_branch: &str,
    branch: &str,
    path: &str,
) -> Result<()> {
    if scope_id.trim().is_empty()
        || base_branch.trim().is_empty()
        || branch.trim().is_empty()
        || path.trim().is_empty()
    {
        return Err(PhoenixError::Invalid(
            "worktree requires scope_id, base_branch, branch and path".into(),
        ));
    }
    Ok(())
}
