use crate::{
    WorkflowPlanRow, WorkflowQuarantineRow, WorkflowRow, WorkflowRunEventRow, WorkflowRunRow,
    WorkflowTriggerRow, WorkflowWorktreeRow,
};
use async_trait::async_trait;
use phoenix_core::Result;

/// Mutable run fields applied by a workflow executor step.
#[derive(Debug, Clone, Default)]
pub struct WorkflowRunUpdate<'a> {
    pub id: &'a str,
    pub state: Option<&'a str>,
    pub current_node: Option<&'a str>,
    pub results: Option<&'a str>,
    pub signals: Option<&'a str>,
    pub events: Option<&'a str>,
    pub drift: Option<&'a str>,
    pub error: Option<Option<&'a str>>,
    /// Stamp the terminal timestamp; `Some(None)` clears it (e.g. a replay).
    pub ended_at: Option<Option<&'a str>>,
    /// Compare-and-set fence: when set, the update applies only if the run's
    /// current revision (`updated_at`, or `created_at` before the first
    /// update) still equals this value. A stale writer gets `Ok(false)`
    /// instead of overwriting a newer state.
    pub expected_updated_at: Option<&'a str>,
}

/// One approval decision to commit atomically against a waiting run.
///
/// The commit is bound to the exact state the caller read: the run's
/// revision, its waiting state and node, and the waiting-step revision (the
/// sequence number of the waiting event). A decision that no longer matches
/// is refused without writing anything.
#[derive(Debug, Clone)]
pub struct WorkflowApprovalCommit<'a> {
    /// The run being decided (`update.id` and `event.run_id` must match it).
    pub run_id: &'a str,
    /// The run revision the caller read.
    pub expected_run_revision: &'a str,
    /// The run state the caller saw (the waiting state).
    pub expected_state: &'a str,
    /// The node whose waiting step is decided.
    pub node: &'a str,
    /// The waiting-step revision: the sequence number of the waiting event.
    pub awaiting_seq: i64,
    /// The event kind that opened the waiting step.
    pub waiting_kind: &'a str,
    /// The decision event to append. Its id is deterministic per waiting
    /// step, so a second decision for the same step can never be stored.
    pub event: WorkflowRunEventRow,
    /// The run fields the decision applies.
    pub update: WorkflowRunUpdate<'a>,
}

/// What a plan approval did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkflowPlanApprovalOutcome {
    /// The draft plan was approved and stamped with the approval time.
    Approved(WorkflowPlanRow),
    /// No plan with that workflow id and version exists.
    NotFound,
    /// The plan is not a draft; its stored state was left untouched.
    NotDraft { state: String },
}

/// One bounded keyset-paginated page of workflow triggers.
///
/// Pass `next_cursor` back to [`WorkflowRepository::list_workflow_triggers_page`]
/// to continue in the same stable `(created_at, record_id)` order. A missing
/// cursor marks the end of the current listing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkflowTriggerPage {
    pub triggers: Vec<WorkflowTriggerRow>,
    pub next_cursor: Option<String>,
}

/// Maximum number of rows returned by one workflow-trigger page query.
pub const WORKFLOW_TRIGGER_PAGE_MAX: usize = 500;

/// What an atomic approval commit did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkflowApprovalCommitOutcome {
    /// The decision event was appended as `seq` and the run was updated.
    Applied { seq: i64 },
    /// The run no longer exists.
    RunNotFound,
    /// The run revision changed since the caller read it (a cancel, a newer
    /// park, or another decision landed first).
    StaleRevision,
    /// The run is no longer in the expected waiting state on the expected
    /// node.
    NotWaiting,
    /// The waiting step is no longer current (its event is gone or is not
    /// the waiting event the caller bound to).
    WaitingStepChanged,
    /// A decision was already recorded for this waiting step.
    AlreadyDecided,
}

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
    /// Approve one draft plan version: flip its state to `approved` and
    /// stamp `approved_at` in one compare-and-set on the stored row. A plan
    /// that is no longer a draft is refused instead of being re-stamped, so
    /// an approval always refers to the exact content that was read.
    async fn approve_workflow_plan(
        &self,
        workflow_id: &str,
        version: i64,
        approved_at: &str,
    ) -> Result<WorkflowPlanApprovalOutcome>;
    async fn insert_workflow_run(&self, row: &WorkflowRunRow) -> Result<()>;
    async fn get_workflow_run(&self, id: &str) -> Result<Option<WorkflowRunRow>>;
    async fn list_workflow_runs(
        &self,
        workflow_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<WorkflowRunRow>>;
    async fn update_workflow_run(&self, update: WorkflowRunUpdate<'_>) -> Result<bool>;
    /// Commit one approval decision atomically: in ONE transaction re-read
    /// the run and its waiting step, refuse a stale revision, an
    /// already-decided step or a run that is no longer waiting, append the
    /// decision event and update the run together.
    ///
    /// A failure (guard or storage error) leaves both the event log and the
    /// run unchanged - unlike two separate writes, where a durable decision
    /// event could be left behind for a run that never moved.
    async fn commit_workflow_approval(
        &self,
        commit: WorkflowApprovalCommit<'_>,
    ) -> Result<WorkflowApprovalCommitOutcome>;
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
    /// Return one bounded trigger page ordered by `created_at`, then record ID.
    /// `None` leaves workflow IDs unfiltered. `Some` returns only rows whose
    /// workflow ID is in the supplied slice, including no rows for an empty
    /// slice. The cursor is opaque and must be taken from a previous page with
    /// the same workflow filter. Implementors clamp `limit` to
    /// [`WORKFLOW_TRIGGER_PAGE_MAX`].
    async fn list_workflow_triggers_page(
        &self,
        workflow_ids: Option<&[String]>,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<WorkflowTriggerPage>;
    async fn get_workflow_trigger(&self, id: &str) -> Result<Option<WorkflowTriggerRow>>;
    async fn set_workflow_trigger_state(&self, id: &str, state: &str) -> Result<bool>;
    async fn mark_workflow_trigger_fired(&self, id: &str, due_at: Option<&str>) -> Result<bool>;
    /// Atomically admit one trigger occurrence: when the trigger still
    /// exists, is enabled and armed, create `run` and move the trigger to
    /// `fired` (stamping `last_fired_at`, clearing `due_at`) in ONE
    /// transaction. Returns false when the guard refuses; nothing is written
    /// then, so two concurrent fires can never both admit an occurrence.
    async fn admit_trigger_occurrence(
        &self,
        trigger_id: &str,
        run: &WorkflowRunRow,
    ) -> Result<bool>;
    async fn delete_workflow_trigger(&self, id: &str) -> Result<bool>;
    async fn insert_workflow_quarantine(&self, row: &WorkflowQuarantineRow) -> Result<()>;
    async fn list_workflow_quarantine(&self, limit: usize) -> Result<Vec<WorkflowQuarantineRow>>;
    async fn get_workflow_quarantine(&self, id: &str) -> Result<Option<WorkflowQuarantineRow>>;
    async fn resolve_workflow_quarantine(&self, id: &str, state: &str) -> Result<bool>;
    async fn insert_workflow_worktree(&self, row: &WorkflowWorktreeRow) -> Result<()>;
    async fn list_workflow_worktrees(&self, run_id: &str) -> Result<Vec<WorkflowWorktreeRow>>;
    async fn release_workflow_worktree(&self, run_id: &str, node: &str) -> Result<bool>;
}
