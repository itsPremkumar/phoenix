//! Owner-scoped task graphs, budgets, fenced leases, and verification contract.

use crate::{
    GoalRow, SwarmBudgetState, TaskCancellationStatus, TaskClaim, TaskDependencyResult,
    TaskEventRow, TaskGraphRow, TaskReviewDecision, TaskRoute, TaskRouteRow, TaskRow,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId, TaskId};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct TaskGoalBudgetState {
    pub goal_id: String,
    pub budget: phoenix_core::Budget,
    pub snapshot: phoenix_core::BudgetSnapshot,
}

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
    /// List the cards on a board.
    ///
    /// A board is a scope: `default`, `project:{id}` or `company:{id}`.
    async fn list_tasks_by_board(&self, board_id: &str, limit: usize) -> Result<Vec<TaskRow>>;
    /// Remove a task, and with it its events and its dependencies.
    async fn delete_task(&self, id: &str) -> Result<bool>;
    /// One task, by its record id.
    async fn get_task_by_record_id(&self, record_id: &str) -> Result<Option<TaskRow>>;
    /// The owner's task events, newest first.
    async fn list_owner_task_events(&self, limit: usize) -> Result<Vec<TaskEventRow>>;
    /// Record an event against a task.
    async fn append_task_event(&self, event: &TaskEventRow) -> Result<i64>;
    async fn list_tasks_by_state(
        &self,
        state: phoenix_core::TaskState,
        limit: usize,
    ) -> Result<Vec<TaskRow>>;
    async fn list_task_events(&self, task_id: TaskId, limit: usize) -> Result<Vec<TaskEventRow>>;
    async fn link_task_run_claim(
        &self,
        task_id: TaskId,
        worker_id: &str,
        run_id: RunId,
    ) -> Result<()>;
    async fn list_task_run_ids(&self, task_id: TaskId) -> Result<Vec<RunId>>;
    async fn list_task_dependencies(&self, task_id: TaskId) -> Result<Vec<TaskId>>;
    async fn completed_task_dependency_results(
        &self,
        task_id: TaskId,
    ) -> Result<Vec<TaskDependencyResult>>;
    async fn task_assigned_bot(&self, task_id: TaskId) -> Result<Option<String>>;
    async fn task_dispatch_blockers(&self, task_id: TaskId) -> Result<Vec<String>>;
    async fn task_swarm_budget(&self, task_id: TaskId) -> Result<Option<SwarmBudgetState>>;
    async fn task_goal_budget(&self, _task_id: TaskId) -> Result<Option<TaskGoalBudgetState>> {
        Ok(None)
    }
    async fn list_goal_task_graph_rows(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> Result<Vec<TaskGraphRow>>;
    async fn list_goal_task_dependency_edges(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> Result<Vec<(String, String)>>;
    async fn list_goal_task_routes(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> Result<Vec<TaskRouteRow>>;
    async fn get_task(&self, id: TaskId) -> Result<Option<TaskRow>>;
    async fn task_for_run(&self, run_id: RunId) -> Result<Option<TaskRow>>;
    async fn insert_task(&self, task: &TaskRow) -> Result<()>;
    async fn replace_task_dependencies(
        &self,
        task_id: TaskId,
        dependencies: Vec<TaskId>,
    ) -> Result<()>;
    async fn update_task_state(&self, id: TaskId, state: phoenix_core::TaskState) -> Result<()>;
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
    /// Return the state committed by the fenced failure transaction, not a later reread.
    async fn fail_task_claim(
        &self,
        task_id: TaskId,
        worker_id: &str,
        error: &str,
    ) -> Result<phoenix_core::TaskState>;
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
    async fn task_cancellation_requested(
        &self,
        task_id: TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> Result<bool>;
    async fn finish_task_cancellation(
        &self,
        task_id: TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> Result<()>;
}

pub fn task_not_found(id: TaskId) -> PhoenixError {
    PhoenixError::NotFound {
        entity: "task",
        id: id.to_string(),
    }
}
