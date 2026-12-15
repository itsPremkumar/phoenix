//! The unified claim service described by
//! `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md` §3.2.
//!
//! This module is the single claim boundary over the durable task repository.
//! It does not own a second claim protocol: every operation is the existing
//! owner-scoped repository operation, wrapped so callers share one vocabulary
//! for acquisition, lease renewal, cancellation checks, completion, parking
//! for verification, failure recording and release.
//!
//! A claim is fenced by the durable attempt number the repository increments
//! inside its claim transaction. The fence is what makes an expired claim
//! safe: after a lease is reclaimed, the attempt changes (or ownership is
//! cleared), so the former holder can neither renew nor commit a result. The
//! [`ClaimFence`] value returned alongside a claim carries that identity, and
//! [`TaskClaimService`] reports typed [`ClaimError`] values instead of
//! inferring outcomes from error strings.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, TaskId, TaskState};
use phoenix_storage_surrealdb::{TaskClaim, TaskRepository, TaskRow};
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

/// Owned form of [`ClaimRequest`], for callers whose worker identity is not a
/// `'static` string (HTTP inputs, CLI arguments, tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedClaimRequest {
    pub worker_id: String,
    pub max_concurrency: usize,
    pub lease_seconds: u64,
}

impl OwnedClaimRequest {
    pub fn new(worker_id: impl Into<String>, max_concurrency: usize, lease_seconds: u64) -> Self {
        Self {
            worker_id: worker_id.into(),
            max_concurrency,
            lease_seconds,
        }
    }
}

impl From<&ClaimRequest> for OwnedClaimRequest {
    fn from(request: &ClaimRequest) -> Self {
        Self {
            worker_id: request.worker_id.to_string(),
            max_concurrency: request.max_concurrency,
            lease_seconds: request.lease_seconds,
        }
    }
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

/// The fencing identity of one claim: task, worker, durable attempt and the
/// lease expiry the repository recorded at acquisition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimFence {
    pub task_id: TaskId,
    pub worker_id: String,
    pub attempt: i64,
    pub lease_expires_at: String,
}

impl ClaimFence {
    pub fn from_claim(claim: &TaskClaim) -> Result<Self> {
        let task_id =
            claim
                .task
                .id
                .parse::<TaskId>()
                .map_err(|error: phoenix_core::ids::IdParseError| {
                    PhoenixError::Invalid(error.to_string())
                })?;
        let worker_id = claim.task.owner_agent.clone().ok_or_else(|| {
            PhoenixError::PermissionDenied("task claim has no owning worker".into())
        })?;
        Ok(Self {
            task_id,
            worker_id,
            attempt: claim.task.attempts,
            lease_expires_at: claim.lease_expires_at.clone(),
        })
    }

    /// A fence still describes the claim when the row is running for the same
    /// worker at the same attempt.
    pub fn matches_row(&self, row: &TaskRow) -> bool {
        row.id == self.task_id.to_string()
            && row.state == TaskState::Running.as_str()
            && row.owner_agent.as_deref() == Some(self.worker_id.as_str())
            && row.attempts == self.attempt
    }

    pub fn lease(&self, lease_seconds: u64) -> ClaimLease {
        ClaimLease {
            task_id: self.task_id,
            worker_id: self.worker_id.clone(),
            lease_seconds,
            attempt: self.attempt,
        }
    }
}

/// Typed outcome of one acquisition attempt.
///
/// The trait's [`ClaimService::claim`] keeps the repository's
/// `Option<TaskClaim>` shape for compatibility; this enum adds the reason a
/// claimant came away empty handed so callers do not have to guess between an
/// idle queue and a contested one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimAttempt {
    Acquired(ClaimFence),
    /// No task was claimable because another worker holds an active lease.
    AlreadyClaimed {
        task_id: TaskId,
        holder: String,
    },
    /// No task was claimable and no active lease explains it.
    QueueEmpty,
}

impl ClaimAttempt {
    pub fn acquired(&self) -> Option<&ClaimFence> {
        match self {
            Self::Acquired(fence) => Some(fence),
            _ => None,
        }
    }
}

/// Typed claim failures shared by API, CLI and worker entry points.
#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum ClaimError {
    #[error("task `{task_id}` is already claimed by `{holder}`")]
    AlreadyClaimed { task_id: TaskId, holder: String },
    #[error("the lease for task `{task_id}` was lost to a newer fence")]
    LeaseLost { task_id: TaskId },
    #[error("task `{task_id}` belongs to cancelled parent `{parent_id}`")]
    ParentCancelled { task_id: TaskId, parent_id: TaskId },
    #[error("task `{task_id}` was not found in this scope")]
    TaskNotFound { task_id: TaskId },
    #[error("claim storage failed: {0}")]
    Storage(String),
}

impl ClaimError {
    /// Stable error class shared by the API and CLI adapters.
    pub fn class(&self) -> &'static str {
        match self {
            Self::AlreadyClaimed { .. } => "already_claimed",
            Self::LeaseLost { .. } => "lease_lost",
            Self::ParentCancelled { .. } => "parent_cancelled",
            Self::TaskNotFound { .. } => "task_not_found",
            Self::Storage(_) => "storage",
        }
    }
}

impl From<ClaimError> for PhoenixError {
    fn from(error: ClaimError) -> Self {
        match error {
            ClaimError::AlreadyClaimed { task_id, holder } => {
                PhoenixError::Conflict(format!("task `{task_id}` is already claimed by `{holder}`"))
            }
            ClaimError::LeaseLost { task_id } => PhoenixError::PermissionDenied(format!(
                "the lease for task `{task_id}` was lost to a newer fence"
            )),
            ClaimError::ParentCancelled { .. } => PhoenixError::Cancelled,
            ClaimError::TaskNotFound { task_id } => PhoenixError::NotFound {
                entity: "task",
                id: task_id.to_string(),
            },
            ClaimError::Storage(message) => PhoenixError::Storage(message),
        }
    }
}

/// The claim lifecycle seam shared by the verified-claim worker and the legacy
/// direct worker.
///
/// Every method corresponds to an operation the durable task repository
/// already performs, so a claim service never becomes a second source of
/// truth.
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
    async fn fail(&self, task_id: TaskId, worker_id: &str, error: &str) -> Result<TaskState>;

    /// Release an owned lease without recording a terminal outcome.
    async fn release(&self, task_id: TaskId, worker_id: &str) -> Result<()>;
}

/// Claim service backed by the durable, owner-scoped task repository.
#[derive(Clone)]
pub struct TaskClaimService {
    tasks: std::sync::Arc<dyn TaskRepository>,
    hooks: ExecutionHooks,
    /// Last expiry reclaim, shared by every worker cloned from this service.
    last_recovery: std::sync::Arc<std::sync::Mutex<Option<std::time::Instant>>>,
}

impl std::fmt::Debug for TaskClaimService {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TaskClaimService")
            .field("hooks", &self.hooks)
            .finish_non_exhaustive()
    }
}

impl TaskClaimService {
    /// Maximum task ancestry walked when checking a cancelled parent. The
    /// durable plan is a tree; the bound turns a corrupt cycle into a typed
    /// storage error instead of an unbounded walk.
    const MAX_PARENT_DEPTH: usize = 64;

    /// Minimum spacing between expiry reclaims triggered by an empty claim,
    /// so an idle worker poll never turns into a recovery write hot loop.
    const RECOVERY_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);

    pub fn new(tasks: std::sync::Arc<dyn TaskRepository>) -> Self {
        Self {
            tasks,
            hooks: ExecutionHooks::default(),
            last_recovery: std::sync::Arc::default(),
        }
    }

    pub fn with_hooks(mut self, hooks: ExecutionHooks) -> Self {
        self.hooks = hooks;
        self
    }

    pub fn repository(&self) -> &std::sync::Arc<dyn TaskRepository> {
        &self.tasks
    }

    /// Acquire one claim with an owned worker identity.
    ///
    /// When the queue looks empty, expired leases are reclaimed (at most once
    /// per [`Self::RECOVERY_INTERVAL`]) and the claim is retried, so work
    /// abandoned by a stopped worker becomes claimable again.
    pub async fn claim_owned(&self, request: &OwnedClaimRequest) -> Result<Option<TaskClaim>> {
        if let Some(claim) = self
            .tasks
            .claim_next_task(
                &request.worker_id,
                request.max_concurrency,
                request.lease_seconds,
            )
            .await?
        {
            return Ok(Some(claim));
        }
        if !self.recovery_due() {
            return Ok(None);
        }
        self.mark_recovery();
        let recovered = self.tasks.recover_expired_task_leases().await?;
        if recovered == 0 {
            return Ok(None);
        }
        self.tasks
            .claim_next_task(
                &request.worker_id,
                request.max_concurrency,
                request.lease_seconds,
            )
            .await
    }

    fn recovery_due(&self) -> bool {
        let guard = self
            .last_recovery
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.is_none_or(|last| last.elapsed() >= Self::RECOVERY_INTERVAL)
    }

    fn mark_recovery(&self) {
        let mut guard = self
            .last_recovery
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = Some(std::time::Instant::now());
    }

    /// Acquire one claim and classify the result.
    pub async fn claim_attempt(&self, request: &OwnedClaimRequest) -> Result<ClaimAttempt> {
        if let Some(claim) = self.claim_owned(request).await? {
            let fence = ClaimFence::from_claim(&claim)?;
            self.ensure_parents_active(&claim).await?;
            return Ok(ClaimAttempt::Acquired(fence));
        }
        let active = self
            .tasks
            .list_tasks_by_state(TaskState::Running, 1)
            .await?;
        match active.first() {
            Some(task) => Ok(ClaimAttempt::AlreadyClaimed {
                task_id: task
                    .id
                    .parse()
                    .map_err(|error: phoenix_core::ids::IdParseError| {
                        PhoenixError::Invalid(error.to_string())
                    })?,
                holder: task
                    .owner_agent
                    .clone()
                    .unwrap_or_else(|| "unknown".to_string()),
            }),
            None => Ok(ClaimAttempt::QueueEmpty),
        }
    }

    /// Re-check that no ancestor of the claimed task has been cancelled. The
    /// durable claim query already refuses tasks whose goal is inactive and
    /// the cancellation cascade marks descendants, but a cancellation can
    /// land between candidate selection and the claim transaction; this is
    /// the post-claim guard that turns that race into a released claim.
    async fn ensure_parents_active(&self, claim: &TaskClaim) -> Result<()> {
        let task_id: TaskId =
            claim
                .task
                .id
                .parse()
                .map_err(|error: phoenix_core::ids::IdParseError| {
                    PhoenixError::Invalid(error.to_string())
                })?;
        let worker_id = claim.task.owner_agent.clone().ok_or_else(|| {
            PhoenixError::PermissionDenied("task claim has no owning worker".into())
        })?;
        let attempt = claim.task.attempts;
        let mut parent = claim.task.parent_id.clone();
        let mut depth = 0usize;
        while let Some(parent_id) = parent {
            depth = depth.saturating_add(1);
            if depth > Self::MAX_PARENT_DEPTH {
                self.tasks
                    .release_task_claim(task_id, &worker_id)
                    .await
                    .map_err(|error| ClaimError::Storage(error.to_string()))?;
                return Err(ClaimError::Storage(
                    "task ancestry exceeded the claim guard depth".into(),
                )
                .into());
            }
            let parsed: TaskId =
                parent_id
                    .parse()
                    .map_err(|error: phoenix_core::ids::IdParseError| {
                        PhoenixError::Invalid(error.to_string())
                    })?;
            let Some(row) = self.tasks.get_task(parsed).await? else {
                break;
            };
            if row.state == TaskState::Cancelled.as_str() || row.state == TaskState::Failed.as_str()
            {
                self.abandon_claim(task_id, &worker_id, attempt).await?;
                return Err(ClaimError::ParentCancelled {
                    task_id,
                    parent_id: parsed,
                }
                .into());
            }
            parent = row.parent_id;
        }
        Ok(())
    }

    /// Cancel and settle a claim whose parent is gone, preferring the fenced
    /// cancellation path and falling back to release when no request exists.
    async fn abandon_claim(&self, task_id: TaskId, worker_id: &str, attempt: i64) -> Result<()> {
        self.tasks.request_task_cancellation(task_id).await?;
        match self
            .tasks
            .finish_task_cancellation(task_id, worker_id, attempt)
            .await
        {
            Ok(()) => Ok(()),
            Err(error) => {
                // A concurrent recovery may already have reclaimed the lease;
                // release is then the only remaining owner-scoped settle.
                match self.tasks.release_task_claim(task_id, worker_id).await {
                    Ok(()) => Ok(()),
                    Err(_) => Err(error),
                }
            }
        }
    }

    /// Re-read the durable row and reject a fence that no longer matches.
    pub async fn verify_fence(&self, fence: &ClaimFence) -> Result<()> {
        let row = self
            .tasks
            .get_task(fence.task_id)
            .await?
            .ok_or(ClaimError::TaskNotFound {
                task_id: fence.task_id,
            })?;
        if fence.matches_row(&row) {
            Ok(())
        } else {
            Err(ClaimError::LeaseLost {
                task_id: fence.task_id,
            }
            .into())
        }
    }

    /// Renew exactly the fenced claim, never a newer attempt of the same task.
    pub async fn renew_fenced(
        &self,
        fence: &ClaimFence,
        lease_seconds: u64,
    ) -> Result<Option<String>> {
        self.verify_fence(fence).await?;
        let renewed = self
            .tasks
            .renew_task_lease(fence.task_id, &fence.worker_id, lease_seconds)
            .await?;
        if renewed.is_none() {
            return Err(ClaimError::LeaseLost {
                task_id: fence.task_id,
            }
            .into());
        }
        Ok(renewed)
    }

    /// Commit a verified result under the fence. The durable completion
    /// transaction re-checks ownership and expiry, so a reclaimed lease is
    /// rejected even if it changes between the fence read and the commit.
    pub async fn complete_fenced(
        &self,
        fence: &ClaimFence,
        result: &str,
        evidence: &Value,
    ) -> Result<()> {
        self.verify_fence(fence).await?;
        self.tasks
            .complete_task_claim(fence.task_id, &fence.worker_id, result, evidence)
            .await
    }

    /// Park a fenced claim for verification, keeping the fence check.
    pub async fn park_fenced(
        &self,
        fence: &ClaimFence,
        result: &str,
        report: &Value,
    ) -> Result<()> {
        self.verify_fence(fence).await?;
        self.tasks
            .park_task_claim_for_verification(fence.task_id, &fence.worker_id, result, report)
            .await
    }

    /// Record a failed fenced attempt.
    pub async fn fail_fenced(&self, fence: &ClaimFence, error: &str) -> Result<TaskState> {
        self.verify_fence(fence).await?;
        self.tasks
            .fail_task_claim(fence.task_id, &fence.worker_id, error)
            .await
    }

    /// Release exactly the fenced claim.
    pub async fn release_fenced(&self, fence: &ClaimFence) -> Result<()> {
        self.tasks
            .release_task_claim(fence.task_id, &fence.worker_id)
            .await
    }
}

#[async_trait]
impl ClaimService for TaskClaimService {
    fn hooks(&self) -> &ExecutionHooks {
        &self.hooks
    }

    async fn claim(&self, request: &ClaimRequest) -> Result<Option<TaskClaim>> {
        self.claim_owned(&OwnedClaimRequest::from(request)).await
    }

    async fn renew_lease(
        &self,
        task_id: TaskId,
        worker_id: &str,
        lease_seconds: u64,
    ) -> Result<Option<String>> {
        self.tasks
            .renew_task_lease(task_id, worker_id, lease_seconds)
            .await
    }

    async fn task_state(&self, task_id: TaskId) -> Result<Option<TaskRow>> {
        self.tasks.get_task(task_id).await
    }

    async fn cancellation_requested(
        &self,
        task_id: TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> Result<bool> {
        self.tasks
            .task_cancellation_requested(task_id, worker_id, attempt)
            .await
    }

    async fn finish_cancellation(
        &self,
        task_id: TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> Result<()> {
        self.tasks
            .finish_task_cancellation(task_id, worker_id, attempt)
            .await
    }

    async fn complete(
        &self,
        task_id: TaskId,
        worker_id: &str,
        result: &str,
        evidence: &Value,
    ) -> Result<()> {
        self.tasks
            .complete_task_claim(task_id, worker_id, result, evidence)
            .await
    }

    async fn park_for_verification(
        &self,
        task_id: TaskId,
        worker_id: &str,
        result: &str,
        report: &Value,
    ) -> Result<()> {
        self.tasks
            .park_task_claim_for_verification(task_id, worker_id, result, report)
            .await
    }

    async fn fail(&self, task_id: TaskId, worker_id: &str, error: &str) -> Result<TaskState> {
        self.tasks.fail_task_claim(task_id, worker_id, error).await
    }

    async fn release(&self, task_id: TaskId, worker_id: &str) -> Result<()> {
        self.tasks.release_task_claim(task_id, worker_id).await
    }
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

    #[test]
    fn a_fence_matches_only_its_own_attempt() {
        let task_id = TaskId::new();
        let fence = ClaimFence {
            task_id,
            worker_id: "worker-1".into(),
            attempt: 2,
            lease_expires_at: "2026-12-15T00:00:00Z".into(),
        };
        let lease = fence.lease(30);
        assert_eq!(lease.task_id, task_id);
        assert_eq!(lease.attempt, 2);
        assert_eq!(lease.lease_seconds, 30);
    }
}

#[cfg(test)]
mod db_tests {
    use super::*;
    use phoenix_core::{GoalId, GoalState};
    use phoenix_storage_surrealdb::{GoalRow, SurrealEngine, SurrealRepositories, TaskRow};
    use std::sync::Arc;

    async fn test_tasks() -> (Arc<dyn TaskRepository>, SurrealEngine) {
        let repositories = SurrealRepositories::open_isolated("claim-service-test")
            .await
            .expect("the isolated SurrealDB test store is configured");
        (repositories.tasks.clone(), repositories.engine.clone())
    }

    async fn seed_goal(tasks: &Arc<dyn TaskRepository>) -> GoalId {
        let goal_id = GoalId::new();
        tasks
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Claim service test".into(),
                description: None,
                state: GoalState::Active.as_str().into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .expect("the goal is inserted");
        goal_id
    }

    async fn seed_task(
        tasks: &Arc<dyn TaskRepository>,
        goal_id: GoalId,
        title: &str,
        parent_id: Option<TaskId>,
        priority: i64,
    ) -> TaskId {
        let task_id = TaskId::new();
        tasks
            .insert_task(&TaskRow {
                id: task_id.to_string(),
                goal_id: goal_id.to_string(),
                parent_id: parent_id.map(|id| id.to_string()),
                title: title.into(),
                description: None,
                role: None,
                state: TaskState::Pending.as_str().into(),
                priority,
                acceptance: None,
                result: None,
                error: None,
                attempts: 0,
                max_attempts: 3,
                model: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                started_at: None,
                ended_at: None,
                tokens_in: 0,
                tokens_out: 0,
                cost_micros: 0,
                owner_agent: None,
                ..TaskRow::default()
            })
            .await
            .expect("the task is inserted");
        task_id
    }

    fn request(worker: &str, lease_seconds: u64) -> OwnedClaimRequest {
        OwnedClaimRequest::new(worker, 1, lease_seconds)
    }

    #[tokio::test]
    async fn two_claimants_race_and_exactly_one_holds_the_fence() {
        let (tasks, _engine) = test_tasks().await;
        let goal = seed_goal(&tasks).await;
        seed_task(&tasks, goal, "raced task", None, 0).await;
        let service = TaskClaimService::new(tasks.clone());

        let left_request = request("worker-a", 60);
        let right_request = request("worker-b", 60);
        let (left, right) = tokio::join!(
            service.claim_attempt(&left_request),
            service.claim_attempt(&right_request)
        );
        let outcomes = [
            left.expect("the first claimant answers"),
            right.expect("the second claimant answers"),
        ];
        let winners = outcomes
            .iter()
            .filter(|outcome| matches!(outcome, ClaimAttempt::Acquired(_)))
            .count();
        assert_eq!(winners, 1, "exactly one claimant wins the single task");
        let loser = outcomes
            .iter()
            .find(|outcome| matches!(outcome, ClaimAttempt::AlreadyClaimed { .. }))
            .expect("the loser learns the task is already claimed");
        assert_eq!(
            match loser {
                ClaimAttempt::AlreadyClaimed { holder, .. } => holder.as_str(),
                _ => "",
            },
            outcomes
                .iter()
                .find_map(ClaimAttempt::acquired)
                .map(|fence| fence.worker_id.as_str())
                .expect("the winner holds a fence")
        );
        let fence = outcomes
            .iter()
            .find_map(ClaimAttempt::acquired)
            .expect("the winner holds a fence")
            .clone();
        assert_eq!(fence.attempt, 1);
        service
            .verify_fence(&fence)
            .await
            .expect("the winning fence matches the durable row");
    }

    #[tokio::test]
    async fn an_expired_lease_is_reclaimed_with_a_new_fence() {
        let (tasks, _engine) = test_tasks().await;
        let goal = seed_goal(&tasks).await;
        let task_id = seed_task(&tasks, goal, "expiring task", None, 0).await;
        let service = TaskClaimService::new(tasks.clone());

        let first = service
            .claim_attempt(&request("worker-a", 5))
            .await
            .expect("the first claimant answers");
        let ClaimAttempt::Acquired(old_fence) = first else {
            panic!("the first claimant must win an unclaimed task");
        };
        assert_eq!(old_fence.attempt, 1);

        // Let the five-second lease expire, then recover it the way the
        // gateway's lease recovery does at startup and on its periodic tick.
        tokio::time::sleep(std::time::Duration::from_secs(6)).await;
        assert!(
            tasks
                .renew_task_lease(task_id, "worker-a", 5)
                .await
                .expect("the renew attempt answers")
                .is_none(),
            "an expired lease cannot be renewed"
        );
        let recovered = tasks
            .recover_expired_task_leases()
            .await
            .expect("expired leases are recovered");
        assert_eq!(recovered, 1);

        let second = service
            .claim_attempt(&request("worker-b", 60))
            .await
            .expect("the second claimant answers");
        let ClaimAttempt::Acquired(new_fence) = second else {
            panic!("the reclaimed task is claimable");
        };
        assert_eq!(new_fence.attempt, old_fence.attempt + 1);
        assert_eq!(new_fence.worker_id, "worker-b");

        // The former holder is fenced out of every commit path.
        let late = service
            .complete_fenced(
                &old_fence,
                "late result",
                &serde_json::json!({"late": true}),
            )
            .await;
        assert!(late.is_err(), "the old holder cannot commit progress");
        assert!(
            service
                .tasks
                .renew_task_lease(task_id, "worker-a", 60)
                .await
                .expect("the renew attempt answers")
                .is_none(),
            "the old holder cannot renew the new lease"
        );
    }

    #[tokio::test]
    async fn parent_cancellation_stops_children_from_being_claimable() {
        let (tasks, _engine) = test_tasks().await;
        let goal = seed_goal(&tasks).await;
        let parent = seed_task(&tasks, goal, "parent", None, 0).await;
        let child = seed_task(&tasks, goal, "child", Some(parent), 10).await;
        let service = TaskClaimService::new(tasks.clone());

        tasks
            .request_task_cancellation(parent)
            .await
            .expect("the parent cancellation is recorded");

        let child_row = tasks
            .get_task(child)
            .await
            .expect("the child reads")
            .expect("the child exists");
        assert_eq!(
            child_row.state,
            TaskState::Cancelled.as_str(),
            "a pending child is cancelled with its parent"
        );
        let attempt = service
            .claim_attempt(&request("worker-a", 60))
            .await
            .expect("the claimant answers");
        assert!(
            matches!(attempt, ClaimAttempt::QueueEmpty),
            "the cancelled child is not claimable: {attempt:?}"
        );
        assert!(tasks
            .claim_next_task("worker-a", 1, 60)
            .await
            .expect("the durable claim answers")
            .is_none());
    }

    #[tokio::test]
    async fn parent_cancellation_requests_an_active_claims_release() {
        let (tasks, _engine) = test_tasks().await;
        let goal = seed_goal(&tasks).await;
        let parent = seed_task(&tasks, goal, "active parent", None, 0).await;
        let child = seed_task(&tasks, goal, "active child", Some(parent), 10).await;
        let service = TaskClaimService::new(tasks.clone());

        let claim = service
            .claim_attempt(&request("worker-a", 60))
            .await
            .expect("the claimant answers");
        let ClaimAttempt::Acquired(fence) = claim else {
            panic!("the child is claimable");
        };
        assert_eq!(fence.task_id, child);

        tasks
            .request_task_cancellation(parent)
            .await
            .expect("the parent cancellation is recorded");
        assert!(
            tasks
                .task_cancellation_requested(child, "worker-a", fence.attempt)
                .await
                .expect("the fence check answers"),
            "the running child is marked for cancellation"
        );
        service
            .finish_cancellation(child, "worker-a", fence.attempt)
            .await
            .expect("the fenced worker settles the cancellation");
        let child_row = tasks
            .get_task(child)
            .await
            .expect("the child reads")
            .expect("the child exists");
        assert_eq!(child_row.state, TaskState::Cancelled.as_str());
    }

    #[tokio::test]
    async fn release_returns_a_claim_to_the_queue_without_a_terminal_outcome() {
        let (tasks, _engine) = test_tasks().await;
        let goal = seed_goal(&tasks).await;
        let task_id = seed_task(&tasks, goal, "releasable", None, 0).await;
        let service = TaskClaimService::new(tasks.clone());

        let claim = service
            .claim_attempt(&request("worker-a", 60))
            .await
            .expect("the claimant answers");
        let ClaimAttempt::Acquired(fence) = claim else {
            panic!("the task is claimable");
        };
        service
            .release_fenced(&fence)
            .await
            .expect("the fence releases its claim");
        let released = tasks
            .get_task(task_id)
            .await
            .expect("the task reads")
            .expect("the task exists");
        assert_eq!(released.state, TaskState::Retrying.as_str());
        assert_eq!(released.owner_agent, None);

        let again = service
            .claim_attempt(&request("worker-b", 60))
            .await
            .expect("the second claimant answers");
        let ClaimAttempt::Acquired(next) = again else {
            panic!("the released task is claimable again");
        };
        assert_eq!(
            next.attempt,
            fence.attempt + 1,
            "a release never reuses a fence"
        );
    }
}
