use crate::{
    WorkflowPlanRow, WorkflowQuarantineRow, WorkflowRow, WorkflowRunEventRow, WorkflowRunRow,
    WorkflowTriggerRow, WorkflowWorktreeRow,
};
use async_trait::async_trait;
use phoenix_core::Result;

#[async_trait]
pub trait WorkflowRepository: Send + Sync {
    async fn insert_workflow(&self, row: &WorkflowRow) -> Result<()>;
    async fn get_workflow(&self, id: &str) -> Result<Option<WorkflowRow>>;
    async fn list_workflows(&self, limit: usize) -> Result<Vec<WorkflowRow>>;
    async fn delete_workflow(&self, id: &str) -> Result<bool>;
    async fn insert_workflow_plan(&self, row: &WorkflowPlanRow) -> Result<()>;
    async fn list_workflow_plans(&self, workflow_id: &str) -> Result<Vec<WorkflowPlanRow>>;
    async fn get_workflow_plan(
        &self,
        workflow_id: &str,
        version: i64,
    ) -> Result<Option<WorkflowPlanRow>>;
    async fn insert_workflow_run(&self, row: &WorkflowRunRow) -> Result<()>;
    async fn get_workflow_run(&self, id: &str) -> Result<Option<WorkflowRunRow>>;
    async fn list_workflow_runs(
        &self,
        workflow_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<WorkflowRunRow>>;
    async fn update_workflow_run(
        &self,
        id: &str,
        state: Option<&str>,
        current_node: Option<&str>,
        results: Option<&str>,
        signals: Option<&str>,
        events: Option<&str>,
        drift: Option<&str>,
        error: Option<Option<&str>>,
        // Stamp the terminal timestamp; `Some(None)` clears it (e.g. a replay).
        ended_at: Option<Option<&str>>,
    ) -> Result<bool>;
    /// Bind a run to a project (persists run.project_id).
    async fn bind_run_project(&self, id: &str, project_id: &str) -> Result<bool>;
    async fn append_workflow_run_event(&self, event: &WorkflowRunEventRow) -> Result<i64>;
    async fn list_workflow_run_events(
        &self,
        run_id: &str,
        limit: usize,
    ) -> Result<Vec<WorkflowRunEventRow>>;
    async fn insert_workflow_trigger(&self, row: &WorkflowTriggerRow) -> Result<()>;
    async fn list_workflow_triggers(
        &self,
        workflow_id: Option<&str>,
    ) -> Result<Vec<WorkflowTriggerRow>>;
    async fn get_workflow_trigger(&self, id: &str) -> Result<Option<WorkflowTriggerRow>>;
    async fn set_workflow_trigger_state(&self, id: &str, state: &str) -> Result<bool>;
    async fn mark_workflow_trigger_fired(&self, id: &str, due_at: Option<&str>) -> Result<bool>;
    async fn delete_workflow_trigger(&self, id: &str) -> Result<bool>;
    async fn insert_workflow_quarantine(&self, row: &WorkflowQuarantineRow) -> Result<()>;
    async fn list_workflow_quarantine(&self, limit: usize) -> Result<Vec<WorkflowQuarantineRow>>;
    async fn get_workflow_quarantine(&self, id: &str) -> Result<Option<WorkflowQuarantineRow>>;
    async fn resolve_workflow_quarantine(&self, id: &str, state: &str) -> Result<bool>;
    async fn insert_workflow_worktree(&self, row: &WorkflowWorktreeRow) -> Result<()>;
    async fn list_workflow_worktrees(&self, run_id: &str) -> Result<Vec<WorkflowWorktreeRow>>;
    async fn release_workflow_worktree(&self, run_id: &str, node: &str) -> Result<bool>;
}
