//! Workflow node approvals: a typed decision bound to one waiting step.
//!
//! An approval is never an execution result. The waiting step is identified
//! by the sequence number of its durable `run.awaiting_approval` event, and
//! the decision is persisted as its own run event before the run state moves.
//! A missing or unknown decision, a stale revision, a second decision for the
//! same waiting step, or a decision for a run that is no longer waiting all
//! fail with a typed error instead of opening the gate.

use phoenix_core::{PhoenixError, Result};
use phoenix_security::identity::PrincipalKind;
use phoenix_storage_surrealdb::{
    WorkflowApprovalCommit, WorkflowApprovalCommitOutcome, WorkflowRepository, WorkflowRunEventRow,
    WorkflowRunUpdate,
};
use serde_json::{json, Value};

use phoenix_api_kernel::workflow_executor::{
    is_terminal_run_state, RunApprovalLedger, APPROVED_EVENT, AWAITING_APPROVAL_EVENT,
    AWAITING_APPROVAL_STATE, REJECTED_EVENT, RUN_EVENT_READ_LIMIT,
};

/// A node approval decision. Anything else is a request error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalDecision {
    #[serde(alias = "approve", alias = "accept", alias = "yes")]
    Approved,
    #[serde(alias = "reject", alias = "deny", alias = "no")]
    Rejected,
}

impl ApprovalDecision {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::Rejected => "rejected",
        }
    }

    #[must_use]
    pub fn approved(self) -> bool {
        self == Self::Approved
    }
}

/// The applied approval, returned to the route for its response body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalOutcome {
    pub run_id: String,
    pub node: String,
    pub decision: ApprovalDecision,
    /// The waiting-step revision the decision was bound to.
    pub awaiting_seq: i64,
}

/// Parse the `decision` field of the request body. A missing or unknown
/// value is an error - never a default approval.
///
/// # Errors
/// Returns [`PhoenixError::Invalid`] when `decision` is missing or is not one
/// of the accepted approval words.
pub fn parse_decision(body: &Value) -> Result<ApprovalDecision> {
    let Some(raw) = body.get("decision") else {
        return Err(PhoenixError::Invalid(
            "the `decision` field is required (`approved` or `rejected`)".to_string(),
        ));
    };
    serde_json::from_value(raw.clone()).map_err(|_| {
        PhoenixError::Invalid("the `decision` must be `approved` or `rejected`".to_string())
    })
}

/// Decide the run's current waiting step.
///
/// The decision event and the run move (to `running` when approved, to
/// `failed` when rejected) are committed together by
/// [`WorkflowRepository::commit_workflow_approval`], fenced on the revision
/// that was read: either both are durable or neither is. The reason recorded
/// on a rejection is the same string stored in the decision event, so the
/// executor's approval ledger and the run error agree.
///
/// # Errors
/// Returns [`PhoenixError::NotFound`] for an unknown run,
/// [`PhoenixError::Conflict`] when the run is terminal, is not waiting on this
/// node, has a different waiting-step revision, was already decided, or
/// changed concurrently, and [`PhoenixError::Storage`] when the durable
/// records cannot be read or written.
pub async fn decide_approval(
    workflows: &dyn WorkflowRepository,
    run_id: &str,
    node_id: &str,
    decision: ApprovalDecision,
    expected_revision: i64,
    actor_id: &str,
    actor_kind: PrincipalKind,
    note: Option<&str>,
) -> Result<ApprovalOutcome> {
    // Read the event log BEFORE the run row: the decision binds to the
    // waiting-step revision seen here, and the row read afterwards supplies
    // the fence. If a re-park lands in between, the decision is bound to the
    // older revision (ignored by the executor) rather than to a newer one.
    let events = workflows
        .list_workflow_run_events(run_id, RUN_EVENT_READ_LIMIT)
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
    let ledger = RunApprovalLedger::from_events(&events);
    let run = workflows
        .get_workflow_run(run_id)
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
        .ok_or_else(|| PhoenixError::NotFound {
            entity: "workflow run",
            id: run_id.to_string(),
        })?;
    if is_terminal_run_state(&run.state) {
        return Err(PhoenixError::Conflict(format!(
            "the run is already terminal (`{}`) and cannot be decided",
            run.state
        )));
    }
    if run.state != AWAITING_APPROVAL_STATE {
        return Err(PhoenixError::Conflict(format!(
            "the run is not waiting for an approval (state `{}`)",
            run.state
        )));
    }
    if run.current_node.as_deref() != Some(node_id) {
        return Err(PhoenixError::Conflict(format!(
            "the run is waiting on `{}`, not `{node_id}`",
            run.current_node.as_deref().unwrap_or("no node")
        )));
    }
    let awaiting_seq = ledger.current_awaiting(node_id).ok_or_else(|| {
        PhoenixError::Conflict(
            "the run has no current waiting step for this node; advance it first".to_string(),
        )
    })?;
    if expected_revision != awaiting_seq {
        return Err(PhoenixError::Conflict(format!(
            "stale approval: the current waiting step is revision {awaiting_seq}, not {expected_revision}"
        )));
    }
    if let Some(existing) = ledger.decision(awaiting_seq) {
        return Err(PhoenixError::Conflict(format!(
            "the waiting step {awaiting_seq} was already decided as {}",
            if existing.approved {
                "approved"
            } else {
                "rejected"
            }
        )));
    }
    let rejected = decision == ApprovalDecision::Rejected;
    // One canonical reason string: the run error and the decision event carry
    // the same value, so the executor's ledger and the run never disagree.
    let trimmed_note = note.map(str::trim).filter(|note| !note.is_empty());
    let reason = if rejected {
        Some(match trimmed_note {
            Some(note) => format!("node `{node_id}` was rejected by the owner: {note}"),
            None => format!("node `{node_id}` was rejected by the owner"),
        })
    } else {
        trimmed_note.map(str::to_owned)
    };
    let event = WorkflowRunEventRow {
        // Deterministic: a concurrent second decision for the same waiting
        // step collides with this record instead of creating a second one.
        id: format!("wre_appr_{run_id}_{awaiting_seq}"),
        run_id: run_id.to_string(),
        seq: 0,
        kind: if rejected {
            REJECTED_EVENT
        } else {
            APPROVED_EVENT
        }
        .to_string(),
        node: Some(node_id.to_string()),
        message: reason.clone(),
        payload: json!({
            "node": node_id,
            "decision": decision.as_str(),
            "actor_id": actor_id,
            "actor_kind": actor_kind,
            "awaiting_seq": awaiting_seq,
            "reason": reason,
        })
        .to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let now = chrono::Utc::now().to_rfc3339();
    let outcome = workflows
        .commit_workflow_approval(WorkflowApprovalCommit {
            run_id,
            expected_run_revision: run.revision(),
            expected_state: AWAITING_APPROVAL_STATE,
            node: node_id,
            awaiting_seq,
            waiting_kind: AWAITING_APPROVAL_EVENT,
            event,
            update: WorkflowRunUpdate {
                id: run_id,
                state: Some(if rejected { "failed" } else { "running" }),
                current_node: Some(node_id),
                error: if rejected {
                    reason.as_deref().map(Some)
                } else {
                    None
                },
                ended_at: if rejected {
                    Some(Some(now.as_str()))
                } else {
                    None
                },
                ..Default::default()
            },
        })
        .await?;
    match outcome {
        WorkflowApprovalCommitOutcome::Applied { .. } => Ok(ApprovalOutcome {
            run_id: run_id.to_string(),
            node: node_id.to_string(),
            decision,
            awaiting_seq,
        }),
        WorkflowApprovalCommitOutcome::RunNotFound => Err(PhoenixError::NotFound {
            entity: "workflow run",
            id: run_id.to_string(),
        }),
        WorkflowApprovalCommitOutcome::StaleRevision => Err(PhoenixError::Conflict(
            "the run changed while the approval was being recorded; the decision was not applied"
                .to_string(),
        )),
        WorkflowApprovalCommitOutcome::NotWaiting => Err(PhoenixError::Conflict(
            "the run is no longer waiting for this approval".to_string(),
        )),
        WorkflowApprovalCommitOutcome::WaitingStepChanged => Err(PhoenixError::Conflict(
            "the waiting step changed; the decision was not applied".to_string(),
        )),
        WorkflowApprovalCommitOutcome::AlreadyDecided => Err(PhoenixError::Conflict(format!(
            "the waiting step {awaiting_seq} was already decided"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_storage_surrealdb::{
        WorkflowPlanApprovalOutcome, WorkflowPlanRow, WorkflowQuarantineRow, WorkflowRow,
        WorkflowRunRow, WorkflowTriggerRow, WorkflowWorktreeRow,
    };
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Mutex;

    /// In-memory `WorkflowRepository` for the approval slice: runs and events
    /// are real, every other capability fails loudly instead of pretending.
    #[derive(Default)]
    struct FakeWorkflowRepository {
        runs: Mutex<HashMap<String, WorkflowRunRow>>,
        events: Mutex<Vec<WorkflowRunEventRow>>,
        fail_appends: AtomicBool,
        /// Applied to the run right before the next update's compare-and-set,
        /// simulating a concurrent writer (a cancel) landing in between.
        race_on_update: Mutex<Option<String>>,
        revisions: AtomicU64,
    }

    impl FakeWorkflowRepository {
        fn with_run(self, run: WorkflowRunRow) -> Self {
            self.runs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(run.id.clone(), run);
            self
        }

        fn with_event(self, event: WorkflowRunEventRow) -> Self {
            self.events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(event);
            self
        }

        fn fail_appends(&self) {
            self.fail_appends.store(true, Ordering::SeqCst);
        }

        fn race_state_on_update(&self, state: &str) {
            *self
                .race_on_update
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(state.to_string());
        }

        fn run(&self, id: &str) -> WorkflowRunRow {
            self.runs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(id)
                .cloned()
                .expect("the fixture run exists")
        }

        fn events_for(&self, run_id: &str) -> Vec<WorkflowRunEventRow> {
            let mut events: Vec<_> = self
                .events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .filter(|event| event.run_id == run_id)
                .cloned()
                .collect();
            events.sort_by_key(|event| event.seq);
            events
        }

        fn next_revision(&self) -> String {
            format!("rev-{}", self.revisions.fetch_add(1, Ordering::SeqCst))
        }

        /// Apply the configured concurrent writer to `id`, if any.
        fn race_if_configured(&self, runs: &mut HashMap<String, WorkflowRunRow>, id: &str) {
            let raced = self
                .race_on_update
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            if let (Some(state), Some(run)) = (raced, runs.get_mut(id)) {
                run.state = state;
                run.updated_at = Some(self.next_revision());
            }
        }
    }

    fn apply_update(run: &mut WorkflowRunRow, update: WorkflowRunUpdate<'_>) {
        if let Some(state) = update.state {
            run.state = state.into();
        }
        if let Some(node) = update.current_node {
            run.current_node = Some(node.into());
        }
        if let Some(results) = update.results {
            run.results = results.into();
        }
        if let Some(signals) = update.signals {
            run.signals = signals.into();
        }
        if let Some(events) = update.events {
            run.events = events.into();
        }
        if let Some(drift) = update.drift {
            run.drift = drift.into();
        }
        if let Some(error) = update.error {
            run.error = error.map(str::to_owned);
        }
        if let Some(ended_at) = update.ended_at {
            run.ended_at = ended_at.map(str::to_owned);
        }
    }

    fn unmodelled<T>() -> Result<T> {
        Err(PhoenixError::Storage(
            "the fake repository does not model this operation".into(),
        ))
    }

    #[async_trait::async_trait]
    impl WorkflowRepository for FakeWorkflowRepository {
        async fn insert_workflow(&self, _row: &WorkflowRow) -> Result<()> {
            unmodelled()
        }
        async fn get_workflow(&self, _id: &str) -> Result<Option<WorkflowRow>> {
            unmodelled()
        }
        async fn list_workflows(&self, _limit: usize) -> Result<Vec<WorkflowRow>> {
            unmodelled()
        }
        async fn delete_workflow(&self, _id: &str) -> Result<bool> {
            unmodelled()
        }
        async fn insert_workflow_plan(&self, _row: &WorkflowPlanRow) -> Result<()> {
            unmodelled()
        }
        async fn list_workflow_plans(&self, _workflow_id: &str) -> Result<Vec<WorkflowPlanRow>> {
            unmodelled()
        }
        async fn get_workflow_plan(
            &self,
            _workflow_id: &str,
            _version: i64,
        ) -> Result<Option<WorkflowPlanRow>> {
            unmodelled()
        }
        async fn approve_workflow_plan(
            &self,
            _workflow_id: &str,
            _version: i64,
            _approved_at: &str,
        ) -> Result<WorkflowPlanApprovalOutcome> {
            unmodelled()
        }
        async fn insert_workflow_run(&self, row: &WorkflowRunRow) -> Result<()> {
            self.runs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(row.id.clone(), row.clone());
            Ok(())
        }
        async fn get_workflow_run(&self, id: &str) -> Result<Option<WorkflowRunRow>> {
            Ok(self
                .runs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(id)
                .cloned())
        }
        async fn list_workflow_runs(
            &self,
            _workflow_id: Option<&str>,
            _limit: usize,
        ) -> Result<Vec<WorkflowRunRow>> {
            unmodelled()
        }
        async fn update_workflow_run(&self, update: WorkflowRunUpdate<'_>) -> Result<bool> {
            let mut runs = self
                .runs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            self.race_if_configured(&mut runs, update.id);
            let Some(run) = runs.get_mut(update.id) else {
                return Ok(false);
            };
            if let Some(expected) = update.expected_updated_at {
                if run.revision() != expected {
                    return Ok(false);
                }
            }
            apply_update(run, update);
            run.updated_at = Some(self.next_revision());
            Ok(true)
        }
        async fn commit_workflow_approval(
            &self,
            commit: WorkflowApprovalCommit<'_>,
        ) -> Result<WorkflowApprovalCommitOutcome> {
            if self.fail_appends.load(Ordering::SeqCst) {
                return Err(PhoenixError::Storage(
                    "injected approval write failure".into(),
                ));
            }
            let mut runs = self
                .runs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // A concurrent writer (a cancel) landing between the caller's read
            // and this commit.
            self.race_if_configured(&mut runs, commit.run_id);
            let Some(run) = runs.get_mut(commit.run_id) else {
                return Ok(WorkflowApprovalCommitOutcome::RunNotFound);
            };
            if run.revision() != commit.expected_run_revision {
                return Ok(WorkflowApprovalCommitOutcome::StaleRevision);
            }
            if run.state != commit.expected_state
                || run.current_node.as_deref() != Some(commit.node)
            {
                return Ok(WorkflowApprovalCommitOutcome::NotWaiting);
            }
            let mut events = self
                .events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if events.iter().any(|event| event.id == commit.event.id) {
                return Ok(WorkflowApprovalCommitOutcome::AlreadyDecided);
            }
            if !events.iter().any(|event| {
                event.run_id == commit.run_id
                    && event.seq == commit.awaiting_seq
                    && event.kind == commit.waiting_kind
            }) {
                return Ok(WorkflowApprovalCommitOutcome::WaitingStepChanged);
            }
            let seq = events
                .iter()
                .filter(|event| event.run_id == commit.run_id)
                .map(|event| event.seq)
                .max()
                .unwrap_or(0)
                + 1;
            events.push(WorkflowRunEventRow {
                seq,
                ..commit.event.clone()
            });
            apply_update(run, commit.update);
            run.updated_at = Some(self.next_revision());
            Ok(WorkflowApprovalCommitOutcome::Applied { seq })
        }
        async fn bind_run_project(&self, _id: &str, _project_id: &str) -> Result<bool> {
            unmodelled()
        }
        async fn append_workflow_run_event(&self, event: &WorkflowRunEventRow) -> Result<i64> {
            if self.fail_appends.load(Ordering::SeqCst) {
                return Err(PhoenixError::Storage(
                    "injected approval write failure".into(),
                ));
            }
            let mut events = self
                .events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if events.iter().any(|existing| existing.id == event.id) {
                return Err(PhoenixError::Storage(
                    "a record with that id already exists".into(),
                ));
            }
            let seq = events
                .iter()
                .filter(|existing| existing.run_id == event.run_id)
                .map(|existing| existing.seq)
                .max()
                .unwrap_or(0)
                + 1;
            events.push(WorkflowRunEventRow {
                seq,
                ..event.clone()
            });
            Ok(seq)
        }
        async fn list_workflow_run_events(
            &self,
            run_id: &str,
            limit: usize,
        ) -> Result<Vec<WorkflowRunEventRow>> {
            Ok(self.events_for(run_id).into_iter().take(limit).collect())
        }
        async fn insert_workflow_trigger(&self, _row: &WorkflowTriggerRow) -> Result<()> {
            unmodelled()
        }
        async fn list_workflow_triggers(
            &self,
            _workflow_id: Option<&str>,
        ) -> Result<Vec<WorkflowTriggerRow>> {
            unmodelled()
        }
        async fn list_workflow_triggers_page(
            &self,
            _workflow_ids: Option<&[String]>,
            _cursor: Option<&str>,
            _limit: usize,
        ) -> Result<phoenix_storage_surrealdb::WorkflowTriggerPage> {
            unmodelled()
        }
        async fn get_workflow_trigger(&self, _id: &str) -> Result<Option<WorkflowTriggerRow>> {
            unmodelled()
        }
        async fn set_workflow_trigger_state(&self, _id: &str, _state: &str) -> Result<bool> {
            unmodelled()
        }
        async fn mark_workflow_trigger_fired(
            &self,
            _id: &str,
            _due_at: Option<&str>,
        ) -> Result<bool> {
            unmodelled()
        }
        async fn admit_trigger_occurrence(
            &self,
            _trigger_id: &str,
            _run: &WorkflowRunRow,
        ) -> Result<bool> {
            unmodelled()
        }
        async fn delete_workflow_trigger(&self, _id: &str) -> Result<bool> {
            unmodelled()
        }
        async fn insert_workflow_quarantine(&self, _row: &WorkflowQuarantineRow) -> Result<()> {
            unmodelled()
        }
        async fn list_workflow_quarantine(
            &self,
            _limit: usize,
        ) -> Result<Vec<WorkflowQuarantineRow>> {
            unmodelled()
        }
        async fn get_workflow_quarantine(
            &self,
            _id: &str,
        ) -> Result<Option<WorkflowQuarantineRow>> {
            unmodelled()
        }
        async fn resolve_workflow_quarantine(&self, _id: &str, _state: &str) -> Result<bool> {
            unmodelled()
        }
        async fn insert_workflow_worktree(&self, _row: &WorkflowWorktreeRow) -> Result<()> {
            unmodelled()
        }
        async fn list_workflow_worktrees(&self, _run_id: &str) -> Result<Vec<WorkflowWorktreeRow>> {
            unmodelled()
        }
        async fn release_workflow_worktree(&self, _run_id: &str, _node: &str) -> Result<bool> {
            unmodelled()
        }
    }

    fn run_row(id: &str, state: &str, current_node: Option<&str>) -> WorkflowRunRow {
        WorkflowRunRow {
            id: id.into(),
            workflow_id: "workflow-1".into(),
            plan_version: 1,
            project_id: None,
            state: state.into(),
            current_node: current_node.map(str::to_owned),
            results: "{}".into(),
            signals: "[]".into(),
            events: "[]".into(),
            drift: "{}".into(),
            error: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            started_at: None,
            ended_at: None,
        }
    }

    fn awaiting_event(seq: i64, node: &str) -> WorkflowRunEventRow {
        WorkflowRunEventRow {
            id: format!("wre-awaiting-{seq}"),
            run_id: "run-1".into(),
            seq,
            kind: AWAITING_APPROVAL_EVENT.into(),
            node: Some(node.into()),
            message: None,
            payload: json!({"node": node}).to_string(),
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    fn parked_repository() -> FakeWorkflowRepository {
        FakeWorkflowRepository::default()
            .with_run(run_row("run-1", AWAITING_APPROVAL_STATE, Some("node-a")))
            .with_event(awaiting_event(1, "node-a"))
    }

    async fn decide(
        repository: &FakeWorkflowRepository,
        decision: &str,
    ) -> Result<ApprovalOutcome> {
        let decision = parse_decision(&json!({"decision": decision})).expect("a known decision");
        decide_approval(
            repository,
            "run-1",
            "node-a",
            decision,
            1,
            "owner-1",
            PrincipalKind::Session,
            None,
        )
        .await
    }

    #[test]
    fn the_decision_is_required_and_typed() {
        assert!(parse_decision(&json!({})).is_err());
        assert!(parse_decision(&json!({"decision": "maybe"})).is_err());
        assert!(parse_decision(&json!({"decision": null})).is_err());
        assert_eq!(
            parse_decision(&json!({"decision": "approved"})).unwrap(),
            ApprovalDecision::Approved
        );
        assert_eq!(
            parse_decision(&json!({"decision": "rejected"})).unwrap(),
            ApprovalDecision::Rejected
        );
        assert_eq!(
            parse_decision(&json!({"decision": "approve"})).unwrap(),
            ApprovalDecision::Approved
        );
    }

    #[tokio::test]
    async fn an_approval_moves_the_run_and_is_recorded_once() {
        let repository = parked_repository();
        let outcome = decide(&repository, "approved").await.unwrap();
        assert_eq!(outcome.awaiting_seq, 1);
        let run = repository.run("run-1");
        assert_eq!(run.state, "running");
        assert!(
            !run.results.contains("approved"),
            "the approval is not an execution result"
        );
        let events = repository.events_for("run-1");
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].id, "wre_appr_run-1_1");
        let payload = serde_json::from_str::<Value>(&events[1].payload);
        assert!(payload.is_ok(), "approval event payload must be valid JSON");
        if let Ok(payload) = payload.as_ref() {
            assert_eq!(payload["actor_id"], "owner-1");
            assert_eq!(payload["actor_kind"], "session");
        }
        assert!(
            decide(&repository, "approved").await.is_err(),
            "no double approval"
        );
    }

    #[tokio::test]
    async fn a_stale_expected_revision_is_refused_before_any_write() {
        let repository = parked_repository();
        let error = decide_approval(
            &repository,
            "run-1",
            "node-a",
            ApprovalDecision::Approved,
            0,
            "owner-1",
            PrincipalKind::Session,
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(error, PhoenixError::Conflict(_)));
        assert_eq!(repository.run("run-1").state, AWAITING_APPROVAL_STATE);
        assert_eq!(repository.events_for("run-1").len(), 1);
    }

    #[tokio::test]
    async fn an_approval_after_cancel_is_refused() {
        let repository = FakeWorkflowRepository::default()
            .with_run(run_row("run-1", "cancelled", Some("node-a")))
            .with_event(awaiting_event(1, "node-a"));
        let error = decide(&repository, "approved").await.unwrap_err();
        assert!(matches!(error, PhoenixError::Conflict(_)));
        assert_eq!(repository.events_for("run-1").len(), 1);
    }

    #[tokio::test]
    async fn an_approval_for_another_node_is_refused() {
        let repository = parked_repository();
        let error = decide_approval(
            &repository,
            "run-1",
            "node-b",
            ApprovalDecision::Approved,
            1,
            "owner-1",
            PrincipalKind::Session,
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(error, PhoenixError::Conflict(_)));
    }

    #[tokio::test]
    async fn a_cancel_that_lands_during_the_approval_wins() {
        let repository = parked_repository();
        repository.race_state_on_update("cancelled");
        let error = decide(&repository, "approved").await.unwrap_err();
        assert!(matches!(error, PhoenixError::Conflict(_)));
        assert_eq!(repository.run("run-1").state, "cancelled");
    }

    #[tokio::test]
    async fn a_failed_approval_write_leaves_the_run_unchanged() {
        let repository = parked_repository();
        repository.fail_appends();
        let error = decide(&repository, "approved").await.unwrap_err();
        assert!(matches!(error, PhoenixError::Storage(_)));
        assert_eq!(repository.run("run-1").state, AWAITING_APPROVAL_STATE);
        assert_eq!(repository.events_for("run-1").len(), 1);
    }

    #[tokio::test]
    async fn a_rejection_fails_the_run_with_a_recorded_reason() {
        let repository = parked_repository();
        let outcome = decide(&repository, "rejected").await.unwrap();
        assert_eq!(outcome.decision, ApprovalDecision::Rejected);
        let run = repository.run("run-1");
        assert_eq!(run.state, "failed");
        assert!(run.error.unwrap_or_default().contains("rejected"));
        assert!(run.ended_at.is_some());
    }

    #[tokio::test]
    async fn a_rejection_records_one_reason_on_the_run_and_the_decision_event() {
        let repository = parked_repository();
        let decision = parse_decision(&json!({"decision": "rejected"})).expect("a known decision");
        decide_approval(
            &repository,
            "run-1",
            "node-a",
            decision,
            1,
            "owner-1",
            PrincipalKind::Session,
            Some("  too risky  "),
        )
        .await
        .expect("the rejection is applied");
        let run = repository.run("run-1");
        assert_eq!(run.state, "failed");
        let recorded = run.error.expect("the rejection reason is on the run");
        assert_eq!(
            recorded,
            "node `node-a` was rejected by the owner: too risky"
        );
        let events = repository.events_for("run-1");
        let decision_event = events.last().expect("the decision event");
        let payload: Value =
            serde_json::from_str(&decision_event.payload).expect("the payload is JSON");
        assert_eq!(
            payload["reason"],
            json!(recorded),
            "the event carries the same reason as the run"
        );
        assert!(
            payload.get("note").is_none(),
            "the decision payload has one reason key"
        );
        let ledger = RunApprovalLedger::from_events(&events);
        let record = ledger
            .current_decision("node-a")
            .expect("the executor can observe the decision");
        assert_eq!(record.reason.as_deref(), Some(recorded.as_str()));
    }
}
