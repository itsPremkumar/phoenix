//! F03: workflow approvals are a real, typed, persisted gate; a stale worker
//! cannot overwrite newer state; an unfinished attempt is reconciled, not
//! blindly re-run.
//!
//! Every test talks to the isolated external SurrealDB test store started by
//! `powershell/tests/Run-IsolatedDbTests.ps1`; there is no embedded datastore.

use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use axum::Router;
use phoenix_storage_surrealdb::{
    SurrealRepositories, WorkflowApprovalCommit, WorkflowApprovalCommitOutcome,
    WorkflowPlanApprovalOutcome, WorkflowPlanRow, WorkflowQuarantineRow, WorkflowRepository,
    WorkflowRow, WorkflowRunEventRow, WorkflowRunRow, WorkflowRunUpdate, WorkflowTriggerRow,
    WorkflowWorktreeRow, LOCAL_OWNER_SCOPE,
};
use serde_json::{json, Value};

mod support {
    include!("support/request_simple.rs");
    include!("support/json.rs");
}

use support::{json as response_json, request_simple as request};

use phoenix_api::workflow_executor::{
    RunApprovalLedger, WorkflowExecutor, APPROVED_EVENT, AWAITING_APPROVAL_EVENT,
    AWAITING_APPROVAL_STATE, RECONCILIATION_STATE,
};
use phoenix_core::PhoenixError;

type CoreResult<T> = phoenix_core::Result<T>;

struct Fixture {
    app: Router,
    repositories: SurrealRepositories,
    executor: Arc<WorkflowExecutor>,
}

async fn fixture() -> Fixture {
    fixture_with(false, None).await
}

async fn fixture_with_dispatch() -> Fixture {
    fixture_with(true, None).await
}

async fn fixture_with(dispatch: bool, intercept: Option<Intercept>) -> Fixture {
    let repositories = SurrealRepositories::open_isolated(LOCAL_OWNER_SCOPE)
        .await
        .expect("open the isolated external test store");
    let store = repositories.store_for_owner(LOCAL_OWNER_SCOPE);
    let config = phoenix_config::Config::default();
    let models = phoenix_models::build_router(&config, None, None).expect("build the model router");
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).expect("empty tool registry");
    let agent = Arc::new(phoenix_agent::AgentRunner::new(
        store.clone(),
        config.clone(),
        models.clone(),
        tools.clone(),
    ));
    let executor = Arc::new(WorkflowExecutor::new(
        repositories.workflows.clone(),
        store.clone(),
        agent,
        tools.clone(),
    ));
    // An intercepting repository owns the workflow routes; the executor is
    // not dispatched by them in those tests.
    let workflow_repository: Arc<dyn WorkflowRepository> = match intercept {
        Some(mode) => Arc::new(InterceptingRepository {
            inner: repositories.workflows.clone(),
            mode,
        }),
        None => repositories.workflows.clone(),
    };
    let dispatch = dispatch && intercept.is_none();
    let app = phoenix_api::router_with_extras(
        store,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            workflow_repository: Some(workflow_repository),
            workflow_executor: if dispatch {
                Some(executor.clone())
            } else {
                None
            },
            ..Default::default()
        },
    );
    Fixture {
        app,
        repositories,
        executor,
    }
}

impl Fixture {
    async fn cleanup(self) {
        let database = self.repositories.engine.database().to_string();
        self.repositories
            .engine
            .remove_database(&database)
            .await
            .expect("remove the isolated test database");
    }

    async fn create_workflow(&self, graph: Value) -> String {
        let response = request(
            &self.app,
            "POST",
            "/api/workflows",
            Some(json!({"name": format!("approval-{}", uuid::Uuid::now_v7().simple()), "graph": graph})),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        response_json(response).await["id"]
            .as_str()
            .expect("workflow id")
            .to_string()
    }

    async fn create_plan(&self, workflow_id: &str, graph: Value) -> i64 {
        let response = request(
            &self.app,
            "POST",
            &format!("/api/workflows/{workflow_id}/plans"),
            Some(json!({"graph": graph})),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        response_json(response).await["version"]
            .as_i64()
            .expect("plan version")
    }

    async fn start_run(&self, workflow_id: &str, plan_version: Option<i64>) -> Value {
        let mut body = json!({"workflow_id": workflow_id});
        if let Some(version) = plan_version {
            body["plan_version"] = json!(version);
        }
        let response = request(&self.app, "POST", "/api/workflows/runs", Some(body)).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        response_json(response).await
    }

    async fn run(&self, run_id: &str) -> WorkflowRunRow {
        self.repositories
            .workflows
            .get_workflow_run(run_id)
            .await
            .expect("read the run")
            .expect("the run exists")
    }

    async fn events(&self, run_id: &str) -> Vec<WorkflowRunEventRow> {
        self.repositories
            .workflows
            .list_workflow_run_events(run_id, 10_000)
            .await
            .expect("read the run events")
    }

    async fn awaiting_seq(&self, run_id: &str) -> i64 {
        self.events(run_id)
            .await
            .iter()
            .filter(|event| event.kind == AWAITING_APPROVAL_EVENT)
            .map(|event| event.seq)
            .max()
            .expect("the run recorded a waiting step")
    }

    async fn decide(&self, run_id: &str, node: &str, body: Value) -> axum::response::Response {
        request(
            &self.app,
            "POST",
            &format!("/api/workflows/runs/{run_id}/approvals/{node}"),
            Some(body),
        )
        .await
    }

    /// Admit and advance a run until it parks on its approval node.
    async fn park(&self, graph: Value) -> String {
        let workflow = self.create_workflow(graph.clone()).await;
        let version = self.create_plan(&workflow, graph).await;
        let run = self.start_run(&workflow, Some(version)).await;
        let run_id = run["id"].as_str().expect("run id").to_string();
        assert_eq!(
            self.executor.advance_run(&run_id).await,
            AWAITING_APPROVAL_STATE
        );
        run_id
    }

    async fn wait_for_state(&self, run_id: &str, expected: &str) -> WorkflowRunRow {
        for _ in 0..400 {
            let run = self.run(run_id).await;
            if run.state == expected {
                return run;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!(
            "run `{run_id}` did not reach `{expected}` (currently `{}`)",
            self.run(run_id).await.state
        );
    }
}

fn approval_graph() -> Value {
    json!({"nodes": {"gate": {"type": "approval"}}, "edges": []})
}

// ---------------------------------------------------------------------------
// Route-level approval contract
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_missing_decision_is_a_bad_request() {
    let fixture = fixture().await;
    let run_id = fixture.park(approval_graph()).await;
    let response = fixture.decide(&run_id, "gate", json!({})).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(fixture.run(&run_id).await.state, AWAITING_APPROVAL_STATE);
    fixture.cleanup().await;
}

#[tokio::test]
async fn an_unknown_decision_is_a_bad_request() {
    let fixture = fixture().await;
    let run_id = fixture.park(approval_graph()).await;
    let response = fixture
        .decide(&run_id, "gate", json!({"decision": "maybe"}))
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(fixture.run(&run_id).await.state, AWAITING_APPROVAL_STATE);
    fixture.cleanup().await;
}

#[tokio::test]
async fn a_stale_waiting_step_revision_is_a_conflict() {
    let fixture = fixture().await;
    let run_id = fixture.park(approval_graph()).await;
    let stale = fixture.awaiting_seq(&run_id).await - 1;
    let response = fixture
        .decide(
            &run_id,
            "gate",
            json!({"decision": "approved", "expected_revision": stale}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(fixture.run(&run_id).await.state, AWAITING_APPROVAL_STATE);
    fixture.cleanup().await;
}

#[tokio::test]
async fn a_second_approval_is_a_conflict() {
    let fixture = fixture().await;
    let run_id = fixture.park(approval_graph()).await;
    let first = fixture
        .decide(&run_id, "gate", json!({"decision": "approved"}))
        .await;
    assert_eq!(first.status(), StatusCode::OK);
    let second = fixture
        .decide(&run_id, "gate", json!({"decision": "approved"}))
        .await;
    assert_eq!(second.status(), StatusCode::CONFLICT);
    let decisions = fixture
        .events(&run_id)
        .await
        .into_iter()
        .filter(|event| event.kind == APPROVED_EVENT)
        .count();
    assert_eq!(decisions, 1, "one decision per waiting step");
    fixture.cleanup().await;
}

#[tokio::test]
async fn an_approval_after_cancel_is_a_conflict() {
    let fixture = fixture().await;
    let run_id = fixture.park(approval_graph()).await;
    let cancelled = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/runs/{run_id}/cancel"),
        Some(json!({})),
    )
    .await;
    assert_eq!(cancelled.status(), StatusCode::OK);
    let response = fixture
        .decide(&run_id, "gate", json!({"decision": "approved"}))
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(fixture.run(&run_id).await.state, "cancelled");
    fixture.cleanup().await;
}

#[tokio::test]
async fn a_cancel_during_the_approval_commit_wins() {
    let fixture = fixture_with(false, Some(Intercept::CancelBeforeCommit)).await;
    let run_id = fixture.park(approval_graph()).await;
    let response = fixture
        .decide(&run_id, "gate", json!({"decision": "approved"}))
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(fixture.run(&run_id).await.state, "cancelled");
    let decisions = fixture
        .events(&run_id)
        .await
        .into_iter()
        .filter(|event| event.kind == APPROVED_EVENT)
        .count();
    assert_eq!(decisions, 0, "a lost race records no decision");
    fixture.cleanup().await;
}

#[tokio::test]
async fn a_failed_approval_commit_is_a_typed_server_error_and_changes_nothing() {
    let fixture = fixture_with(false, Some(Intercept::FailCommit)).await;
    let run_id = fixture.park(approval_graph()).await;
    let events_before = fixture.events(&run_id).await.len();
    let response = fixture
        .decide(&run_id, "gate", json!({"decision": "approved"}))
        .await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = response_json(response).await;
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("injected approval commit failure"),
        "{body}"
    );
    assert_eq!(fixture.run(&run_id).await.state, AWAITING_APPROVAL_STATE);
    assert_eq!(fixture.events(&run_id).await.len(), events_before);
    fixture.cleanup().await;
}

#[tokio::test]
async fn a_rejection_fails_the_run_with_its_recorded_reason() {
    let fixture = fixture().await;
    let run_id = fixture.park(approval_graph()).await;
    let response = fixture
        .decide(
            &run_id,
            "gate",
            json!({"decision": "rejected", "note": "too risky"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response_json(response).await;
    assert_eq!(body["decision"], json!("rejected"));
    assert_eq!(body["approved"], json!(false));
    let run = fixture.run(&run_id).await;
    assert_eq!(run.state, "failed");
    let recorded = run.error.expect("the run records why it failed");
    assert!(recorded.contains("too risky"), "{recorded}");
    let events = fixture.events(&run_id).await;
    let ledger = RunApprovalLedger::from_events(&events);
    let decision = ledger
        .current_decision("gate")
        .expect("the decision is observable in the approval record");
    assert!(!decision.approved);
    assert_eq!(decision.reason.as_deref(), Some(recorded.as_str()));
    fixture.cleanup().await;
}

#[tokio::test]
async fn an_approval_is_recorded_separately_from_the_results() {
    let fixture = fixture().await;
    let run_id = fixture.park(approval_graph()).await;
    let awaiting = fixture.awaiting_seq(&run_id).await;
    let response = fixture
        .decide(&run_id, "gate", json!({"decision": "approved"}))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let run = fixture.run(&run_id).await;
    assert_eq!(run.state, "running");
    assert_eq!(
        run.results, "{}",
        "an approval is never an execution result"
    );
    let events = fixture.events(&run_id).await;
    let decision = events
        .iter()
        .find(|event| event.kind == APPROVED_EVENT)
        .expect("the decision event");
    let payload: Value =
        serde_json::from_str(&decision.payload).expect("the decision payload is JSON");
    assert_eq!(payload["awaiting_seq"], json!(awaiting));
    fixture.cleanup().await;
}

#[tokio::test]
async fn an_approved_run_advances() {
    let fixture = fixture_with_dispatch().await;
    let workflow = fixture
        .create_workflow(json!({
            "nodes": {"gate": {"type": "approval"}, "after": {"type": "pass"}},
            "edges": [["gate", "after"]],
        }))
        .await;
    let version = fixture
        .create_plan(
            &workflow,
            json!({
                "nodes": {"gate": {"type": "approval"}, "after": {"type": "pass"}},
                "edges": [["gate", "after"]],
            }),
        )
        .await;
    let run = fixture.start_run(&workflow, Some(version)).await;
    let run_id = run["id"].as_str().expect("run id").to_string();
    fixture
        .wait_for_state(&run_id, AWAITING_APPROVAL_STATE)
        .await;
    let response = fixture
        .decide(&run_id, "gate", json!({"decision": "approved"}))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let completed = fixture.wait_for_state(&run_id, "completed").await;
    assert_eq!(completed.state, "completed");
    let results: Value =
        serde_json::from_str(&fixture.run(&run_id).await.results).expect("results are JSON");
    assert!(
        results.get("after").is_some(),
        "the next node ran: {results}"
    );
    fixture.cleanup().await;
}

// ---------------------------------------------------------------------------
// Fencing and reconciliation
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_stale_worker_completion_cannot_overwrite_a_newer_state() {
    let fixture = fixture().await;
    let graph = json!({"nodes": {"work": {"type": "pass"}}, "edges": []});
    let workflow = fixture.create_workflow(graph.clone()).await;
    let version = fixture.create_plan(&workflow, graph).await;
    let run = fixture.start_run(&workflow, Some(version)).await;
    let run_id = run["id"].as_str().expect("run id").to_string();
    // A worker reads the run and begins the node.
    let stale_revision = fixture.run(&run_id).await.revision().to_string();
    let started = WorkflowRunEventRow {
        id: format!("wre_{}", uuid::Uuid::now_v7().simple()),
        run_id: run_id.clone(),
        seq: 0,
        kind: "node.started".into(),
        node: Some("work".into()),
        message: None,
        payload: json!({"attempt": "wfa_stale"}).to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    fixture
        .repositories
        .workflows
        .append_workflow_run_event(&started)
        .await
        .expect("record the started attempt");
    // A newer writer cancels the run while the worker is still executing.
    assert!(fixture
        .repositories
        .workflows
        .update_workflow_run(WorkflowRunUpdate {
            id: &run_id,
            state: Some("cancelled"),
            expected_updated_at: Some(&stale_revision),
            ..WorkflowRunUpdate::default()
        })
        .await
        .expect("cancel applies"));
    // The stale worker's late completion is rejected, not merged.
    let applied = fixture
        .repositories
        .workflows
        .update_workflow_run(WorkflowRunUpdate {
            id: &run_id,
            state: Some("running"),
            current_node: Some("work"),
            results: Some("{\"work\":{\"ok\":true}}"),
            expected_updated_at: Some(&stale_revision),
            ..WorkflowRunUpdate::default()
        })
        .await
        .expect("the fence answers instead of failing");
    assert!(!applied, "a stale worker cannot commit");
    let stored = fixture.run(&run_id).await;
    assert_eq!(stored.state, "cancelled");
    assert_eq!(stored.results, "{}", "the stale result was not applied");
    // The executor also refuses to advance a terminal run.
    assert_eq!(fixture.executor.advance_run(&run_id).await, "cancelled");
    fixture.cleanup().await;
}

#[tokio::test]
async fn an_unfinished_attempt_is_quarantined_for_reconciliation_instead_of_rerun() {
    let fixture = fixture().await;
    // A tool node with an unknown tool: re-running it would fail the run, so
    // `awaiting_reconciliation` proves the executor did not run it again.
    let graph = json!({
        "nodes": {"effect": {"type": "tool", "prompt": "{\"tool\": \"missing-tool\"}"}},
        "edges": [],
    });
    let workflow = fixture.create_workflow(graph.clone()).await;
    let version = fixture.create_plan(&workflow, graph).await;
    let run = fixture.start_run(&workflow, Some(version)).await;
    let run_id = run["id"].as_str().expect("run id").to_string();
    let started = WorkflowRunEventRow {
        id: format!("wre_{}", uuid::Uuid::now_v7().simple()),
        run_id: run_id.clone(),
        seq: 0,
        kind: "node.started".into(),
        node: Some("effect".into()),
        message: None,
        payload: json!({"attempt": "wfa_unknown"}).to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    fixture
        .repositories
        .workflows
        .append_workflow_run_event(&started)
        .await
        .expect("record the started attempt");
    assert_eq!(
        fixture.executor.advance_run(&run_id).await,
        RECONCILIATION_STATE
    );
    let stored = fixture.run(&run_id).await;
    assert_eq!(stored.state, RECONCILIATION_STATE);
    assert_eq!(stored.current_node.as_deref(), Some("effect"));
    assert_eq!(stored.results, "{}", "the node was not re-executed");
    let quarantine = fixture
        .repositories
        .workflows
        .list_workflow_quarantine(100)
        .await
        .expect("read the quarantine");
    let for_run: Vec<_> = quarantine
        .iter()
        .filter(|record| record.run_id.as_deref() == Some(run_id.as_str()))
        .collect();
    assert_eq!(for_run.len(), 1, "the unknown result is quarantined once");
    assert_eq!(for_run[0].kind, "workflow.node.unknown_result");
    let events = fixture.events(&run_id).await;
    assert!(events.iter().any(|event| {
        event.kind == "node.reconciliation_required" && event.node.as_deref() == Some("effect")
    }));
    // A second advance records nothing new and still never runs the node.
    assert_eq!(
        fixture.executor.advance_run(&run_id).await,
        RECONCILIATION_STATE
    );
    let quarantine = fixture
        .repositories
        .workflows
        .list_workflow_quarantine(100)
        .await
        .expect("read the quarantine");
    assert_eq!(
        quarantine
            .iter()
            .filter(|record| record.run_id.as_deref() == Some(run_id.as_str()))
            .count(),
        1
    );
    fixture.cleanup().await;
}

// ---------------------------------------------------------------------------
// An intercepting repository: injects a concurrent cancel or a storage
// failure between the approval's read and its atomic commit.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Intercept {
    FailCommit,
    CancelBeforeCommit,
}

struct InterceptingRepository {
    inner: Arc<dyn WorkflowRepository>,
    mode: Intercept,
}

#[async_trait::async_trait]
impl WorkflowRepository for InterceptingRepository {
    async fn insert_workflow(&self, row: &WorkflowRow) -> CoreResult<()> {
        self.inner.insert_workflow(row).await
    }
    async fn get_workflow(&self, id: &str) -> CoreResult<Option<WorkflowRow>> {
        self.inner.get_workflow(id).await
    }
    async fn list_workflows(&self, limit: usize) -> CoreResult<Vec<WorkflowRow>> {
        self.inner.list_workflows(limit).await
    }
    async fn delete_workflow(&self, id: &str) -> CoreResult<bool> {
        self.inner.delete_workflow(id).await
    }
    async fn insert_workflow_plan(&self, row: &WorkflowPlanRow) -> CoreResult<()> {
        self.inner.insert_workflow_plan(row).await
    }
    async fn list_workflow_plans(&self, workflow_id: &str) -> CoreResult<Vec<WorkflowPlanRow>> {
        self.inner.list_workflow_plans(workflow_id).await
    }
    async fn get_workflow_plan(
        &self,
        workflow_id: &str,
        version: i64,
    ) -> CoreResult<Option<WorkflowPlanRow>> {
        self.inner.get_workflow_plan(workflow_id, version).await
    }
    async fn approve_workflow_plan(
        &self,
        workflow_id: &str,
        version: i64,
        approved_at: &str,
    ) -> CoreResult<WorkflowPlanApprovalOutcome> {
        self.inner
            .approve_workflow_plan(workflow_id, version, approved_at)
            .await
    }
    async fn insert_workflow_run(&self, row: &WorkflowRunRow) -> CoreResult<()> {
        self.inner.insert_workflow_run(row).await
    }
    async fn get_workflow_run(&self, id: &str) -> CoreResult<Option<WorkflowRunRow>> {
        self.inner.get_workflow_run(id).await
    }
    async fn list_workflow_runs(
        &self,
        workflow_id: Option<&str>,
        limit: usize,
    ) -> CoreResult<Vec<WorkflowRunRow>> {
        self.inner.list_workflow_runs(workflow_id, limit).await
    }
    async fn update_workflow_run(&self, update: WorkflowRunUpdate<'_>) -> CoreResult<bool> {
        self.inner.update_workflow_run(update).await
    }
    async fn commit_workflow_approval(
        &self,
        commit: WorkflowApprovalCommit<'_>,
    ) -> CoreResult<WorkflowApprovalCommitOutcome> {
        match self.mode {
            Intercept::FailCommit => Err(PhoenixError::Storage(
                "injected approval commit failure".into(),
            )),
            Intercept::CancelBeforeCommit => {
                // The concurrent writer wins the run between the approval's
                // read and its commit.
                self.inner
                    .update_workflow_run(WorkflowRunUpdate {
                        id: commit.run_id,
                        state: Some("cancelled"),
                        ..WorkflowRunUpdate::default()
                    })
                    .await?;
                self.inner.commit_workflow_approval(commit).await
            }
        }
    }
    async fn bind_run_project(&self, id: &str, project_id: &str) -> CoreResult<bool> {
        self.inner.bind_run_project(id, project_id).await
    }
    async fn append_workflow_run_event(&self, event: &WorkflowRunEventRow) -> CoreResult<i64> {
        self.inner.append_workflow_run_event(event).await
    }
    async fn list_workflow_run_events(
        &self,
        run_id: &str,
        limit: usize,
    ) -> CoreResult<Vec<WorkflowRunEventRow>> {
        self.inner.list_workflow_run_events(run_id, limit).await
    }
    async fn insert_workflow_trigger(&self, row: &WorkflowTriggerRow) -> CoreResult<()> {
        self.inner.insert_workflow_trigger(row).await
    }
    async fn list_workflow_triggers(
        &self,
        workflow_id: Option<&str>,
    ) -> CoreResult<Vec<WorkflowTriggerRow>> {
        self.inner.list_workflow_triggers(workflow_id).await
    }
    async fn get_workflow_trigger(&self, id: &str) -> CoreResult<Option<WorkflowTriggerRow>> {
        self.inner.get_workflow_trigger(id).await
    }
    async fn set_workflow_trigger_state(&self, id: &str, state: &str) -> CoreResult<bool> {
        self.inner.set_workflow_trigger_state(id, state).await
    }
    async fn mark_workflow_trigger_fired(
        &self,
        id: &str,
        due_at: Option<&str>,
    ) -> CoreResult<bool> {
        self.inner.mark_workflow_trigger_fired(id, due_at).await
    }
    async fn admit_trigger_occurrence(
        &self,
        trigger_id: &str,
        run: &WorkflowRunRow,
    ) -> CoreResult<bool> {
        self.inner.admit_trigger_occurrence(trigger_id, run).await
    }
    async fn delete_workflow_trigger(&self, id: &str) -> CoreResult<bool> {
        self.inner.delete_workflow_trigger(id).await
    }
    async fn insert_workflow_quarantine(&self, row: &WorkflowQuarantineRow) -> CoreResult<()> {
        self.inner.insert_workflow_quarantine(row).await
    }
    async fn list_workflow_quarantine(
        &self,
        limit: usize,
    ) -> CoreResult<Vec<WorkflowQuarantineRow>> {
        self.inner.list_workflow_quarantine(limit).await
    }
    async fn get_workflow_quarantine(&self, id: &str) -> CoreResult<Option<WorkflowQuarantineRow>> {
        self.inner.get_workflow_quarantine(id).await
    }
    async fn resolve_workflow_quarantine(&self, id: &str, state: &str) -> CoreResult<bool> {
        self.inner.resolve_workflow_quarantine(id, state).await
    }
    async fn insert_workflow_worktree(&self, row: &WorkflowWorktreeRow) -> CoreResult<()> {
        self.inner.insert_workflow_worktree(row).await
    }
    async fn list_workflow_worktrees(&self, run_id: &str) -> CoreResult<Vec<WorkflowWorktreeRow>> {
        self.inner.list_workflow_worktrees(run_id).await
    }
    async fn release_workflow_worktree(&self, run_id: &str, node: &str) -> CoreResult<bool> {
        self.inner.release_workflow_worktree(run_id, node).await
    }
}
