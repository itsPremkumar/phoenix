//! Backend-neutral contract for leased task execution.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, TaskId};
use std::sync::Arc;

use crate::{
    GoalRow, Store, TaskCancellationStatus, TaskClaim, TaskReviewDecision, TaskRoute, TaskRow,
};

/// Atomic operations used by durable task workers.
///
/// Implementations must fence every claim mutation by the live lease owner and
/// persist its corresponding task event in the same transaction.
#[async_trait]
pub trait TaskRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn TaskRepository>;

    async fn insert_goal(&self, goal: &GoalRow) -> Result<()>;
    async fn get_goal(&self, id: phoenix_core::GoalId) -> Result<Option<GoalRow>>;
    async fn list_goals(&self, limit: usize) -> Result<Vec<GoalRow>>;
    async fn update_goal_state(
        &self,
        id: phoenix_core::GoalId,
        state: phoenix_core::GoalState,
    ) -> Result<()>;
    async fn list_tasks_by_goal(&self, goal_id: phoenix_core::GoalId) -> Result<Vec<TaskRow>>;

    async fn get_task(&self, id: TaskId) -> Result<Option<TaskRow>>;
    async fn insert_task(&self, task: &TaskRow) -> Result<()>;
    async fn apply_goal_task_plan(
        &self,
        goal_id: phoenix_core::GoalId,
        plan_json: String,
        tasks: Vec<TaskRow>,
        dependencies: Vec<(TaskId, Vec<TaskId>)>,
        routes: Vec<TaskRoute>,
    ) -> Result<()>;
    async fn claim_next_task(
        &self,
        worker_id: &str,
        max_concurrency: usize,
        lease_seconds: u64,
    ) -> Result<Option<TaskClaim>>;
    async fn renew_task_lease(
        &self,
        task_id: TaskId,
        worker_id: &str,
        lease_seconds: u64,
    ) -> Result<Option<String>>;
    async fn recover_expired_task_leases(&self) -> Result<usize>;
    async fn fail_task_claim(&self, task_id: TaskId, worker_id: &str, error: &str) -> Result<()>;
    async fn park_task_claim_for_verification(
        &self,
        task_id: TaskId,
        worker_id: &str,
        result: &str,
        report: &serde_json::Value,
    ) -> Result<()>;
    async fn resolve_task_review(
        &self,
        task_id: TaskId,
        decision: TaskReviewDecision,
        reviewer: &str,
        reason: &str,
        evidence: &serde_json::Value,
    ) -> Result<phoenix_core::TaskState>;
    async fn complete_task_claim(
        &self,
        task_id: TaskId,
        worker_id: &str,
        result: &str,
        evidence: &serde_json::Value,
    ) -> Result<()>;
    async fn request_task_cancellation(&self, task_id: TaskId) -> Result<TaskCancellationStatus>;
    async fn task_cancellation_requested(&self, task_id: TaskId, worker_id: &str, attempt: i64) -> Result<bool>;
    async fn finish_task_cancellation(&self, task_id: TaskId, worker_id: &str, attempt: i64) -> Result<()>;
}

#[async_trait]
impl TaskRepository for Store {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn TaskRepository> {
        Arc::new(self.clone())
    }

    async fn insert_goal(&self, goal: &GoalRow) -> Result<()> {
        Store::insert_goal(self, goal).await
    }
    async fn get_goal(&self, id: phoenix_core::GoalId) -> Result<Option<GoalRow>> {
        Store::get_goal(self, id).await
    }
    async fn list_goals(&self, limit: usize) -> Result<Vec<GoalRow>> {
        Store::list_goals(self, limit).await
    }
    async fn update_goal_state(
        &self,
        id: phoenix_core::GoalId,
        state: phoenix_core::GoalState,
    ) -> Result<()> {
        Store::update_goal_state(self, id, state).await
    }
    async fn list_tasks_by_goal(&self, goal_id: phoenix_core::GoalId) -> Result<Vec<TaskRow>> {
        Store::list_tasks_by_goal(self, goal_id).await
    }

    async fn get_task(&self, id: TaskId) -> Result<Option<TaskRow>> {
        Store::get_task(self, id).await
    }
    async fn insert_task(&self, task: &TaskRow) -> Result<()> {
        Store::insert_task(self, task).await
    }
    async fn apply_goal_task_plan(
        &self,
        goal_id: phoenix_core::GoalId,
        plan_json: String,
        tasks: Vec<TaskRow>,
        dependencies: Vec<(TaskId, Vec<TaskId>)>,
        routes: Vec<TaskRoute>,
    ) -> Result<()> {
        Store::apply_goal_task_plan_with_routes(
            self,
            goal_id,
            plan_json,
            tasks,
            dependencies,
            routes,
        )
        .await
    }
    async fn claim_next_task(
        &self,
        worker_id: &str,
        max_concurrency: usize,
        lease_seconds: u64,
    ) -> Result<Option<TaskClaim>> {
        Store::claim_next_task(self, worker_id, max_concurrency, lease_seconds).await
    }
    async fn renew_task_lease(
        &self,
        task_id: TaskId,
        worker_id: &str,
        lease_seconds: u64,
    ) -> Result<Option<String>> {
        Store::renew_task_lease(self, task_id, worker_id, lease_seconds).await
    }
    async fn recover_expired_task_leases(&self) -> Result<usize> {
        Store::recover_expired_task_leases(self).await
    }
    async fn fail_task_claim(&self, task_id: TaskId, worker_id: &str, error: &str) -> Result<()> {
        Store::fail_task_claim(self, task_id, worker_id, error)
            .await
            .map(|_| ())
    }
    async fn park_task_claim_for_verification(
        &self,
        task_id: TaskId,
        worker_id: &str,
        result: &str,
        report: &serde_json::Value,
    ) -> Result<()> {
        Store::park_task_claim_for_verification(self, task_id, worker_id, result, report.clone())
            .await
    }
    async fn complete_task_claim(
        &self,
        task_id: TaskId,
        worker_id: &str,
        result: &str,
        evidence: &serde_json::Value,
    ) -> Result<()> {
        Store::complete_task_claim(self, task_id, worker_id, result, evidence.clone()).await
    }
    async fn resolve_task_review(
        &self,
        task_id: TaskId,
        decision: TaskReviewDecision,
        reviewer: &str,
        reason: &str,
        evidence: &serde_json::Value,
    ) -> Result<phoenix_core::TaskState> {
        Store::resolve_task_review(self, task_id, decision, reviewer, reason, evidence.clone())
            .await
    }
    async fn request_task_cancellation(&self, task_id: TaskId) -> Result<TaskCancellationStatus> {
        Store::request_task_cancellation(self, task_id).await
    }
    async fn task_cancellation_requested(&self, task_id: TaskId, worker_id: &str, attempt: i64) -> Result<bool> {
        Store::task_cancellation_requested(self, task_id, worker_id, attempt).await
    }
    async fn finish_task_cancellation(&self, task_id: TaskId, worker_id: &str, attempt: i64) -> Result<()> {
        Store::finish_task_cancellation(self, task_id, worker_id, attempt).await
    }
}

/// Return a not-found error for adapters that fence task mutation by owner.
pub fn task_not_found(id: TaskId) -> PhoenixError {
    PhoenixError::NotFound {
        entity: "task",
        id: id.to_string(),
    }
}
