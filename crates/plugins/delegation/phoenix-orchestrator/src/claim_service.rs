//! Skeleton of the unified claim service described by
//! `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md` §3.2.
//!
//! This module is deliberately **inert**: it defines only types and method
//! signatures. There is no runtime implementation yet, and no existing claim
//! site calls it. It records the surface that the future canonical
//! `ClaimService` must expose while the four current claim sites remain on
//! their existing paths.
//!
//! The vocabulary mirrors the durable task repository rather than inventing a
//! new protocol: acquisition, lease renewal, cancellation checks, completion,
//! parking for verification, failure recording, and the task-state recheck a
//! canonical worker performs after a lost lease. [`ExecutionHooks`] is carried
//! as a read-only profile so a future implementation can reproduce either the
//! canonical verified-claim core or the legacy direct core without changing
//! callers.

use async_trait::async_trait;
use phoenix_core::{Result, TaskId, TaskState};
use phoenix_storage_surrealdb::{TaskClaim, TaskRow};
use serde_json::Value;

use crate::ExecutionHooks;

/// Parameters for acquiring the next dispatchable claim.
///
/// Maps directly onto `TaskRepository::claim_next_task` and the scheduler's
/// `claim()` wrapper; all three values are required by the durable store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimRequest {
    pub worker_id: &'static str,
    pub max_concurrency: usize,
    pub lease_seconds: u64,
}

/// Identity of one in-flight lease, carried across heartbeat and terminal
/// transitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimLease {
    pub task_id: TaskId,
    pub worker_id: String,
    pub lease_seconds: u64,
    /// The attempt number fenced by cancellation requests.
    pub attempt: i64,
}

/// Terminal disposition of an attempt after the executor and any policy hooks
/// have run.
///
/// These strings are the outcomes the canonical worker already reports: a
/// verified completion, a task parked for verification, an external
/// cancellation, or a recorded failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimResolution {
    Completed,
    AwaitingVerification,
    Cancelled,
    Failed,
}

impl ClaimResolution {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "Completed",
            Self::AwaitingVerification => "AwaitingVerification",
            Self::Cancelled => "Cancelled",
            Self::Failed => "Failed",
        }
    }
}

/// The claim lifecycle seam shared by the verified-claim worker and the
/// legacy direct worker.
///
/// Every method corresponds to an operation the durable task repository
/// already performs. Keeping them behind one trait is the seam required before
/// the four duplicated claim sites can be consolidated; it does not yet change
/// any of them.
#[async_trait]
pub trait ClaimService: Send + Sync + 'static {
    /// Read-only execution profile. Defaults reproduce
    /// `execute_verified_claim_inner`; `ExecutionHooks::legacy_direct()`
    /// characterizes `execute_claimed_task`.
    fn hooks(&self) -> &ExecutionHooks;

    /// Claim the next dispatchable task, if one is available.
    async fn claim(&self, request: &ClaimRequest) -> Result<Option<TaskClaim>>;

    /// Renew the lease; `None` means the lease was lost or reassigned.
    async fn renew_lease(
        &self,
        task_id: TaskId,
        worker_id: &str,
        lease_seconds: u64,
    ) -> Result<Option<String>>;

    /// Read the task state used by the canonical post-lease-loss recheck.
    async fn task_state(&self, task_id: TaskId) -> Result<Option<TaskRow>>;

    /// Whether cancellation was requested for this specific attempt.
    async fn cancellation_requested(
        &self,
        task_id: TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> Result<bool>;

    /// Acknowledge a cancellation request for this attempt.
    async fn finish_cancellation(
        &self,
        task_id: TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> Result<()>;

    /// Record a verified result and complete the claim.
    async fn complete(
        &self,
        task_id: TaskId,
        worker_id: &str,
        result: &str,
        evidence: &Value,
    ) -> Result<()>;

    /// Park the claim in `verifying` with its verification report.
    async fn park_for_verification(
        &self,
        task_id: TaskId,
        worker_id: &str,
        result: &str,
        report: &Value,
    ) -> Result<()>;

    /// Record a failed attempt and return the resulting task state.
    async fn fail(
        &self,
        task_id: TaskId,
        worker_id: &str,
        error: &str,
    ) -> Result<TaskState>;

    /// Release an owned lease without recording a terminal outcome.
    async fn release(&self, task_id: TaskId, worker_id: &str) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claim_skeleton_types_document_the_existing_vocabulary() {
        let lease = ClaimLease {
            task_id: TaskId::new(),
            worker_id: "worker-1".into(),
            lease_seconds: 60,
            attempt: 3,
        };
        assert_eq!(lease.worker_id, "worker-1");
        assert_eq!(lease.attempt, 3);
        assert_eq!(ClaimResolution::Completed.as_str(), "Completed");
        assert_eq!(
            ClaimResolution::AwaitingVerification.as_str(),
            "AwaitingVerification"
        );
        assert_eq!(ClaimResolution::Cancelled.as_str(), "Cancelled");
        assert_eq!(ClaimResolution::Failed.as_str(), "Failed");
        let request = ClaimRequest {
            worker_id: "worker-1",
            max_concurrency: 2,
            lease_seconds: 60,
        };
        assert_eq!(request.lease_seconds, 60);
    }
}
