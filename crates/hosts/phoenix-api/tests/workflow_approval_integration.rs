//! F03: workflow approvals are a real, typed, persisted gate; a stale worker
//! cannot overwrite newer state; an unfinished attempt is reconciled, not
//! blindly re-run.
//!
//! Every test talks to the isolated external SurrealDB test store started by
//! `powershell/tests/Run-IsolatedDbTests.ps1`; there is no embedded datastore.

use std::sync::atomic::{AtomicBool, Ordering};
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

use support::{
    json as response_json, request_simple as request, request_simple_with_principal as request_as,
};

use phoenix_api::workflow_executor::{
    RunApprovalLedger, WorkflowExecutor, APPROVED_EVENT, AWAITING_APPROVAL_EVENT,
    AWAITING_APPROVAL_STATE, RECONCILIATION_STATE,
};
use phoenix_core::PhoenixError;
use phoenix_security::identity::{Principal, Role, UserId};

type CoreResult<T> = phoenix_core::Result<T>;

struct Fixture {
    app: Router,
    repositories: SurrealRepositories,
    executor: Arc<WorkflowExecutor>,
    /// Shared with the intercepting repository: while disarmed, injected
    /// failures are bypassed so a test can arrange state first and inject the
    /// failure only for the call under test.
    interception_armed: Arc<AtomicBool>,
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
    let interception_armed = Arc::new(AtomicBool::new(true));
    let workflow_repository: Arc<dyn WorkflowRepository> = match intercept {
        Some(mode) => Arc::new(InterceptingRepository {
            inner: repositories.workflows.clone(),
            mode,
            plan_conflict_injected: AtomicBool::new(false),
            interception_armed: interception_armed.clone(),
        }),
        None => repositories.workflows.clone(),
    };
    let executor = Arc::new(WorkflowExecutor::new(
        workflow_repository.clone(),
        store.clone(),
        agent,
        tools.clone(),
    ));
    // Intercepted repositories are used by workflow routes and direct executor
    // calls; automatic dispatch is enabled only for non-intercepted fixtures.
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
        interception_armed,
    }
}

impl Fixture {
    async fn cleanup(&self) {
        let database = self.repositories.engine.database().to_string();
        self.repositories
            .engine
            .remove_database(&database)
            .await
            .expect("remove the isolated test database");
    }

    async fn set_interception(&self, armed: bool) {
        self.interception_armed.store(armed, Ordering::SeqCst);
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
        let awaiting_seq = self.awaiting_seq(run_id).await;
        let mut body = body;
        if let Some(fields) = body.as_object_mut() {
            fields
                .entry("expected_revision")
                .or_insert_with(|| json!(awaiting_seq));
        }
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

async fn create_workflow_as(app: &Router, principal: &Principal) -> String {
    let response = request_as(
        app,
        "POST",
        "/api/workflows",
        Some(json!({
            "name": format!("pagination-{}", uuid::Uuid::now_v7().simple()),
            "graph": {"nodes": {}, "edges": []}
        })),
        Some(principal.clone()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    response_json(response).await["id"]
        .as_str()
        .expect("created workflow id")
        .to_owned()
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
async fn an_approval_without_the_displayed_waiting_revision_is_a_bad_request() {
    let fixture = fixture().await;
    let run_id = fixture.park(approval_graph()).await;
    let response = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/runs/{run_id}/approvals/gate"),
        Some(json!({"decision": "approved"})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(fixture.run(&run_id).await.state, AWAITING_APPROVAL_STATE);
    assert_eq!(fixture.events(&run_id).await.len(), 1);
    fixture.cleanup().await;
}

#[tokio::test]
async fn an_approval_with_a_malformed_waiting_revision_is_a_bad_request() {
    let fixture = fixture().await;
    let run_id = fixture.park(approval_graph()).await;
    let response = fixture
        .decide(
            &run_id,
            "gate",
            json!({"decision": "approved", "expected_revision": "1"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(fixture.run(&run_id).await.state, AWAITING_APPROVAL_STATE);
    assert_eq!(fixture.events(&run_id).await.len(), 1);
    fixture.cleanup().await;
}

#[tokio::test]
async fn a_manual_step_cannot_bypass_a_waiting_approval() {
    let fixture = fixture().await;
    let run_id = fixture.park(approval_graph()).await;
    let response = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/runs/{run_id}/step"),
        Some(json!({"node":"gate","result":{"approved":true}})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let stored = fixture.run(&run_id).await;
    assert_eq!(stored.state, AWAITING_APPROVAL_STATE);
    assert_eq!(stored.results, "{}", "the manual result was not persisted");
    fixture.cleanup().await;
}

#[tokio::test]
async fn a_failed_event_read_is_not_returned_as_an_empty_history() {
    let fixture = fixture_with(false, Some(Intercept::FailEventList)).await;
    // The executor reads events while advancing, so arrange the parked run
    // first and inject the failure only for the history route under test.
    fixture.set_interception(false).await;
    let run_id = fixture.park(approval_graph()).await;
    fixture.set_interception(true).await;
    let response = request(
        &fixture.app,
        "GET",
        &format!("/api/workflows/runs/{run_id}/events"),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = response_json(response).await;
    assert!(body["error"]
        .as_str()
        .is_some_and(|error| error.contains("injected event read failure")));
    fixture.cleanup().await;
}

#[tokio::test]
async fn workflow_read_failures_are_not_reported_as_missing_workflows() {
    let fixture = fixture_with(false, Some(Intercept::FailWorkflowRead)).await;
    let workflow_id = fixture
        .create_workflow(json!({"nodes": {}, "edges": []}))
        .await;

    let list = request(
        &fixture.app,
        "GET",
        &format!("/api/workflows/{workflow_id}/plans"),
        None,
    )
    .await;
    assert_eq!(list.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let create = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/{workflow_id}/plans"),
        Some(json!({"graph": {"nodes": {}, "edges": []}})),
    )
    .await;
    assert_eq!(create.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let start = request(
        &fixture.app,
        "POST",
        "/api/workflows/runs",
        Some(json!({"workflow_id": workflow_id.clone()})),
    )
    .await;
    assert_eq!(start.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let trigger = request(
        &fixture.app,
        "POST",
        "/api/workflows/triggers",
        Some(json!({"workflow_id": workflow_id, "pattern": "manual"})),
    )
    .await;
    assert_eq!(trigger.status(), StatusCode::INTERNAL_SERVER_ERROR);

    fixture.cleanup().await;
}

#[tokio::test]
async fn executor_reports_run_read_failures_as_unavailable_not_missing() {
    let fixture = fixture_with(false, Some(Intercept::FailRunRead)).await;
    let workflow_id = fixture
        .create_workflow(json!({"nodes": {"pass": {"type": "pass"}}, "edges": []}))
        .await;
    let version = fixture
        .create_plan(
            &workflow_id,
            json!({"nodes": {"pass": {"type": "pass"}}, "edges": []}),
        )
        .await;
    let run = fixture.start_run(&workflow_id, Some(version)).await;
    let run_id = run["id"].as_str().map(str::to_owned);
    assert!(
        run_id.is_some(),
        "the created run response must contain an id"
    );
    let Some(run_id) = run_id else {
        fixture.cleanup().await;
        return;
    };

    assert_eq!(fixture.executor.advance_run(&run_id).await, "unavailable");
    fixture.cleanup().await;
}

#[tokio::test]
async fn a_failed_plan_list_does_not_fall_through_to_plan_version_one() {
    let fixture = fixture_with(false, Some(Intercept::FailPlanList)).await;
    let workflow_id = fixture
        .create_workflow(json!({"nodes": {}, "edges": []}))
        .await;
    let response = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/{workflow_id}/plans"),
        Some(json!({"graph": {"nodes": {}, "edges": []}})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let plans = fixture
        .repositories
        .workflows
        .list_workflow_plans(&workflow_id)
        .await;
    assert!(
        matches!(plans, Ok(ref rows) if rows.is_empty()),
        "failed version discovery must not insert a plan"
    );
    fixture.cleanup().await;
}

#[tokio::test]
async fn plan_version_uniqueness_conflicts_return_conflict() {
    let fixture = fixture_with(false, Some(Intercept::PlanVersionConflictAlways)).await;
    let workflow_id = fixture
        .create_workflow(json!({"nodes": {}, "edges": []}))
        .await;
    let response = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/{workflow_id}/plans"),
        Some(json!({"graph": {"nodes": {}, "edges": []}})),
    )
    .await;

    assert_eq!(response.status(), StatusCode::CONFLICT);
    fixture.cleanup().await;
}

#[tokio::test]
async fn plan_version_conflicts_retry_against_the_current_version(
) -> Result<(), Box<dyn std::error::Error>> {
    let fixture = fixture_with(false, Some(Intercept::PlanVersionConflictOnce)).await;
    let workflow_id = fixture
        .create_workflow(json!({"nodes": {}, "edges": []}))
        .await;
    let response = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/{workflow_id}/plans"),
        Some(json!({"graph": {"nodes": {}, "edges": []}})),
    )
    .await;

    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(response_json(response).await["version"], json!(2));
    let plans = fixture
        .repositories
        .workflows
        .list_workflow_plans(&workflow_id)
        .await;
    fixture.cleanup().await;
    let mut versions = plans?
        .into_iter()
        .map(|plan| plan.version)
        .collect::<Vec<_>>();
    versions.sort_unstable();
    assert_eq!(versions, vec![1, 2]);
    Ok(())
}

#[tokio::test]
async fn exhausted_plan_versions_return_conflict_instead_of_wrapping() {
    let fixture = fixture().await;
    let workflow_id = fixture
        .create_workflow(json!({"nodes": {}, "edges": []}))
        .await;
    let inserted = fixture
        .repositories
        .workflows
        .insert_workflow_plan(&WorkflowPlanRow {
            id: format!("wpl_{}", uuid::Uuid::now_v7().simple()),
            workflow_id: workflow_id.clone(),
            version: i64::MAX,
            graph: json!({"nodes": {}, "edges": []}).to_string(),
            criteria: "[]".into(),
            state: "draft".into(),
            author: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            approved_at: None,
        })
        .await;
    assert!(
        inserted.is_ok(),
        "the maximum version fixture must be stored"
    );

    let response = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/{workflow_id}/plans"),
        Some(json!({"graph": {"nodes": {}, "edges": []}})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let plans = fixture
        .repositories
        .workflows
        .list_workflow_plans(&workflow_id)
        .await;
    assert!(matches!(plans, Ok(ref rows) if rows.len() == 1));
    fixture.cleanup().await;
}

#[tokio::test]
async fn a_plan_diff_reports_storage_errors_for_the_requested_plan_read() {
    let fixture = fixture_with(false, Some(Intercept::FailPlanRead)).await;
    let workflow_id = fixture
        .create_workflow(json!({"nodes": {}, "edges": []}))
        .await;
    fixture
        .create_plan(&workflow_id, json!({"nodes": {"a": {}}, "edges": []}))
        .await;
    let response = request(
        &fixture.app,
        "GET",
        &format!("/api/workflows/{workflow_id}/plans/1/diff"),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    fixture.cleanup().await;
}

#[tokio::test]
async fn a_plan_diff_does_not_hide_a_failed_comparison_read() {
    let fixture = fixture_with(false, Some(Intercept::FailPreviousPlanRead)).await;
    let workflow_id = fixture
        .create_workflow(json!({"nodes": {}, "edges": []}))
        .await;
    fixture
        .create_plan(&workflow_id, json!({"nodes": {"a": {}}, "edges": []}))
        .await;
    fixture
        .create_plan(&workflow_id, json!({"nodes": {"b": {}}, "edges": []}))
        .await;
    let response = request(
        &fixture.app,
        "GET",
        &format!("/api/workflows/{workflow_id}/plans/2/diff"),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    fixture.cleanup().await;
}

#[tokio::test]
async fn trigger_storage_read_failures_are_not_reported_as_empty_or_missing() {
    let due_fixture = fixture_with(false, Some(Intercept::FailTriggerList)).await;
    let due = request(&due_fixture.app, "GET", "/api/workflows/triggers/due", None).await;
    assert_eq!(due.status(), StatusCode::INTERNAL_SERVER_ERROR);
    due_fixture.cleanup().await;

    let fire_fixture = fixture_with(false, Some(Intercept::FailTriggerRead)).await;
    let workflow_id = fire_fixture
        .create_workflow(json!({"nodes": {}, "edges": []}))
        .await;
    let created = request(
        &fire_fixture.app,
        "POST",
        "/api/workflows/triggers",
        Some(json!({"workflow_id": workflow_id, "pattern": "manual", "enabled": true})),
    )
    .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let trigger_id = response_json(created).await["id"]
        .as_str()
        .map(str::to_owned);
    let fired_status = if let Some(trigger_id) = trigger_id {
        request(
            &fire_fixture.app,
            "POST",
            &format!("/api/workflows/triggers/{trigger_id}/fire"),
            Some(json!({})),
        )
        .await
        .status()
    } else {
        StatusCode::OK
    };
    assert_eq!(fired_status, StatusCode::INTERNAL_SERVER_ERROR);
    fire_fixture.cleanup().await;
}

#[tokio::test]
async fn trigger_list_pages_are_bounded_and_never_expose_another_owner() {
    let fixture = fixture().await;
    let principal = Principal::user(
        UserId::new(),
        "trigger-pagination@example.invalid",
        [Role::Operator].into_iter().collect(),
    );
    let invalid_cursor = request_as(
        &fixture.app,
        "GET",
        "/api/workflows/triggers?cursor=invalid",
        None,
        Some(principal.clone()),
    )
    .await;
    assert_eq!(invalid_cursor.status(), StatusCode::BAD_REQUEST);

    let owned_workflow = create_workflow_as(&fixture.app, &principal).await;
    let second_owned_workflow = create_workflow_as(&fixture.app, &principal).await;
    let foreign_workflow = "foreign-workflow-for-trigger-pagination";
    let foreign_workflow_result = fixture
        .repositories
        .workflows
        .insert_workflow(&WorkflowRow {
            id: foreign_workflow.to_owned(),
            name: "foreign workflow".to_owned(),
            description: None,
            graph: "{}".to_owned(),
            executor: "default".to_owned(),
            state: "draft".to_owned(),
            owner_id: Some("other-owner".to_owned()),
            created_at: "2026-12-24T00:00:00Z".to_owned(),
            updated_at: None,
        })
        .await;
    assert!(
        foreign_workflow_result.is_ok(),
        "the isolated foreign workflow is inserted: {foreign_workflow_result:?}"
    );

    for index in 0..3 {
        let foreign_trigger_result = fixture
            .repositories
            .workflows
            .insert_workflow_trigger(&WorkflowTriggerRow {
                id: format!("foreign-trigger-{index}"),
                workflow_id: foreign_workflow.to_owned(),
                kind: "manual".to_owned(),
                pattern: "manual".to_owned(),
                enabled: true,
                due_at: None,
                last_fired_at: None,
                state: "armed".to_owned(),
                payload: "{}".to_owned(),
                created_at: format!("2026-12-24T00:00:0{index}Z"),
            })
            .await;
        assert!(
            foreign_trigger_result.is_ok(),
            "foreign trigger {index} is inserted: {foreign_trigger_result:?}"
        );
    }

    for index in 0..5 {
        let insert_result = fixture
            .repositories
            .workflows
            .insert_workflow_trigger(&WorkflowTriggerRow {
                id: format!("owned-trigger-{index}"),
                workflow_id: owned_workflow.clone(),
                kind: "manual".to_owned(),
                pattern: "manual".to_owned(),
                enabled: true,
                due_at: None,
                last_fired_at: None,
                state: "armed".to_owned(),
                payload: "{}".to_owned(),
                created_at: format!("2026-12-24T00:00:{:02}Z", index + 10),
            })
            .await;
        assert!(
            insert_result.is_ok(),
            "owned trigger {index} is inserted: {insert_result:?}"
        );
    }
    let mut cursor: Option<String> = None;
    let mut ids = Vec::new();
    loop {
        let path = match cursor.as_deref() {
            Some(cursor) => format!(
                "/api/workflows/triggers?limit=2&cursor={}",
                cursor.replace('\u{1f}', "%1F")
            ),
            None => "/api/workflows/triggers?limit=2".to_owned(),
        };
        let response = request_as(&fixture.app, "GET", &path, None, Some(principal.clone())).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = response_json(response).await;
        let data = match body["data"].as_array() {
            Some(data) => data,
            None => {
                assert!(
                    body["data"].is_array(),
                    "trigger page includes data: {body}"
                );
                continue;
            }
        };
        assert!(data.len() <= 2, "the API must honor its page limit");
        assert!(
            data.iter()
                .all(|trigger| trigger["workflow_id"] == owned_workflow
                    || trigger["workflow_id"] == second_owned_workflow),
            "trigger page contains only workflows owned by the caller: {body}"
        );
        ids.extend(
            data.iter()
                .filter_map(|trigger| trigger["id"].as_str().map(str::to_owned)),
        );
        let next_cursor = body["next_cursor"].as_str().map(str::to_owned);
        assert!(
            next_cursor
                .as_deref()
                .is_none_or(|cursor| !cursor.contains("foreign-trigger")),
            "the pagination cursor must not reveal an inaccessible trigger ID"
        );
        if next_cursor.is_none() {
            break;
        }
        assert_ne!(cursor, next_cursor, "page cursors must advance");
        cursor = next_cursor;
    }

    assert_eq!(ids.len(), 5);
    let unique: std::collections::HashSet<&String> = ids.iter().collect();
    assert_eq!(unique.len(), 5, "pagination must not repeat trigger IDs");

    let mut due_cursor: Option<String> = None;
    let mut due_ids = Vec::new();
    loop {
        let path = match due_cursor.as_deref() {
            Some(cursor) => format!(
                "/api/workflows/triggers/due?limit=2&cursor={}",
                cursor.replace('\u{1f}', "%1F")
            ),
            None => "/api/workflows/triggers/due?limit=2".to_owned(),
        };
        let response = request_as(&fixture.app, "GET", &path, None, Some(principal.clone())).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = response_json(response).await;
        let data = match body["data"].as_array() {
            Some(data) => data,
            None => {
                assert!(
                    body["data"].is_array(),
                    "due trigger page includes data: {body}"
                );
                continue;
            }
        };
        assert!(
            data.len() <= 2,
            "the due trigger route must honor its page limit"
        );
        assert!(
            data.iter()
                .all(|trigger| trigger["workflow_id"] == owned_workflow
                    || trigger["workflow_id"] == second_owned_workflow),
            "due trigger page contains only workflows owned by the caller: {body}"
        );
        due_ids.extend(
            data.iter()
                .filter_map(|trigger| trigger["id"].as_str().map(str::to_owned)),
        );
        let next_cursor = body["next_cursor"].as_str().map(str::to_owned);
        if next_cursor.is_none() {
            break;
        }
        assert_ne!(due_cursor, next_cursor, "due trigger cursors must advance");
        due_cursor = next_cursor;
    }
    assert_eq!(due_ids.len(), 5);
    let unique_due: std::collections::HashSet<&String> = due_ids.iter().collect();
    assert_eq!(
        unique_due.len(),
        5,
        "due pagination must not repeat trigger IDs"
    );
    fixture.cleanup().await;
}

#[tokio::test]
async fn malformed_persisted_run_json_is_not_replaced_with_empty_state() {
    let fixture = fixture().await;
    let workflow_id = fixture
        .create_workflow(json!({"nodes": {}, "edges": []}))
        .await;
    let version = fixture
        .create_plan(&workflow_id, json!({"nodes": {}, "edges": []}))
        .await;
    let run = fixture.start_run(&workflow_id, Some(version)).await;
    let run_id = run["id"].as_str().map(str::to_owned);
    if run_id.is_none() {
        fixture.cleanup().await;
    }
    assert!(
        run_id.is_some(),
        "the created run response must contain an id"
    );
    let Some(run_id) = run_id else {
        return;
    };

    let signal_update = fixture
        .repositories
        .workflows
        .update_workflow_run(WorkflowRunUpdate {
            id: &run_id,
            signals: Some("invalid-json"),
            ..WorkflowRunUpdate::default()
        })
        .await;
    assert!(signal_update.is_ok_and(|updated| updated));
    let signal = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/runs/{run_id}/signals"),
        Some(json!({"message": "keep this"})),
    )
    .await;
    assert_eq!(signal.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(fixture.run(&run_id).await.signals, "invalid-json");

    let result_update = fixture
        .repositories
        .workflows
        .update_workflow_run(WorkflowRunUpdate {
            id: &run_id,
            results: Some("invalid-json"),
            ..WorkflowRunUpdate::default()
        })
        .await;
    assert!(result_update.is_ok_and(|updated| updated));
    let step = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/runs/{run_id}/step"),
        Some(json!({"node": "n1", "result": "keep this"})),
    )
    .await;
    assert_eq!(step.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(fixture.run(&run_id).await.results, "invalid-json");

    let get_run = request(
        &fixture.app,
        "GET",
        &format!("/api/workflows/runs/{run_id}"),
        None,
    )
    .await;
    assert_eq!(get_run.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let list_runs = request(
        &fixture.app,
        "GET",
        &format!("/api/workflows/runs?workflow_id={workflow_id}"),
        None,
    )
    .await;
    assert_eq!(list_runs.status(), StatusCode::INTERNAL_SERVER_ERROR);

    fixture.cleanup().await;
}

#[tokio::test]
async fn signal_route_reports_the_number_of_signals_not_serialized_bytes() {
    let fixture = fixture().await;
    let workflow_id = fixture
        .create_workflow(json!({"nodes": {}, "edges": []}))
        .await;
    let version = fixture
        .create_plan(&workflow_id, json!({"nodes": {}, "edges": []}))
        .await;
    let run = fixture.start_run(&workflow_id, Some(version)).await;
    let run_id = run["id"].as_str().map(str::to_owned);
    if run_id.is_none() {
        fixture.cleanup().await;
    }
    assert!(
        run_id.is_some(),
        "the created run response must contain an id"
    );
    let Some(run_id) = run_id else {
        return;
    };
    let response = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/runs/{run_id}/signals"),
        Some(json!({"message": "hello"})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response_json(response).await;
    assert_eq!(body["signals"], json!(1));
    fixture.cleanup().await;
}

#[tokio::test]
async fn a_run_patch_rejects_non_object_json_without_changing_results() {
    let fixture = fixture().await;
    let workflow_id = fixture
        .create_workflow(json!({"nodes": {}, "edges": []}))
        .await;
    let version = fixture
        .create_plan(&workflow_id, json!({"nodes": {}, "edges": []}))
        .await;
    let run = fixture.start_run(&workflow_id, Some(version)).await;
    let run_id = run["id"].as_str().map(str::to_owned);
    assert!(
        run_id.is_some(),
        "the created run response must contain an id"
    );
    let Some(run_id) = run_id else {
        fixture.cleanup().await;
        return;
    };

    let response = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/runs/{run_id}/patch"),
        Some(json!(["not", "an", "object"])),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(fixture.run(&run_id).await.results, "{}");
    fixture.cleanup().await;
}

#[tokio::test]
async fn malformed_persisted_workflow_and_plan_json_is_not_returned_as_null() {
    let fixture = fixture().await;
    let workflow_id = format!("wfl_{}", uuid::Uuid::now_v7().simple());
    let workflow = WorkflowRow {
        id: workflow_id.clone(),
        name: format!("malformed-{}", uuid::Uuid::now_v7().simple()),
        description: None,
        graph: "invalid-json".into(),
        executor: "default".into(),
        state: "draft".into(),
        owner_id: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    let workflow_insert = fixture
        .repositories
        .workflows
        .insert_workflow(&workflow)
        .await;
    assert!(
        workflow_insert.is_ok(),
        "store the malformed workflow fixture"
    );

    let get_workflow = request(
        &fixture.app,
        "GET",
        &format!("/api/workflows/{workflow_id}"),
        None,
    )
    .await;
    assert_eq!(get_workflow.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let list_workflows = request(&fixture.app, "GET", "/api/workflows", None).await;
    assert_eq!(list_workflows.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let plan_insert = fixture
        .repositories
        .workflows
        .insert_workflow_plan(&WorkflowPlanRow {
            id: format!("wpl_{}", uuid::Uuid::now_v7().simple()),
            workflow_id: workflow_id.clone(),
            version: 1,
            graph: "invalid-json".into(),
            criteria: "[]".into(),
            state: "draft".into(),
            author: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            approved_at: None,
        })
        .await;
    assert!(plan_insert.is_ok(), "store the malformed plan fixture");
    let list_plans = request(
        &fixture.app,
        "GET",
        &format!("/api/workflows/{workflow_id}/plans"),
        None,
    )
    .await;
    assert_eq!(list_plans.status(), StatusCode::INTERNAL_SERVER_ERROR);
    fixture.cleanup().await;
}

#[tokio::test]
async fn a_run_mutation_reports_an_event_append_failure() {
    let fixture = fixture_with(false, Some(Intercept::FailEventAppend)).await;
    let workflow_id = fixture
        .create_workflow(json!({"nodes": {}, "edges": []}))
        .await;
    let version = fixture
        .create_plan(&workflow_id, json!({"nodes": {}, "edges": []}))
        .await;
    let run = fixture.start_run(&workflow_id, Some(version)).await;
    let run_id = run["id"].as_str().map(str::to_owned);
    if run_id.is_none() {
        fixture.cleanup().await;
    }
    assert!(
        run_id.is_some(),
        "the created run response must contain an id"
    );
    let Some(run_id) = run_id else {
        return;
    };
    let response = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/runs/{run_id}/step"),
        Some(json!({"node": "n1", "result": "done"})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(fixture.run(&run_id).await.state, "running");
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
    assert_eq!(payload["actor_kind"], "service");
    assert!(payload["actor_id"]
        .as_str()
        .is_some_and(|actor| actor.starts_with("usr_")));
    fixture.cleanup().await;
}

#[tokio::test]
async fn corrupt_run_results_fail_closed_without_reexecuting_nodes(
) -> Result<(), Box<dyn std::error::Error>> {
    let fixture = fixture().await;
    let graph = json!({"nodes": {"pass": {"type": "pass"}}, "edges": []});
    let workflow = fixture.create_workflow(graph.clone()).await;
    let version = fixture.create_plan(&workflow, graph).await;
    let run = fixture.start_run(&workflow, Some(version)).await;
    let run_id = run["id"]
        .as_str()
        .ok_or_else(|| std::io::Error::other("the admitted workflow run must have an id"))?;
    let initial = fixture.run(run_id).await;
    let revision = initial.revision().to_string();
    let update = fixture
        .repositories
        .workflows
        .update_workflow_run(WorkflowRunUpdate {
            id: run_id,
            results: Some("{"),
            expected_updated_at: Some(&revision),
            ..Default::default()
        })
        .await;
    assert!(
        matches!(update, Ok(true)),
        "the corrupted fixture write must apply"
    );

    assert_eq!(fixture.executor.advance_run(run_id).await, "failed");
    let after = fixture.run(run_id).await;
    assert_eq!(after.state, "failed");
    assert_eq!(after.results, "{");
    let events = fixture.events(run_id).await;
    assert!(events.iter().any(|event| event.kind == "run.failed"));
    assert!(!events.iter().any(|event| event.kind == "node.started"));
    fixture.cleanup().await;
    Ok(())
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

#[tokio::test]
async fn a_quarantine_record_can_be_resolved_only_once() {
    let fixture = fixture().await;
    let record = WorkflowQuarantineRow {
        id: format!("wq_{}", uuid::Uuid::now_v7().simple()),
        workflow_id: None,
        run_id: None,
        kind: "workflow.node.unknown_result".into(),
        reason: "the external effect could not be confirmed".into(),
        payload: "{}".into(),
        state: "open".into(),
        created_at: chrono::Utc::now().to_rfc3339(),
        resolved_at: None,
    };
    let inserted = fixture
        .repositories
        .workflows
        .insert_workflow_quarantine(&record)
        .await;
    assert!(inserted.is_ok(), "the quarantine fixture is stored");

    let (replayed, discarded) = tokio::join!(
        fixture
            .repositories
            .workflows
            .resolve_workflow_quarantine(&record.id, "replayed"),
        fixture
            .repositories
            .workflows
            .resolve_workflow_quarantine(&record.id, "discarded"),
    );
    assert!(replayed.is_ok(), "the replay decision returns a result");
    assert!(discarded.is_ok(), "the discard decision returns a result");
    let applied = [replayed, discarded]
        .iter()
        .filter(|result| result.as_ref().is_ok_and(|applied| *applied))
        .count();
    assert_eq!(applied, 1, "exactly one resolution wins");

    let stored = fixture
        .repositories
        .workflows
        .get_workflow_quarantine(&record.id)
        .await;
    assert!(
        matches!(&stored, Ok(Some(_))),
        "the resolved quarantine record remains durable"
    );
    let Ok(Some(stored)) = stored else {
        fixture.cleanup().await;
        return;
    };
    assert!(matches!(stored.state.as_str(), "replayed" | "discarded"));
    assert!(stored.resolved_at.is_some());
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
    FailEventList,
    FailWorkflowRead,
    FailRunRead,
    FailPlanList,
    PlanVersionConflictAlways,
    PlanVersionConflictOnce,
    FailPlanRead,
    FailPreviousPlanRead,
    FailTriggerList,
    FailTriggerRead,
    FailEventAppend,
}

struct InterceptingRepository {
    inner: Arc<dyn WorkflowRepository>,
    mode: Intercept,
    plan_conflict_injected: AtomicBool,
    interception_armed: Arc<AtomicBool>,
}

#[async_trait::async_trait]
impl WorkflowRepository for InterceptingRepository {
    async fn insert_workflow(&self, row: &WorkflowRow) -> CoreResult<()> {
        self.inner.insert_workflow(row).await
    }
    async fn get_workflow(&self, id: &str) -> CoreResult<Option<WorkflowRow>> {
        if matches!(self.mode, Intercept::FailWorkflowRead) {
            return Err(PhoenixError::Storage(
                "injected workflow read failure".into(),
            ));
        }
        self.inner.get_workflow(id).await
    }
    async fn list_workflows(&self, limit: usize) -> CoreResult<Vec<WorkflowRow>> {
        self.inner.list_workflows(limit).await
    }
    async fn delete_workflow(&self, id: &str) -> CoreResult<bool> {
        self.inner.delete_workflow(id).await
    }
    async fn insert_workflow_plan(&self, row: &WorkflowPlanRow) -> CoreResult<()> {
        if matches!(self.mode, Intercept::PlanVersionConflictAlways) {
            return Err(PhoenixError::Conflict(
                "workflow plan version already exists".into(),
            ));
        }
        if matches!(self.mode, Intercept::PlanVersionConflictOnce)
            && !self.plan_conflict_injected.swap(true, Ordering::AcqRel)
        {
            self.inner.insert_workflow_plan(row).await?;
            return Err(PhoenixError::Conflict(
                "workflow plan version changed".into(),
            ));
        }
        self.inner.insert_workflow_plan(row).await
    }
    async fn list_workflow_plans(&self, workflow_id: &str) -> CoreResult<Vec<WorkflowPlanRow>> {
        if matches!(self.mode, Intercept::FailPlanList) {
            return Err(PhoenixError::Storage("injected plan list failure".into()));
        }
        self.inner.list_workflow_plans(workflow_id).await
    }
    async fn get_workflow_plan(
        &self,
        workflow_id: &str,
        version: i64,
    ) -> CoreResult<Option<WorkflowPlanRow>> {
        if matches!(self.mode, Intercept::FailPlanRead)
            || matches!(self.mode, Intercept::FailPreviousPlanRead) && version == 1
        {
            return Err(PhoenixError::Storage("injected plan read failure".into()));
        }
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
        if matches!(self.mode, Intercept::FailRunRead) {
            return Err(PhoenixError::Storage("injected run read failure".into()));
        }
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
            Intercept::FailEventList
            | Intercept::FailWorkflowRead
            | Intercept::FailRunRead
            | Intercept::FailPlanList
            | Intercept::PlanVersionConflictAlways
            | Intercept::PlanVersionConflictOnce
            | Intercept::FailPlanRead
            | Intercept::FailPreviousPlanRead
            | Intercept::FailTriggerList
            | Intercept::FailTriggerRead
            | Intercept::FailEventAppend => self.inner.commit_workflow_approval(commit).await,
        }
    }
    async fn bind_run_project(&self, id: &str, project_id: &str) -> CoreResult<bool> {
        self.inner.bind_run_project(id, project_id).await
    }
    async fn append_workflow_run_event(&self, event: &WorkflowRunEventRow) -> CoreResult<i64> {
        if matches!(self.mode, Intercept::FailEventAppend) {
            return Err(PhoenixError::Storage(
                "injected event append failure".into(),
            ));
        }
        self.inner.append_workflow_run_event(event).await
    }
    async fn list_workflow_run_events(
        &self,
        run_id: &str,
        limit: usize,
    ) -> CoreResult<Vec<WorkflowRunEventRow>> {
        if self.interception_armed.load(Ordering::SeqCst)
            && matches!(self.mode, Intercept::FailEventList)
        {
            return Err(PhoenixError::Storage("injected event read failure".into()));
        }
        self.inner.list_workflow_run_events(run_id, limit).await
    }
    async fn insert_workflow_trigger(&self, row: &WorkflowTriggerRow) -> CoreResult<()> {
        self.inner.insert_workflow_trigger(row).await
    }
    async fn list_workflow_triggers(
        &self,
        workflow_id: Option<&str>,
    ) -> CoreResult<Vec<WorkflowTriggerRow>> {
        if matches!(self.mode, Intercept::FailTriggerList) {
            return Err(PhoenixError::Storage(
                "injected trigger list failure".into(),
            ));
        }
        self.inner.list_workflow_triggers(workflow_id).await
    }
    async fn list_workflow_triggers_page(
        &self,
        workflow_ids: Option<&[String]>,
        cursor: Option<&str>,
        limit: usize,
    ) -> CoreResult<phoenix_storage_surrealdb::WorkflowTriggerPage> {
        if matches!(self.mode, Intercept::FailTriggerList) {
            return Err(PhoenixError::Storage(
                "injected trigger list failure".into(),
            ));
        }
        self.inner
            .list_workflow_triggers_page(workflow_ids, cursor, limit)
            .await
    }
    async fn get_workflow_trigger(&self, id: &str) -> CoreResult<Option<WorkflowTriggerRow>> {
        if matches!(self.mode, Intercept::FailTriggerRead) {
            return Err(PhoenixError::Storage(
                "injected trigger read failure".into(),
            ));
        }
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
