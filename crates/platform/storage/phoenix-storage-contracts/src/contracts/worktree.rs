use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum WorktreeStatus {
    Provisioned,
    Active,
    Ready,
    Integrated,
    Conflict,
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
    pub fn parse(value: &str) -> Self {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Worktree {
    pub record_id: String,
    pub scope_id: String,
    pub base_branch: String,
    pub branch: String,
    pub path: String,
    pub assignee: Option<String>,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChangedFile {
    pub record_id: String,
    pub worktree_id: String,
    pub path: String,
    pub change: String,
    pub conflicted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntegrationReport {
    pub record_id: String,
    pub worktree_id: String,
    pub outcome: String,
    pub files_integrated: i64,
    pub conflicts: i64,
    pub summary: String,
    pub created_at: String,
}

#[async_trait]
pub trait WorktreeRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn WorktreeRepository>;
    async fn provision(
        &self,
        scope_id: &str,
        base_branch: &str,
        branch: &str,
        path: &str,
        assignee: Option<&str>,
    ) -> Result<Worktree>;
    async fn assign(&self, worktree_id: &str, assignee: &str) -> Result<Worktree>;
    async fn set_status(&self, worktree_id: &str, status: WorktreeStatus) -> Result<Worktree>;
    async fn record_changes(
        &self,
        worktree_id: &str,
        changes: &[ChangedFileInput],
    ) -> Result<Vec<ChangedFile>>;
    async fn set_conflict(
        &self,
        worktree_id: &str,
        path: &str,
        conflicted: bool,
    ) -> Result<Option<ChangedFile>>;
    async fn integrate(
        &self,
        worktree_id: &str,
        outcome: &str,
        summary: &str,
    ) -> Result<IntegrationReport>;
    async fn get_worktree(&self, worktree_id: &str) -> Result<Option<Worktree>>;
    /// `limit` is clamped by the implementation; `offset` skips that many rows.
    async fn list_worktrees(
        &self,
        scope_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<Worktree>>;
    async fn list_changes(
        &self,
        worktree_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<ChangedFile>>;
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChangedFileInput {
    pub path: String,
    pub change: String,
    #[serde(default)]
    pub conflicted: bool,
}

impl Worktree {
    pub fn conflict_count(changes: &[ChangedFile]) -> i64 {
        changes.iter().filter(|c| c.conflicted).count() as i64
    }
}

pub fn is_valid_outcome(outcome: &str) -> bool {
    matches!(outcome, "clean" | "conflicts" | "aborted")
}

pub fn is_valid_change(change: &str) -> bool {
    matches!(change, "added" | "modified" | "deleted" | "renamed")
}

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
