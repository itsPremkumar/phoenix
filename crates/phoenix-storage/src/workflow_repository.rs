//! Backend-neutral persistence contract for durable workflow state.

use async_trait::async_trait;
use phoenix_core::Result;

use crate::{
    Store, WorkflowPlanRow, WorkflowQuarantineRow, WorkflowRow, WorkflowRunEventRow,
    WorkflowRunRow, WorkflowTriggerRow, WorkflowWorktreeRow,
};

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
    ) -> Result<bool>;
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

#[async_trait]
impl WorkflowRepository for Store {
    async fn insert_workflow(&self, r: &WorkflowRow) -> Result<()> {
        Store::insert_workflow(self, r).await
    }
    async fn get_workflow(&self, id: &str) -> Result<Option<WorkflowRow>> {
        Store::get_workflow(self, id).await
    }
    async fn list_workflows(&self, n: usize) -> Result<Vec<WorkflowRow>> {
        Store::list_workflows(self, n).await
    }
    async fn delete_workflow(&self, id: &str) -> Result<bool> {
        Store::delete_workflow(self, id).await
    }
    async fn insert_workflow_plan(&self, r: &WorkflowPlanRow) -> Result<()> {
        Store::insert_workflow_plan(self, r).await
    }
    async fn list_workflow_plans(&self, id: &str) -> Result<Vec<WorkflowPlanRow>> {
        Store::list_workflow_plans(self, id).await
    }
    async fn get_workflow_plan(&self, id: &str, v: i64) -> Result<Option<WorkflowPlanRow>> {
        Store::get_workflow_plan(self, id, v).await
    }
    async fn insert_workflow_run(&self, r: &WorkflowRunRow) -> Result<()> {
        Store::insert_workflow_run(self, r).await
    }
    async fn get_workflow_run(&self, id: &str) -> Result<Option<WorkflowRunRow>> {
        Store::get_workflow_run(self, id).await
    }
    async fn list_workflow_runs(&self, id: Option<&str>, n: usize) -> Result<Vec<WorkflowRunRow>> {
        Store::list_workflow_runs(self, id, n).await
    }
    async fn update_workflow_run(
        &self,
        id: &str,
        s: Option<&str>,
        n: Option<&str>,
        r: Option<&str>,
        g: Option<&str>,
        e: Option<&str>,
        d: Option<&str>,
        x: Option<Option<&str>>,
    ) -> Result<bool> {
        Store::update_workflow_run(self, id, s, n, r, g, e, d, x).await
    }
    async fn append_workflow_run_event(&self, r: &WorkflowRunEventRow) -> Result<i64> {
        Store::append_workflow_run_event(self, r).await
    }
    async fn list_workflow_run_events(
        &self,
        id: &str,
        n: usize,
    ) -> Result<Vec<WorkflowRunEventRow>> {
        Store::list_workflow_run_events(self, id, n).await
    }
    async fn insert_workflow_trigger(&self, r: &WorkflowTriggerRow) -> Result<()> {
        Store::insert_workflow_trigger(self, r).await
    }
    async fn list_workflow_triggers(&self, id: Option<&str>) -> Result<Vec<WorkflowTriggerRow>> {
        Store::list_workflow_triggers(self, id).await
    }
    async fn get_workflow_trigger(&self, id: &str) -> Result<Option<WorkflowTriggerRow>> {
        Store::get_workflow_trigger(self, id).await
    }
    async fn set_workflow_trigger_state(&self, id: &str, s: &str) -> Result<bool> {
        Store::set_workflow_trigger_state(self, id, s).await
    }
    async fn mark_workflow_trigger_fired(&self, id: &str, due: Option<&str>) -> Result<bool> {
        Store::mark_workflow_trigger_fired(self, id, due).await
    }
    async fn delete_workflow_trigger(&self, id: &str) -> Result<bool> {
        Store::delete_workflow_trigger(self, id).await
    }
    async fn insert_workflow_quarantine(&self, r: &WorkflowQuarantineRow) -> Result<()> {
        Store::insert_workflow_quarantine(self, r).await
    }
    async fn list_workflow_quarantine(&self, n: usize) -> Result<Vec<WorkflowQuarantineRow>> {
        Store::list_workflow_quarantine(self, n).await
    }
    async fn get_workflow_quarantine(&self, id: &str) -> Result<Option<WorkflowQuarantineRow>> {
        Store::get_workflow_quarantine(self, id).await
    }
    async fn resolve_workflow_quarantine(&self, id: &str, s: &str) -> Result<bool> {
        Store::resolve_workflow_quarantine(self, id, s).await
    }
    async fn insert_workflow_worktree(&self, r: &WorkflowWorktreeRow) -> Result<()> {
        Store::insert_workflow_worktree(self, r).await
    }
    async fn list_workflow_worktrees(&self, id: &str) -> Result<Vec<WorkflowWorktreeRow>> {
        Store::list_workflow_worktrees(self, id).await
    }
    async fn release_workflow_worktree(&self, id: &str, n: &str) -> Result<bool> {
        Store::release_workflow_worktree(self, id, n).await
    }
}
