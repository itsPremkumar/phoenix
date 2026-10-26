//! Backend-neutral delegation route audit contract.
//!
//! Delegation v3 routes every `delegate_task` through a named backend, and the
//! route a child actually ran on is audit evidence: which backend selected it,
//! which provider/model/effort/tier it resolved to, whether it was refused, and
//! how long it ran. This repository persists that trail so an operator can answer
//! "what route did this child take?" after the fact, across restarts.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The lifecycle of one delegated task's route record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DelegationStatus {
    /// The route resolved and a child was started.
    Dispatched,
    /// The child finished and its answer was returned to the parent.
    Completed,
    /// The child stopped without an answer.
    Failed,
    /// The route refused the task; no child was started.
    Refused,
}

impl DelegationStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            DelegationStatus::Dispatched => "dispatched",
            DelegationStatus::Completed => "completed",
            DelegationStatus::Failed => "failed",
            DelegationStatus::Refused => "refused",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "dispatched" => DelegationStatus::Dispatched,
            "completed" => DelegationStatus::Completed,
            "failed" => DelegationStatus::Failed,
            "refused" => DelegationStatus::Refused,
            _ => return None,
        })
    }
}

/// One routed delegation: the audit row for a single delegated task.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DelegationRecord {
    /// The record id, assigned by the store on write.
    #[serde(default)]
    pub id: Option<String>,
    /// The parent run that issued the `delegate_task` call.
    pub run_id: String,
    /// The parent thread the run belongs to.
    pub thread_id: String,
    /// The child run, when one was started (absent for refused tasks).
    #[serde(default)]
    pub child_run_id: Option<String>,
    /// The backend that resolved the route.
    pub backend: String,
    /// The route's display label, when it carried one.
    #[serde(default)]
    pub label: Option<String>,
    /// The provider the route resolved to.
    #[serde(default)]
    pub provider: Option<String>,
    /// The model the route resolved to.
    #[serde(default)]
    pub model: Option<String>,
    /// The reasoning effort the route carried.
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    /// The service tier the route carried, as its display word.
    #[serde(default)]
    pub service_tier: Option<String>,
    /// The fallback chain the route resolved to.
    #[serde(default)]
    pub fallback_providers: Vec<String>,
    /// The bounded task text.
    pub task: String,
    /// The record's lifecycle.
    pub status: DelegationStatus,
    /// Why the task was refused or the child failed.
    #[serde(default)]
    pub error: Option<String>,
    /// How long the child ran, in milliseconds.
    #[serde(default)]
    pub duration_ms: u64,
    /// When the record was written (RFC 3339).
    #[serde(default)]
    pub created_at: Option<String>,
}

/// Owner-scoped persistence for delegation route records.
///
/// The trait is write-once-then-update: a record is appended at dispatch and its
/// status, error and duration are updated when the task settles. Refused tasks are
/// recorded with [`DelegationStatus::Refused`] and no child run, so a batch with
/// mixed refusals still has one row per task.
#[async_trait]
pub trait DelegationRepository: Send + Sync {
    /// A copy of this repository bound to another owner.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn DelegationRepository>;

    /// Append one route record; returns the assigned id.
    async fn record_delegation(&self, record: &DelegationRecord) -> Result<String>;

    /// Update a record's lifecycle once its task settles.
    async fn update_delegation(
        &self,
        id: &str,
        status: DelegationStatus,
        error: Option<&str>,
        duration_ms: u64,
    ) -> Result<()>;

    /// List the route records of one parent run, oldest first.
    async fn list_delegations(&self, run_id: &str) -> Result<Vec<DelegationRecord>>;

    /// List the route records of one thread, oldest first, bounded.
    async fn list_thread_delegations(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<DelegationRecord>>;
}

/// A repository that refuses everything: the fail-closed stand-in for callers that
/// have no delegation store configured. Writes error rather than silently dropping
/// audit rows; reads return what exists, which is nothing.
pub struct NoDelegationRepository;

#[async_trait]
impl DelegationRepository for NoDelegationRepository {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn DelegationRepository> {
        Arc::new(NoDelegationRepository)
    }

    async fn record_delegation(&self, _record: &DelegationRecord) -> Result<String> {
        Err(PhoenixError::Storage(
            "no delegation repository is configured".into(),
        ))
    }

    async fn update_delegation(
        &self,
        _id: &str,
        _status: DelegationStatus,
        _error: Option<&str>,
        _duration_ms: u64,
    ) -> Result<()> {
        Err(PhoenixError::Storage(
            "no delegation repository is configured".into(),
        ))
    }

    async fn list_delegations(&self, _run_id: &str) -> Result<Vec<DelegationRecord>> {
        Ok(Vec::new())
    }

    async fn list_thread_delegations(
        &self,
        _thread_id: &str,
        _limit: usize,
    ) -> Result<Vec<DelegationRecord>> {
        Ok(Vec::new())
    }
}
