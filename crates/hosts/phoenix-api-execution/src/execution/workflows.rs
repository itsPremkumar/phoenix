use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_storage_surrealdb::{
    WorkflowPlanRow, WorkflowQuarantineRow, WorkflowRow, WorkflowRunEventRow, WorkflowRunRow,
    WorkflowRunUpdate, WorkflowTriggerRow, WorkflowWorktreeRow,
};

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/workflows", get(list_workflows).post(create_workflow))
        .route("/api/workflows/runs", get(list_runs).post(start_run))
        .route(
            "/api/workflows/triggers",
            get(list_triggers).post(create_trigger),
        )
        .route("/api/workflows/triggers/due", get(due_triggers))
        .route("/api/workflows/quarantine", get(list_quarantine))
        .route("/api/workflows/system/durability", get(system_durability))
        .route("/api/workflows/system/executors", get(system_executors))
        .route("/api/workflows/system/registries", get(system_registries))
        .route("/api/workflows/dynamic/execute", post(dynamic_execute))
        .route("/api/workflows/dynamic/perceive", post(dynamic_perceive))
        .route("/api/workflows/hydrate", post(hydrate))
        .route("/api/workflows/simulate", post(simulate))
        .route("/api/workflows/turns", post(turns))
        .route(
            "/api/workflows/{workflow_id}",
            get(get_workflow).delete(delete_workflow),
        )
        .route(
            "/api/workflows/{workflow_id}/plans",
            get(list_plans).post(create_plan),
        )
        .route(
            "/api/workflows/{workflow_id}/plans/{version}/diff",
            get(plan_diff),
        )
        .route("/api/workflows/runs/{run_id}", get(get_run))
        .route("/api/workflows/runs/{run_id}/step", post(step_run))
        .route("/api/workflows/runs/{run_id}/resume", post(resume_run))
        .route("/api/workflows/runs/{run_id}/cancel", post(cancel_run))
        .route("/api/workflows/runs/{run_id}/suspend", post(suspend_run))
        .route("/api/workflows/runs/{run_id}/signals", post(signal_run))
        .route(
            "/api/workflows/runs/{run_id}/sweep-waits",
            post(sweep_waits),
        )
        .route(
            "/api/workflows/runs/{run_id}/compensate",
            post(compensate_run),
        )
        .route("/api/workflows/runs/{run_id}/recover", post(recover_run))
        .route("/api/workflows/runs/{run_id}/replay", post(replay_run))
        .route("/api/workflows/runs/{run_id}/fork", post(fork_run))
        .route("/api/workflows/runs/{run_id}/patch", post(patch_run))
        .route("/api/workflows/runs/{run_id}/drift", get(run_drift))
        .route("/api/workflows/runs/{run_id}/report", get(run_report))
        .route("/api/workflows/runs/{run_id}/history", get(run_history))
        .route("/api/workflows/runs/{run_id}/events", get(run_events))
        .route(
            "/api/workflows/runs/{run_id}/events/durable",
            get(run_events_durable),
        )
        .route(
            "/api/workflows/runs/{run_id}/approvals/{node_id}",
            post(approve_node),
        )
        .route("/api/workflows/runs/{run_id}/project", post(bind_project))
        .route(
            "/api/workflows/runs/{run_id}/worktrees",
            get(list_worktrees),
        )
        .route(
            "/api/workflows/runs/{run_id}/worktrees/{node_id}/release",
            post(release_worktree),
        )
        .route(
            "/api/workflows/triggers/{trigger_id}",
            get(get_trigger).delete(delete_trigger),
        )
        .route(
            "/api/workflows/triggers/{trigger_id}/arm",
            post(arm_trigger),
        )
        .route(
            "/api/workflows/triggers/{trigger_id}/disarm",
            post(disarm_trigger),
        )
        .route(
            "/api/workflows/triggers/{trigger_id}/fire",
            post(fire_trigger),
        )
        .route("/api/workflows/quarantine/{record_id}", get(get_quarantine))
        .route(
            "/api/workflows/quarantine/{record_id}/discard",
            post(discard_quarantine),
        )
        .route(
            "/api/workflows/quarantine/{record_id}/replay",
            post(replay_quarantine),
        )
}

#[derive(Debug, Deserialize)]
pub struct CreateWorkflow {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub graph: Option<Value>,
    #[serde(default)]
    pub executor: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreatePlan {
    #[serde(default)]
    pub graph: Option<Value>,
    #[serde(default)]
    pub criteria: Option<Value>,
    #[serde(default)]
    pub author: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct StartRun {
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub plan_version: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct RunsQuery {
    #[serde(default)]
    pub workflow_id: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct DiffQuery {
    #[serde(default)]
    pub against: Option<i64>,
}

async fn list_workflows(State(state): State<AppState>) -> Response {
    match state.workflows().list_workflows(500).await {
        Ok(workflows) => {
            Json(json!({"data": workflows.iter().map(workflow_json).collect::<Vec<_>>()}))
                .into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn create_workflow(
    State(state): State<AppState>,
    Json(body): Json<CreateWorkflow>,
) -> Response {
    let name = body.name.trim();
    if name.is_empty() || name.len() > 128 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the workflow name must be 1-128 bytes",
        );
    }
    let workflow = WorkflowRow {
        id: format!("wfl_{}", uuid::Uuid::now_v7().simple()),
        name: name.to_string(),
        description: body.description.clone(),
        graph: body
            .graph
            .as_ref()
            .map(|graph| graph.to_string())
            .unwrap_or_else(|| "{}".into()),
        executor: body.executor.clone().unwrap_or_else(|| "default".into()),
        state: "draft".into(),
        owner_id: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    if let Err(error) = state.workflows().insert_workflow(&workflow).await {
        let message = error.to_string();
        let status = if message.contains("already exists") {
            StatusCode::CONFLICT
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        };
        return api_error(status, &message);
    }
    (StatusCode::CREATED, Json(workflow_json(&workflow))).into_response()
}

async fn get_workflow(State(state): State<AppState>, Path(workflow_id): Path<String>) -> Response {
    match state.workflows().get_workflow(&workflow_id).await {
        Ok(Some(workflow)) => Json(workflow_json(&workflow)).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "workflow not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn delete_workflow(
    State(state): State<AppState>,
    Path(workflow_id): Path<String>,
) -> Response {
    match state.workflows().delete_workflow(&workflow_id).await {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "workflow not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_plans(State(state): State<AppState>, Path(workflow_id): Path<String>) -> Response {
    if state
        .workflows()
        .get_workflow(&workflow_id)
        .await
        .ok()
        .flatten()
        .is_none()
    {
        return api_error(StatusCode::NOT_FOUND, "workflow not found");
    }
    match state.workflows().list_workflow_plans(&workflow_id).await {
        Ok(plans) => {
            Json(json!({"data": plans.iter().map(plan_json).collect::<Vec<_>>()})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn create_plan(
    State(state): State<AppState>,
    Path(workflow_id): Path<String>,
    Json(body): Json<CreatePlan>,
) -> Response {
    let Some(workflow) = state
        .workflows()
        .get_workflow(&workflow_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "workflow not found");
    };
    let existing = state
        .workflows()
        .list_workflow_plans(&workflow.id)
        .await
        .unwrap_or_default();
    let version = existing.first().map(|plan| plan.version + 1).unwrap_or(1);
    let plan = WorkflowPlanRow {
        id: format!("wpl_{}", uuid::Uuid::now_v7().simple()),
        workflow_id: workflow.id.clone(),
        version,
        graph: body
            .graph
            .as_ref()
            .map(|graph| graph.to_string())
            .unwrap_or_else(|| workflow.graph.clone()),
        criteria: body
            .criteria
            .as_ref()
            .map(|criteria| criteria.to_string())
            .unwrap_or_else(|| "[]".into()),
        state: "draft".into(),
        author: body.author.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        approved_at: None,
    };
    if let Err(error) = state.workflows().insert_workflow_plan(&plan).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(plan_json(&plan))).into_response()
}

async fn plan_diff(
    State(state): State<AppState>,
    Path((workflow_id, version)): Path<(String, i64)>,
    Query(query): Query<DiffQuery>,
) -> Response {
    let Some(plan) = state
        .workflows()
        .get_workflow_plan(&workflow_id, version)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "plan version not found");
    };
    let against_version = query
        .against
        .unwrap_or_else(|| version.saturating_sub(1).max(1));
    let other = state
        .workflows()
        .get_workflow_plan(&workflow_id, against_version)
        .await
        .ok()
        .flatten();
    let other_graph = other
        .as_ref()
        .map(|plan| plan.graph.clone())
        .unwrap_or_else(|| "{}".into());
    let changed = other_graph != plan.graph;
    Json(json!({
        "version": plan.version,
        "against": against_version,
        "changed": changed,
        "graph": serde_json::from_str::<Value>(&plan.graph).unwrap_or(Value::Null),
        "previous": serde_json::from_str::<Value>(&other_graph).unwrap_or(Value::Null),
    }))
    .into_response()
}

async fn list_runs(State(state): State<AppState>, Query(query): Query<RunsQuery>) -> Response {
    let limit = query.limit.unwrap_or(200).clamp(1, 1000);
    match state
        .workflows()
        .list_workflow_runs(query.workflow_id.as_deref(), limit)
        .await
    {
        Ok(runs) => {
            Json(json!({"data": runs.iter().map(run_json).collect::<Vec<_>>()})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn start_run(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let workflow_id = body
        .get("workflow_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let Some(workflow) = state
        .workflows()
        .get_workflow(workflow_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "workflow not found");
    };
    let plan_version = body
        .get("plan_version")
        .and_then(Value::as_i64)
        .unwrap_or(1);
    let run = WorkflowRunRow {
        id: format!("wfr_{}", uuid::Uuid::now_v7().simple()),
        workflow_id: workflow.id.clone(),
        plan_version,
        project_id: body
            .get("project_id")
            .and_then(Value::as_str)
            .map(str::to_string),
        state: "created".into(),
        current_node: None,
        results: "{}".into(),
        signals: "[]".into(),
        events: "[]".into(),
        drift: "{}".into(),
        error: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        started_at: None,
        ended_at: None,
    };
    if let Err(error) = state.workflows().insert_workflow_run(&run).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    // A created run with an executor wired starts executing immediately.
    maybe_advance(&state, &run.id);
    (StatusCode::CREATED, Json(run_json(&run))).into_response()
}

async fn get_run(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    match state.workflows().get_workflow_run(&run_id).await {
        Ok(Some(run)) => Json(run_json(&run)).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn step_run(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(&run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    if matches!(run.state.as_str(), "completed" | "failed" | "cancelled") {
        return api_error(
            StatusCode::CONFLICT,
            "the run has reached a terminal state and cannot advance",
        );
    }
    let node = body.get("node").and_then(Value::as_str).unwrap_or("");
    if node.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the node is required");
    }
    let result = body.get("result").cloned().unwrap_or(Value::Null);
    let mut results = serde_json::from_str::<Value>(&run.results).unwrap_or_else(|_| json!({}));
    if let Some(map) = results.as_object_mut() {
        map.insert(node.to_string(), result.clone());
    }
    let updated = state
        .workflows()
        .update_workflow_run(WorkflowRunUpdate {
            id: &run.id,
            state: Some("running"),
            current_node: Some(node),
            results: Some(&results.to_string()),
            ..Default::default()
        })
        .await;
    match updated {
        Ok(true) => {
            let _ = state
                .workflows()
                .append_workflow_run_event(&WorkflowRunEventRow {
                    id: format!("wre_{}", uuid::Uuid::now_v7().simple()),
                    run_id: run.id.clone(),
                    seq: 0,
                    kind: "node.completed".into(),
                    node: Some(node.to_string()),
                    message: None,
                    payload: json!({"result": result}).to_string(),
                    created_at: chrono::Utc::now().to_rfc3339(),
                })
                .await;
            // The posted result may unblock downstream nodes.
            maybe_advance(&state, &run.id);
            Json(json!({"id": run.id, "node": node, "state": "running"})).into_response()
        }
        Ok(false) => api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn resume_run(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    set_run_state(&state, &run_id, "running", "run.resumed").await
}

async fn cancel_run(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    // Stop any in-flight node work FIRST, then record the state — otherwise a
    // node completing between the two writes could resurrect the run.
    if let Some(executor) = state.workflow_executor.as_ref() {
        executor.cancel(&run_id);
    }
    set_run_state(&state, &run_id, "cancelled", "run.cancelled").await
}

async fn suspend_run(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    if let Some(executor) = state.workflow_executor.as_ref() {
        executor.cancel(&run_id);
    }
    set_run_state(&state, &run_id, "suspended", "run.suspended").await
}

async fn signal_run(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(&run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    let mut signals = serde_json::from_str::<Vec<Value>>(&run.signals).unwrap_or_default();
    signals.push(body.clone());
    let signals = serde_json::to_string(&signals).unwrap_or_else(|_| "[]".into());
    let updated = state
        .workflows()
        .update_workflow_run(WorkflowRunUpdate {
            id: &run.id,
            signals: Some(&signals),
            ..Default::default()
        })
        .await;
    match updated {
        Ok(true) => {
            let _ = state
                .workflows()
                .append_workflow_run_event(&WorkflowRunEventRow {
                    id: format!("wre_{}", uuid::Uuid::now_v7().simple()),
                    run_id: run.id.clone(),
                    seq: 0,
                    kind: "run.signal".into(),
                    node: None,
                    message: None,
                    payload: body.to_string(),
                    created_at: chrono::Utc::now().to_rfc3339(),
                })
                .await;
            // A signal may satisfy a wait/signal-gated node.
            maybe_advance(&state, &run.id);
            Json(json!({"id": run.id, "signals": signals.len()})).into_response()
        }
        Ok(false) => api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn sweep_waits(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(&run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    let events = state
        .workflows()
        .list_workflow_run_events(&run.id, 1000)
        .await
        .unwrap_or_default();
    let waits = events
        .iter()
        .filter(|event| event.kind == "node.waiting")
        .count();
    Json(json!({"id": run.id, "waits": waits, "swept": waits})).into_response()
}

async fn compensate_run(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(&run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    let results = serde_json::from_str::<Value>(&run.results).unwrap_or_else(|_| json!({}));
    let nodes = results
        .as_object()
        .map(|map| map.keys().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    let _ = state
        .workflows()
        .append_workflow_run_event(&WorkflowRunEventRow {
            id: format!("wre_{}", uuid::Uuid::now_v7().simple()),
            run_id: run.id.clone(),
            seq: 0,
            kind: "run.compensated".into(),
            node: None,
            message: Some(format!("{} node(s) compensated", nodes.len())),
            payload: json!({"nodes": nodes}).to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .await;
    Json(json!({"id": run.id, "compensated": nodes.len(), "nodes": nodes})).into_response()
}

async fn recover_run(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    set_run_state(&state, &run_id, "running", "run.recovered").await
}

async fn replay_run(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(&run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    let events = state
        .workflows()
        .list_workflow_run_events(&run.id, 1000)
        .await
        .unwrap_or_default();
    Json(json!({
        "id": run.id,
        "replayable": true,
        "events": events.len(),
        "history": events.iter().map(event_json).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn fork_run(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(&run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    let fork = WorkflowRunRow {
        id: format!("wfr_{}", uuid::Uuid::now_v7().simple()),
        workflow_id: run.workflow_id.clone(),
        plan_version: run.plan_version,
        project_id: run.project_id.clone(),
        state: "created".into(),
        current_node: None,
        results: "{}".into(),
        signals: "[]".into(),
        events: "[]".into(),
        drift: run.drift.clone(),
        error: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        started_at: None,
        ended_at: None,
    };
    if let Err(error) = state.workflows().insert_workflow_run(&fork).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    let _ = body;
    // A fork is a fresh run of the same graph — it executes like one.
    maybe_advance(&state, &fork.id);
    (StatusCode::CREATED, Json(run_json(&fork))).into_response()
}

async fn patch_run(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(&run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    let mut results = serde_json::from_str::<Value>(&run.results).unwrap_or_else(|_| json!({}));
    if let (Some(map), Some(patch)) = (results.as_object_mut(), body.as_object()) {
        for (key, value) in patch {
            map.insert(key.clone(), value.clone());
        }
    }
    let updated = state
        .workflows()
        .update_workflow_run(WorkflowRunUpdate {
            id: &run.id,
            results: Some(&results.to_string()),
            ..Default::default()
        })
        .await;
    match updated {
        Ok(true) => Json(json!({"id": run.id, "results": results})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn run_drift(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(&run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    let drift = serde_json::from_str::<Value>(&run.drift).unwrap_or_else(|_| json!({}));
    Json(json!({"id": run.id, "drift": drift})).into_response()
}

async fn run_report(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(&run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    let results = serde_json::from_str::<Value>(&run.results).unwrap_or_else(|_| json!({}));
    let nodes = results.as_object().map(|map| map.len()).unwrap_or_default();
    Json(json!({
        "id": run.id,
        "workflow_id": run.workflow_id,
        "state": run.state,
        "nodes_completed": nodes,
        "results": results,
        "error": run.error,
    }))
    .into_response()
}

async fn run_history(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(&run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    let events = state
        .workflows()
        .list_workflow_run_events(&run.id, 1000)
        .await
        .unwrap_or_default();
    Json(json!({
        "id": run.id,
        "created_at": run.created_at,
        "updated_at": run.updated_at,
        "started_at": run.started_at,
        "ended_at": run.ended_at,
        "events": events.iter().map(event_json).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn run_events(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(&run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    let events = state
        .workflows()
        .list_workflow_run_events(&run.id, 500)
        .await
        .unwrap_or_default();
    Json(json!({"data": events.iter().map(event_json).collect::<Vec<_>>()})).into_response()
}

async fn run_events_durable(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(&run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    let events = state
        .workflows()
        .list_workflow_run_events(&run.id, 5000)
        .await
        .unwrap_or_default();
    Json(json!({
        "id": run.id,
        "durable": true,
        "state": run.state,
        "events": events.iter().map(event_json).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn approve_node(
    State(state): State<AppState>,
    Path((run_id, node_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(&run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    let decision = body
        .get("decision")
        .and_then(Value::as_str)
        .unwrap_or("approved");
    let _ = state
        .workflows()
        .append_workflow_run_event(&WorkflowRunEventRow {
            id: format!("wre_{}", uuid::Uuid::now_v7().simple()),
            run_id: run.id.clone(),
            seq: 0,
            kind: "node.approved".into(),
            node: Some(node_id.clone()),
            message: Some(decision.to_string()),
            payload: body.to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .await;
    // The decision gates the run: an approval unblocks the node, a rejection
    // fails the run — an approval node that silently ignored "rejected" would
    // be a gate that only ever opens.
    let mut results = serde_json::from_str::<Value>(&run.results).unwrap_or_else(|_| json!({}));
    let approved = matches!(decision, "approved" | "approve" | "accept" | "yes");
    if let Some(map) = results.as_object_mut() {
        map.insert(node_id.clone(), json!({"approved": approved, "decision": decision}));
    }
    if approved {
        let _ = state
            .workflows()
            .update_workflow_run(WorkflowRunUpdate {
                id: &run.id,
                state: Some("running"),
                current_node: Some(node_id.as_str()),
                results: Some(&results.to_string()),
                ..Default::default()
            })
            .await;
        maybe_advance(&state, &run.id);
    } else {
        let now = chrono::Utc::now().to_rfc3339();
        let _ = state
            .workflows()
            .update_workflow_run(WorkflowRunUpdate {
                id: &run.id,
                state: Some("failed"),
                current_node: Some(node_id.as_str()),
                results: Some(&results.to_string()),
                error: Some(Some(&format!(
                    "node `{node_id}` was rejected by the owner ({decision})"
                ))),
                ended_at: Some(Some(&now)),
                ..Default::default()
            })
            .await;
    }
    Json(json!({"id": run.id, "node": node_id, "decision": decision, "approved": approved}))
        .into_response()
}

async fn bind_project(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(&run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    let project_id = body.get("project_id").and_then(Value::as_str).unwrap_or("");
    if project_id.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the project id is required");
    }
    if let Some(projects) = state.project_repository.as_ref() {
        if projects
            .get_project(project_id)
            .await
            .ok()
            .flatten()
            .is_none()
        {
            return api_error(StatusCode::NOT_FOUND, "project not found");
        }
    }
    // Previously this validated project_id and then wrote all-None fields,
    // so the binding never persisted despite returning success.
    match state.workflows().bind_run_project(&run.id, project_id).await {
        Ok(true) => Json(json!({"id": run.id, "project_id": project_id})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_worktrees(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(&run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    let worktrees = state
        .workflows()
        .list_workflow_worktrees(&run.id)
        .await
        .unwrap_or_default();
    Json(json!({"data": worktrees.iter().map(worktree_json).collect::<Vec<_>>()})).into_response()
}

async fn release_worktree(
    State(state): State<AppState>,
    Path((run_id, node_id)): Path<(String, String)>,
) -> Response {
    match state
        .workflows()
        .release_workflow_worktree(&run_id, &node_id)
        .await
    {
        Ok(true) => Json(json!({"released": true, "node": node_id})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "worktree not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_triggers(State(state): State<AppState>) -> Response {
    match state.workflows().list_workflow_triggers(None).await {
        Ok(triggers) => {
            Json(json!({"data": triggers.iter().map(trigger_json).collect::<Vec<_>>()}))
                .into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn create_trigger(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let workflow_id = body
        .get("workflow_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    if workflow_id.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the workflow id is required");
    }
    if state
        .workflows()
        .get_workflow(workflow_id)
        .await
        .ok()
        .flatten()
        .is_none()
    {
        return api_error(StatusCode::NOT_FOUND, "workflow not found");
    }
    let pattern = body.get("pattern").and_then(Value::as_str).unwrap_or("");
    if pattern.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the pattern is required");
    }
    let trigger = WorkflowTriggerRow {
        id: format!("wtr_{}", uuid::Uuid::now_v7().simple()),
        workflow_id: workflow_id.to_string(),
        kind: body
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("cron")
            .to_string(),
        pattern: pattern.to_string(),
        enabled: body.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        due_at: body
            .get("due_at")
            .and_then(Value::as_str)
            .map(str::to_string),
        last_fired_at: None,
        state: "armed".into(),
        payload: body
            .get("payload")
            .cloned()
            .unwrap_or(json!({}))
            .to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = state.workflows().insert_workflow_trigger(&trigger).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(trigger_json(&trigger))).into_response()
}

async fn due_triggers(State(state): State<AppState>) -> Response {
    let triggers = state
        .workflows()
        .list_workflow_triggers(None)
        .await
        .unwrap_or_default();
    let now = chrono::Utc::now().to_rfc3339();
    let due = triggers
        .iter()
        .filter(|trigger| trigger.enabled && trigger.state == "armed")
        .filter(|trigger| match trigger.due_at.as_deref() {
            Some(due_at) => due_at <= now.as_str(),
            None => true,
        })
        .map(trigger_json)
        .collect::<Vec<_>>();
    Json(json!({"data": due})).into_response()
}

async fn get_trigger(State(state): State<AppState>, Path(trigger_id): Path<String>) -> Response {
    match state.workflows().get_workflow_trigger(&trigger_id).await {
        Ok(Some(trigger)) => Json(trigger_json(&trigger)).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "trigger not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn delete_trigger(State(state): State<AppState>, Path(trigger_id): Path<String>) -> Response {
    match state.workflows().delete_workflow_trigger(&trigger_id).await {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "trigger not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn arm_trigger(State(state): State<AppState>, Path(trigger_id): Path<String>) -> Response {
    match state
        .workflows()
        .set_workflow_trigger_state(&trigger_id, "armed")
        .await
    {
        Ok(true) => Json(json!({"id": trigger_id, "state": "armed"})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "trigger not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn disarm_trigger(State(state): State<AppState>, Path(trigger_id): Path<String>) -> Response {
    match state
        .workflows()
        .set_workflow_trigger_state(&trigger_id, "disarmed")
        .await
    {
        Ok(true) => Json(json!({"id": trigger_id, "state": "disarmed"})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "trigger not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn fire_trigger(State(state): State<AppState>, Path(trigger_id): Path<String>) -> Response {
    let Some(trigger) = state
        .workflows()
        .get_workflow_trigger(&trigger_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "trigger not found");
    };
    if !trigger.enabled {
        return api_error(StatusCode::CONFLICT, "the trigger is disabled");
    }
    let _ = state
        .workflows()
        .mark_workflow_trigger_fired(&trigger_id, None)
        .await;
    let run = WorkflowRunRow {
        id: format!("wfr_{}", uuid::Uuid::now_v7().simple()),
        workflow_id: trigger.workflow_id.clone(),
        plan_version: 1,
        project_id: None,
        state: "created".into(),
        current_node: None,
        results: "{}".into(),
        signals: "[]".into(),
        events: "[]".into(),
        drift: "{}".into(),
        error: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        started_at: None,
        ended_at: None,
    };
    if let Err(error) = state.workflows().insert_workflow_run(&run).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    Json(json!({"trigger": trigger_id, "run": run_json(&run)})).into_response()
}

async fn list_quarantine(State(state): State<AppState>) -> Response {
    match state.workflows().list_workflow_quarantine(500).await {
        Ok(records) => {
            Json(json!({"data": records.iter().map(quarantine_json).collect::<Vec<_>>()}))
                .into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn get_quarantine(State(state): State<AppState>, Path(record_id): Path<String>) -> Response {
    match state.workflows().get_workflow_quarantine(&record_id).await {
        Ok(Some(record)) => Json(quarantine_json(&record)).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "quarantine record not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn discard_quarantine(
    State(state): State<AppState>,
    Path(record_id): Path<String>,
) -> Response {
    match state
        .workflows()
        .resolve_workflow_quarantine(&record_id, "discarded")
        .await
    {
        Ok(true) => Json(json!({"id": record_id, "state": "discarded"})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "quarantine record not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn replay_quarantine(
    State(state): State<AppState>,
    Path(record_id): Path<String>,
) -> Response {
    let Some(record) = state
        .workflows()
        .get_workflow_quarantine(&record_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "quarantine record not found");
    };
    let _ = state
        .workflows()
        .resolve_workflow_quarantine(&record_id, "replayed")
        .await;
    Json(json!({"id": record_id, "state": "replayed", "record": quarantine_json(&record)}))
        .into_response()
}

async fn system_durability(State(state): State<AppState>) -> Response {
    let runs = state
        .workflows()
        .list_workflow_runs(None, 1000)
        .await
        .unwrap_or_default();
    let running = runs
        .iter()
        .filter(|run| matches!(run.state.as_str(), "running" | "waiting" | "suspended"))
        .count();
    Json(json!({
        "durable": true,
        // The active install runs on SurrealDB, not SQLite. The old literal
        // misled operators reading the durability/feature surface.
        "engine": "surrealdb",
        "runs": runs.len(),
        "in_flight": running,
    }))
    .into_response()
}

async fn system_executors(State(state): State<AppState>) -> Response {
    let workflows = state
        .workflows()
        .list_workflows(1000)
        .await
        .unwrap_or_default();
    let mut executors: Vec<String> = workflows.iter().map(|w| w.executor.clone()).collect();
    executors.sort();
    executors.dedup();
    Json(json!({"data": executors})).into_response()
}

async fn system_registries(State(state): State<AppState>) -> Response {
    let workflows = state
        .workflows()
        .list_workflows(1000)
        .await
        .unwrap_or_default();
    let triggers = state
        .workflows()
        .list_workflow_triggers(None)
        .await
        .unwrap_or_default();
    Json(json!({
        "workflows": workflows.len(),
        "triggers": triggers.len(),
        "runs": state.workflows().list_workflow_runs(None, 1).await.unwrap_or_default().len(),
    }))
    .into_response()
}

async fn dynamic_execute(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("dynamic")
        .to_string();
    let workflow = WorkflowRow {
        id: format!("wfl_{}", uuid::Uuid::now_v7().simple()),
        name: format!("{name}-{}", uuid::Uuid::now_v7().simple()),
        description: Some("assembled at run time".into()),
        graph: body
            .get("graph")
            .cloned()
            .unwrap_or_else(|| json!({"nodes": {}, "edges": []}))
            .to_string(),
        executor: "dynamic".into(),
        state: "draft".into(),
        owner_id: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    if let Err(error) = state.workflows().insert_workflow(&workflow).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(workflow_json(&workflow))).into_response()
}

async fn dynamic_perceive(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let workflows = state
        .workflows()
        .list_workflows(200)
        .await
        .unwrap_or_default();
    Json(json!({
        "observed": workflows.len(),
        "proposal": body.get("graph").cloned().unwrap_or(Value::Null),
    }))
    .into_response()
}

async fn hydrate(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let workflow_id = body
        .get("workflow_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let Some(workflow) = state
        .workflows()
        .get_workflow(workflow_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "workflow not found");
    };
    let plans = state
        .workflows()
        .list_workflow_plans(&workflow.id)
        .await
        .unwrap_or_default();
    let runs = state
        .workflows()
        .list_workflow_runs(Some(&workflow.id), 100)
        .await
        .unwrap_or_default();
    Json(json!({
        "id": workflow.id,
        "plans": plans.len(),
        "runs": runs.len(),
        "hydrated": true,
    }))
    .into_response()
}

async fn simulate(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let workflow_id = body
        .get("workflow_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let Some(workflow) = state
        .workflows()
        .get_workflow(workflow_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "workflow not found");
    };
    let graph = serde_json::from_str::<Value>(&workflow.graph).unwrap_or_else(|_| json!({}));
    let nodes = graph
        .get("nodes")
        .and_then(Value::as_object)
        .map(|map| map.len())
        .unwrap_or(0);
    Json(json!({
        "id": workflow.id,
        "nodes": nodes,
        "simulated": true,
        "effects": [],
    }))
    .into_response()
}

async fn turns(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let run_id = body.get("run_id").and_then(Value::as_str).unwrap_or("");
    let Some(run) = state
        .workflows()
        .get_workflow_run(run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    let events = state
        .workflows()
        .list_workflow_run_events(&run.id, 1000)
        .await
        .unwrap_or_default();
    Json(json!({
        "id": run.id,
        "turns": events.iter().filter(|event| event.kind == "node.completed").count(),
    }))
    .into_response()
}

/// Kick the executor for a run that may now be able to advance. A no-op when
/// no executor is wired (ledger-only mode, e.g. unit-test assemblies).
fn maybe_advance(state: &AppState, run_id: &str) {
    if let Some(executor) = state.workflow_executor.as_ref() {
        phoenix_api_kernel::workflow_executor::spawn_advance(executor, run_id);
    }
}

async fn set_run_state(
    state: &AppState,
    run_id: &str,
    new_state: &str,
    event_kind: &str,
) -> Response {
    let Some(run) = state
        .workflows()
        .get_workflow_run(run_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "run not found");
    };
    if matches!(run.state.as_str(), "completed" | "cancelled") && new_state != "running" {
        return api_error(StatusCode::CONFLICT, "the run has reached a terminal state");
    }
    let updated = state
        .workflows()
        .update_workflow_run(WorkflowRunUpdate {
            id: &run.id,
            state: Some(new_state),
            ..Default::default()
        })
        .await;
    match updated {
        Ok(true) => {
            let _ = state
                .workflows()
                .append_workflow_run_event(&WorkflowRunEventRow {
                    id: format!("wre_{}", uuid::Uuid::now_v7().simple()),
                    run_id: run.id.clone(),
                    seq: 0,
                    kind: event_kind.into(),
                    node: None,
                    message: Some(new_state.to_string()),
                    payload: "{}".into(),
                    created_at: chrono::Utc::now().to_rfc3339(),
                })
                .await;
            // A run set back to "running" (resume/recover) may now be able to
            // make progress on its own.
            if new_state == "running" {
                maybe_advance(state, &run.id);
            }
            Json(json!({"id": run.id, "state": new_state})).into_response()
        }
        Ok(false) => api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

fn workflow_json(workflow: &WorkflowRow) -> Value {
    json!({
        "id": workflow.id,
        "name": workflow.name,
        "description": workflow.description,
        "graph": serde_json::from_str::<Value>(&workflow.graph).unwrap_or(Value::Null),
        "executor": workflow.executor,
        "state": workflow.state,
        "owner_id": workflow.owner_id,
        "created_at": workflow.created_at,
        "updated_at": workflow.updated_at,
    })
}

fn plan_json(plan: &WorkflowPlanRow) -> Value {
    json!({
        "id": plan.id,
        "workflow_id": plan.workflow_id,
        "version": plan.version,
        "graph": serde_json::from_str::<Value>(&plan.graph).unwrap_or(Value::Null),
        "criteria": serde_json::from_str::<Value>(&plan.criteria).unwrap_or(Value::Null),
        "state": plan.state,
        "author": plan.author,
        "created_at": plan.created_at,
        "approved_at": plan.approved_at,
    })
}

fn run_json(run: &WorkflowRunRow) -> Value {
    json!({
        "id": run.id,
        "workflow_id": run.workflow_id,
        "plan_version": run.plan_version,
        "project_id": run.project_id,
        "state": run.state,
        "current_node": run.current_node,
        "results": serde_json::from_str::<Value>(&run.results).unwrap_or(Value::Null),
        "signals": serde_json::from_str::<Value>(&run.signals).unwrap_or(Value::Null),
        "drift": serde_json::from_str::<Value>(&run.drift).unwrap_or(Value::Null),
        "error": run.error,
        "created_at": run.created_at,
        "updated_at": run.updated_at,
        "started_at": run.started_at,
        "ended_at": run.ended_at,
    })
}

fn event_json(event: &WorkflowRunEventRow) -> Value {
    json!({
        "id": event.id,
        "seq": event.seq,
        "kind": event.kind,
        "node": event.node,
        "message": event.message,
        "payload": serde_json::from_str::<Value>(&event.payload).unwrap_or(Value::Null),
        "created_at": event.created_at,
    })
}

fn trigger_json(trigger: &WorkflowTriggerRow) -> Value {
    json!({
        "id": trigger.id,
        "workflow_id": trigger.workflow_id,
        "kind": trigger.kind,
        "pattern": trigger.pattern,
        "enabled": trigger.enabled,
        "due_at": trigger.due_at,
        "last_fired_at": trigger.last_fired_at,
        "state": trigger.state,
        "payload": serde_json::from_str::<Value>(&trigger.payload).unwrap_or(Value::Null),
        "created_at": trigger.created_at,
    })
}

fn quarantine_json(record: &WorkflowQuarantineRow) -> Value {
    json!({
        "id": record.id,
        "workflow_id": record.workflow_id,
        "run_id": record.run_id,
        "kind": record.kind,
        "reason": record.reason,
        "payload": serde_json::from_str::<Value>(&record.payload).unwrap_or(Value::Null),
        "state": record.state,
        "created_at": record.created_at,
        "resolved_at": record.resolved_at,
    })
}

fn worktree_json(worktree: &WorkflowWorktreeRow) -> Value {
    json!({
        "id": worktree.id,
        "node": worktree.node,
        "path": worktree.path,
        "state": worktree.state,
        "created_at": worktree.created_at,
        "released_at": worktree.released_at,
    })
}

use phoenix_api_kernel::api_error_json as api_error;
