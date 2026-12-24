//! F02: a run executes the immutable plan it was admitted with.
//!
//! Every test talks to the isolated external SurrealDB test store started by
//! `powershell/tests/Run-IsolatedDbTests.ps1`; there is no embedded datastore.

use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use axum::Router;
use phoenix_storage_surrealdb::{SurrealRepositories, WorkflowRunRow, LOCAL_OWNER_SCOPE};
use serde_json::{json, Value};

mod support {
    include!("support/request_simple.rs");
    include!("support/json.rs");
}

use support::{json as response_json, request_simple as request};

use phoenix_api::workflow_executor::WorkflowExecutor;

struct BlockingWorkflowTool {
    started: Arc<tokio::sync::Notify>,
    owner_id: Arc<std::sync::Mutex<Option<String>>>,
}

#[async_trait::async_trait]
impl phoenix_plugin_sdk::PhoenixTool for BlockingWorkflowTool {
    fn plugin_id(&self) -> &str {
        "tests.workflow_blocking"
    }

    fn spec(&self) -> phoenix_core::ToolSpec {
        phoenix_core::ToolSpec::new(
            "workflow_blocking_probe",
            "A test-only workflow tool that waits until its invocation is cancelled",
            json!({"type": "object", "properties": {}}),
            phoenix_core::RiskLevel::ReadOnly,
        )
    }

    async fn execute(&self, _: &Value) -> phoenix_core::ToolOutput {
        self.started.notify_one();
        std::future::pending().await
    }

    async fn execute_with_context(
        &self,
        arguments: &Value,
        context: &phoenix_plugin_sdk::PhoenixToolContext,
    ) -> phoenix_core::ToolOutput {
        match self.owner_id.lock() {
            Ok(mut owner_id) => *owner_id = context.owner_id.clone(),
            Err(_) => return phoenix_core::ToolOutput::error("owner probe was poisoned"),
        }
        self.execute(arguments).await
    }
}

struct Fixture {
    app: Router,
    repositories: SurrealRepositories,
    executor: Arc<WorkflowExecutor>,
    store: phoenix_storage_surrealdb::Store,
    agent: Arc<phoenix_agent::AgentRunner>,
    tools: phoenix_tools::ToolRegistry,
}

async fn fixture() -> Fixture {
    fixture_with_dispatch(true).await
}

/// A fixture whose app does not auto-dispatch admitted runs, so a test can
/// drive the executor itself and observe exactly one advance.
async fn fixture_without_dispatch() -> Fixture {
    fixture_with_dispatch(false).await
}

async fn fixture_with_dispatch(dispatch: bool) -> Fixture {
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
        agent.clone(),
        tools.clone(),
    ));
    let app = phoenix_api::router_with_extras(
        store.clone(),
        config,
        models,
        tools.clone(),
        Vec::new(),
        phoenix_api::Extras {
            workflow_repository: Some(repositories.workflows.clone()),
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
        store,
        agent,
        tools,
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
            Some(json!({"name": format!("pinned-{}", uuid::Uuid::now_v7().simple()), "graph": graph})),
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

    /// Approve a plan version through the API, the way an operator does.
    async fn approve_plan(&self, workflow_id: &str, version: i64) -> Value {
        let response = request(
            &self.app,
            "POST",
            &format!("/api/workflows/{workflow_id}/plans/{version}/approve"),
            Some(json!({})),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        response_json(response).await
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

    async fn results(&self, run_id: &str) -> Value {
        let run = self
            .repositories
            .workflows
            .get_workflow_run(run_id)
            .await
            .expect("read the run")
            .expect("the run exists");
        serde_json::from_str(&run.results).expect("results are JSON")
    }

    /// Poll until the executor moved the run to a terminal state. The routes
    /// dispatch asynchronously, so the test waits for the real background work.
    async fn wait_for_terminal(&self, run_id: &str) -> WorkflowRunRow {
        for _ in 0..400 {
            let run = self
                .repositories
                .workflows
                .get_workflow_run(run_id)
                .await
                .expect("read the run")
                .expect("the run exists");
            if matches!(run.state.as_str(), "completed" | "failed" | "cancelled") {
                return run;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("run `{run_id}` did not reach a terminal state in 20s");
    }
}

/// T1: the run executes plan v1, not the workflow's current graph.
#[tokio::test]
async fn an_admitted_run_executes_the_pinned_plan_not_the_current_workflow_graph() {
    let fixture = fixture_without_dispatch().await;
    // The workflow's current graph is `current`; plan v1 is `pinned`.
    let workflow = fixture
        .create_workflow(json!({"nodes": {"current": {"type": "pass"}}, "edges": []}))
        .await;
    assert_eq!(
        fixture
            .create_plan(
                &workflow,
                json!({"nodes": {"pinned": {"type": "pass"}}, "edges": []})
            )
            .await,
        1
    );
    let run = fixture.start_run(&workflow, Some(1)).await;
    let run_id = run["id"].as_str().expect("run id").to_string();
    assert_eq!(fixture.executor.advance_run(&run_id).await, "completed");
    let results = fixture.results(&run_id).await;
    assert!(
        results.get("pinned").is_some(),
        "the pinned plan ran: {results}"
    );
    assert!(
        results.get("current").is_none(),
        "the current workflow graph did not run: {results}"
    );
    fixture.cleanup().await;
}

/// T2: repeated occurrences each execute their own pinned version.
#[tokio::test]
async fn each_admitted_run_executes_its_own_plan_version() {
    let fixture = fixture_without_dispatch().await;
    let workflow = fixture
        .create_workflow(json!({"nodes": {"current": {"type": "pass"}}, "edges": []}))
        .await;
    assert_eq!(
        fixture
            .create_plan(
                &workflow,
                json!({"nodes": {"first": {"type": "pass"}}, "edges": []})
            )
            .await,
        1
    );
    assert_eq!(
        fixture
            .create_plan(
                &workflow,
                json!({"nodes": {"second": {"type": "pass"}}, "edges": []})
            )
            .await,
        2
    );
    let first = fixture.start_run(&workflow, Some(1)).await;
    let second = fixture.start_run(&workflow, Some(2)).await;
    let first_id = first["id"].as_str().expect("run id").to_string();
    let second_id = second["id"].as_str().expect("run id").to_string();
    assert_eq!(first["plan_version"], json!(1));
    assert_eq!(second["plan_version"], json!(2));
    assert_eq!(fixture.executor.advance_run(&first_id).await, "completed");
    assert_eq!(fixture.executor.advance_run(&second_id).await, "completed");
    let first_results = fixture.results(&first_id).await;
    let second_results = fixture.results(&second_id).await;
    assert!(first_results.get("first").is_some(), "{first_results}");
    assert!(first_results.get("second").is_none(), "{first_results}");
    assert!(second_results.get("second").is_some(), "{second_results}");
    assert!(second_results.get("first").is_none(), "{second_results}");
    fixture.cleanup().await;
}

/// T3: a fired trigger admits its occurrence (with the payload's plan,
/// project and input), dispatches it, and is not immediately due again.
#[tokio::test]
async fn a_fired_trigger_admits_and_dispatches_its_occurrence() {
    let fixture = fixture().await;
    let workflow = fixture
        .create_workflow(json!({"nodes": {"current": {"type": "pass"}}, "edges": []}))
        .await;
    assert_eq!(
        fixture
            .create_plan(
                &workflow,
                json!({"nodes": {"first": {"type": "pass"}}, "edges": []})
            )
            .await,
        1
    );
    assert_eq!(
        fixture
            .create_plan(
                &workflow,
                json!({"nodes": {"triggered": {"type": "pass"}}, "edges": []})
            )
            .await,
        2
    );
    let created = request(
        &fixture.app,
        "POST",
        "/api/workflows/triggers",
        Some(json!({
            "workflow_id": workflow,
            "kind": "cron",
            "pattern": "0 3 * * *",
            "payload": {"plan_version": 2, "project_id": "project-1", "why": "test"},
        })),
    )
    .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let trigger_id = response_json(created).await["id"]
        .as_str()
        .expect("trigger id")
        .to_string();

    let fired = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/triggers/{trigger_id}/fire"),
        Some(json!({})),
    )
    .await;
    assert_eq!(fired.status(), StatusCode::OK);
    let fired = response_json(fired).await;
    assert_eq!(fired["run"]["plan_version"], json!(2));
    assert_eq!(fired["run"]["project_id"], json!("project-1"));
    assert_eq!(fired["run"]["signals"][0]["why"], json!("test"));
    let run_id = fired["run"]["id"].as_str().expect("run id").to_string();

    let run = fixture.wait_for_terminal(&run_id).await;
    assert_eq!(run.state, "completed");
    let results = fixture.results(&run_id).await;
    assert!(
        results.get("triggered").is_some(),
        "the pinned plan ran: {results}"
    );
    assert!(results.get("current").is_none(), "{results}");

    let due = request(&fixture.app, "GET", "/api/workflows/triggers/due", None).await;
    let due = response_json(due).await;
    assert!(
        due["data"]
            .as_array()
            .expect("due list")
            .iter()
            .all(|trigger| trigger["id"] != json!(trigger_id)),
        "a fired trigger must not be due again immediately: {due}"
    );
    let again = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/triggers/{trigger_id}/fire"),
        Some(json!({})),
    )
    .await;
    assert_eq!(again.status(), StatusCode::CONFLICT);
    fixture.cleanup().await;
}

/// F02: with only draft plans, a run started without an explicit version is
/// refused instead of executing an unapproved plan.
#[tokio::test]
async fn starting_without_a_version_requires_an_approved_plan() {
    let fixture = fixture_without_dispatch().await;
    let workflow = fixture
        .create_workflow(json!({"nodes": {"current": {"type": "pass"}}, "edges": []}))
        .await;
    fixture
        .create_plan(
            &workflow,
            json!({"nodes": {"draft": {"type": "pass"}}, "edges": []}),
        )
        .await;
    let response = request(
        &fixture.app,
        "POST",
        "/api/workflows/runs",
        Some(json!({"workflow_id": workflow})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    fixture.cleanup().await;
}

/// F02: without an explicit version the run pins the latest approved plan,
/// never the newest unapproved one.
#[tokio::test]
async fn starting_without_a_version_pins_the_latest_approved_plan() {
    let fixture = fixture_without_dispatch().await;
    let workflow = fixture
        .create_workflow(json!({"nodes": {"current": {"type": "pass"}}, "edges": []}))
        .await;
    // v1 stays a draft; v2 is approved.
    assert_eq!(
        fixture
            .create_plan(
                &workflow,
                json!({"nodes": {"draft": {"type": "pass"}}, "edges": []})
            )
            .await,
        1
    );
    assert_eq!(
        fixture
            .create_plan(
                &workflow,
                json!({"nodes": {"approved": {"type": "pass"}}, "edges": []})
            )
            .await,
        2
    );
    fixture.approve_plan(&workflow, 2).await;
    let run = fixture.start_run(&workflow, None).await;
    assert_eq!(run["plan_version"], json!(2));
    let run_id = run["id"].as_str().expect("run id").to_string();
    assert_eq!(fixture.executor.advance_run(&run_id).await, "completed");
    let results = fixture.results(&run_id).await;
    assert!(results.get("approved").is_some(), "{results}");
    assert!(results.get("draft").is_none(), "{results}");
    fixture.cleanup().await;
}

/// LIF3-1: a draft plan approved through the API becomes the plan a plain
/// Start resolves, and the admitted run executes it. Approval is one-way:
/// an approved version is never silently re-stamped.
#[tokio::test]
async fn an_approved_plan_can_be_started_without_a_version() {
    let fixture = fixture_without_dispatch().await;
    let workflow = fixture
        .create_workflow(json!({"nodes": {"current": {"type": "pass"}}, "edges": []}))
        .await;
    let version = fixture
        .create_plan(
            &workflow,
            json!({"nodes": {"approved": {"type": "pass"}}, "edges": []}),
        )
        .await;

    // A draft is not executable by default.
    let refused = request(
        &fixture.app,
        "POST",
        "/api/workflows/runs",
        Some(json!({"workflow_id": workflow})),
    )
    .await;
    assert_eq!(refused.status(), StatusCode::CONFLICT);

    let approved = fixture.approve_plan(&workflow, version).await;
    assert_eq!(approved["state"], json!("approved"));
    assert!(approved["approved_at"].is_string(), "{approved}");

    // Approval is not repeatable: the same version is never re-stamped.
    let again = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/{workflow}/plans/{version}/approve"),
        Some(json!({})),
    )
    .await;
    assert_eq!(again.status(), StatusCode::CONFLICT);

    // An unknown version is a 404, not a silent no-op.
    let unknown = request(
        &fixture.app,
        "POST",
        &format!("/api/workflows/{workflow}/plans/{}/approve", version + 1),
        Some(json!({})),
    )
    .await;
    assert_eq!(unknown.status(), StatusCode::NOT_FOUND);

    // The plain Start now resolves the approved plan and runs it.
    let run = fixture.start_run(&workflow, None).await;
    assert_eq!(run["plan_version"], json!(version));
    let run_id = run["id"].as_str().expect("run id").to_string();
    assert_eq!(fixture.executor.advance_run(&run_id).await, "completed");
    let results = fixture.results(&run_id).await;
    assert!(results.get("approved").is_some(), "{results}");
    assert!(results.get("current").is_none(), "{results}");
    fixture.cleanup().await;
}

/// T4: a run admitted just before a crash is executed after the restart by
/// the recovery sweep, still against its pinned plan.
#[tokio::test]
async fn an_admitted_run_survives_restart_and_executes_its_pinned_plan() {
    let fixture = fixture().await;
    let workflow = fixture
        .create_workflow(json!({"nodes": {"current": {"type": "pass"}}, "edges": []}))
        .await;
    assert_eq!(
        fixture
            .create_plan(
                &workflow,
                json!({"nodes": {"first": {"type": "pass"}}, "edges": []})
            )
            .await,
        1
    );
    assert_eq!(
        fixture
            .create_plan(
                &workflow,
                json!({"nodes": {"second": {"type": "pass"}}, "edges": []})
            )
            .await,
        2
    );
    // The crash window: the run was admitted durably but never dispatched.
    let run = phoenix_api_kernel::workflow_admission::new_run(&workflow, 2, None, "[]".to_string());
    fixture
        .repositories
        .workflows
        .insert_workflow_run(&run)
        .await
        .expect("admit the run");
    // A fresh executor is a restart: nothing in memory remembers the run.
    let restarted = Arc::new(WorkflowExecutor::new(
        fixture.repositories.workflows.clone(),
        fixture.store.clone(),
        fixture.agent.clone(),
        fixture.tools.clone(),
    ));
    let swept = restarted.sweep_resumable_runs(100).await;
    assert!(
        swept.contains(&run.id),
        "the sweep re-dispatched the run: {swept:?}"
    );
    let completed = fixture.wait_for_terminal(&run.id).await;
    assert_eq!(completed.state, "completed");
    let results = fixture.results(&run.id).await;
    assert!(
        results.get("second").is_some(),
        "the pinned plan ran: {results}"
    );
    assert!(results.get("first").is_none(), "{results}");
    assert!(results.get("current").is_none(), "{results}");
    fixture.cleanup().await;
}

/// Cancelling a workflow must reach a tool node that is already running.
#[tokio::test]
async fn cancellation_aborts_an_in_flight_tool_node() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = fixture_without_dispatch().await;
    let started = Arc::new(tokio::sync::Notify::new());
    let observed_owner = Arc::new(std::sync::Mutex::new(None));
    let mut tools = fixture.tools.clone();
    tools
        .register_plugin_tool(Arc::new(BlockingWorkflowTool {
            started: Arc::clone(&started),
            owner_id: Arc::clone(&observed_owner),
        }))
        .map_err(std::io::Error::other)?;
    let executor = Arc::new(WorkflowExecutor::new(
        fixture.repositories.workflows.clone(),
        fixture.store.clone(),
        fixture.agent.clone(),
        tools,
    ));
    let workflow = fixture
        .create_workflow(json!({"nodes": {}, "edges": []}))
        .await;
    let workflow_owner = fixture
        .repositories
        .workflows
        .get_workflow(&workflow)
        .await?
        .ok_or_else(|| std::io::Error::other("created workflow could not be read"))?
        .owner_id
        .ok_or_else(|| std::io::Error::other("created workflow has no owner"))?;
    fixture
        .create_plan(
            &workflow,
            json!({
                "nodes": {
                    "blocked": {
                        "type": "tool",
                        "prompt": json!({
                            "tool": "workflow_blocking_probe",
                            "input": {}
                        })
                        .to_string()
                    }
                },
                "edges": []
            }),
        )
        .await;
    let run = fixture.start_run(&workflow, None).await;
    let run_id = run["id"]
        .as_str()
        .ok_or_else(|| std::io::Error::other("workflow run response omitted its id"))?
        .to_string();

    let advancing_executor = Arc::clone(&executor);
    let advancing_run_id = run_id.clone();
    let advance =
        tokio::spawn(async move { advancing_executor.advance_run(&advancing_run_id).await });
    tokio::time::timeout(Duration::from_secs(5), started.notified()).await?;
    executor.cancel(&run_id);
    let state = tokio::time::timeout(Duration::from_secs(2), advance).await??;
    assert_eq!(state, "cancelled");
    let recorded_owner = match observed_owner.lock() {
        Ok(owner_id) => owner_id.clone(),
        Err(_) => return Err(std::io::Error::other("owner probe was poisoned").into()),
    };
    assert_eq!(recorded_owner.as_deref(), Some(workflow_owner.as_str()));

    fixture.cleanup().await;
    Ok(())
}
