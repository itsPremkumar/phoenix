use std::collections::HashSet;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_storage_surrealdb::{
    WorkflowPlanApprovalOutcome, WorkflowPlanRow, WorkflowQuarantineRow, WorkflowRow,
    WorkflowRunEventRow, WorkflowRunRow, WorkflowRunUpdate, WorkflowTriggerRow,
    WorkflowWorktreeRow, WORKFLOW_TRIGGER_PAGE_MAX,
};

use phoenix_api_kernel::{
    memory_owner_for_principal, require_permission, workflow_admission::dispatch_run, AppState,
    Principal,
};
use phoenix_core::PhoenixError;
use phoenix_security::identity::{Action, Resource, Role};

use crate::execution::workflow_approvals;

/// Maximum insert attempts, including the first, after a plan-version race.
const MAX_PLAN_CREATE_ATTEMPTS: usize = 3;

/// The workflow repository serves at most this many rows in one list read;
/// both list queries clamp their limit to it, so no caller can page past it.
const WORKFLOW_LIST_HARD_CAP: usize = 10_000;

/// The page size of the workflow list endpoint.
const WORKFLOW_LIST_PAGE: usize = 500;

/// Default number of workflow triggers returned by one API page.
const WORKFLOW_TRIGGER_PAGE_DEFAULT: usize = 200;

/// The next read window for a list that is filtered after it is read.
///
/// The repository has no owner predicate, so the host must read rows before
/// it can drop the ones the caller may not see; a fixed page would let other
/// accounts' rows crowd the caller's out. The window doubles while the store
/// keeps returning a full page. `None` means the last read was short (the end
/// of the store) or the repository's hard cap was reached, which is the
/// documented completeness bound.
fn next_list_window(current: usize, returned: usize) -> Option<usize> {
    if returned < current || current >= WORKFLOW_LIST_HARD_CAP {
        None
    } else {
        Some(current.saturating_mul(2).min(WORKFLOW_LIST_HARD_CAP))
    }
}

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
        .route(
            "/api/workflows/{workflow_id}/plans/{version}/approve",
            post(approve_plan),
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
pub struct WorkflowTriggersQuery {
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct DiffQuery {
    #[serde(default)]
    pub against: Option<i64>,
}

async fn load_workflow(state: &AppState, workflow_id: &str) -> Result<WorkflowRow, Response> {
    match state.workflows().get_workflow(workflow_id).await {
        Ok(Some(workflow)) => Ok(workflow),
        Ok(None) => Err(api_error(StatusCode::NOT_FOUND, "workflow not found")),
        Err(error) => Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.to_string(),
        )),
    }
}

async fn load_run(state: &AppState, run_id: &str) -> Result<WorkflowRunRow, Response> {
    match state.workflows().get_workflow_run(run_id).await {
        Ok(Some(run)) => Ok(run),
        Ok(None) => Err(api_error(StatusCode::NOT_FOUND, "run not found")),
        Err(error) => Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.to_string(),
        )),
    }
}

async fn load_run_events(
    state: &AppState,
    run_id: &str,
    limit: usize,
) -> Result<Vec<WorkflowRunEventRow>, Response> {
    state
        .workflows()
        .list_workflow_run_events(run_id, limit)
        .await
        .map_err(|error| api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()))
}

async fn run_update_refusal(state: &AppState, run_id: &str) -> Response {
    match state.workflows().get_workflow_run(run_id).await {
        Ok(Some(_)) => api_error(
            StatusCode::CONFLICT,
            "the run changed before the update could be applied",
        ),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

fn require_workflow_action(
    state: &AppState,
    principal: &Principal,
    action: Action,
) -> Result<(), Response> {
    require_permission(state, principal, Resource::Workflows, action)
}

fn require_workflow_operator(
    state: &AppState,
    principal: &Principal,
    action: Action,
) -> Result<(), Response> {
    require_workflow_action(state, principal, action)?;
    if principal.has_role(Role::Owner) || principal.has_role(Role::Admin) {
        Ok(())
    } else {
        Err(api_error(
            StatusCode::FORBIDDEN,
            "workflow quarantine is restricted to administrators",
        ))
    }
}

fn require_system_action(
    state: &AppState,
    principal: &Principal,
    action: Action,
) -> Result<(), Response> {
    require_permission(state, principal, Resource::System, action)
}

fn can_access_workflow(principal: &Principal, workflow: &WorkflowRow) -> bool {
    let privileged = principal.has_role(Role::Owner) || principal.has_role(Role::Admin);
    let owner_scope = memory_owner_for_principal(principal);
    workflow.owner_id.as_deref() == Some(owner_scope.as_str()) || privileged
}

/// The workflows `principal` may access, read in growing windows so another
/// account's rows cannot hide them behind one page. Complete while the store
/// holds at most [`WORKFLOW_LIST_HARD_CAP`] workflows; the repository offers
/// no cursor past that cap, so a larger store can still truncate.
async fn accessible_workflows(
    state: &AppState,
    principal: &Principal,
    wanted: usize,
) -> Result<Vec<WorkflowRow>, Response> {
    let wanted = wanted.clamp(1, WORKFLOW_LIST_HARD_CAP);
    let mut window = wanted;
    let mut accessible = loop {
        let rows = state
            .workflows()
            .list_workflows(window)
            .await
            .map_err(|error| api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()))?;
        let returned = rows.len();
        let accessible: Vec<WorkflowRow> = rows
            .into_iter()
            .filter(|workflow| can_access_workflow(principal, workflow))
            .collect();
        if accessible.len() >= wanted {
            break accessible;
        }
        let Some(next) = next_list_window(window, returned) else {
            break accessible;
        };
        window = next;
    };
    accessible.truncate(wanted);
    Ok(accessible)
}

async fn accessible_workflow_ids(
    state: &AppState,
    principal: &Principal,
) -> Result<HashSet<String>, Response> {
    // The id set is complete up to the repository's documented read cap.
    let workflows = accessible_workflows(state, principal, WORKFLOW_LIST_HARD_CAP).await?;
    Ok(workflows.into_iter().map(|workflow| workflow.id).collect())
}

async fn load_accessible_workflow(
    state: &AppState,
    principal: &Principal,
    workflow_id: &str,
) -> Result<WorkflowRow, Response> {
    let workflow = load_workflow(state, workflow_id).await?;
    if can_access_workflow(principal, &workflow) {
        Ok(workflow)
    } else {
        Err(api_error(StatusCode::NOT_FOUND, "workflow not found"))
    }
}

async fn load_accessible_run(
    state: &AppState,
    principal: &Principal,
    run_id: &str,
) -> Result<WorkflowRunRow, Response> {
    let run = load_run(state, run_id).await?;
    let workflow = load_workflow(state, &run.workflow_id).await?;
    if can_access_workflow(principal, &workflow) {
        Ok(run)
    } else {
        Err(api_error(StatusCode::NOT_FOUND, "run not found"))
    }
}

async fn load_accessible_trigger(
    state: &AppState,
    principal: &Principal,
    trigger_id: &str,
) -> Result<WorkflowTriggerRow, Response> {
    let trigger = match state.workflows().get_workflow_trigger(trigger_id).await {
        Ok(Some(trigger)) => trigger,
        Ok(None) => return Err(api_error(StatusCode::NOT_FOUND, "trigger not found")),
        Err(error) => {
            return Err(api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.to_string(),
            ));
        }
    };
    let workflow = load_workflow(state, &trigger.workflow_id).await?;
    if can_access_workflow(principal, &workflow) {
        Ok(trigger)
    } else {
        Err(api_error(StatusCode::NOT_FOUND, "trigger not found"))
    }
}

async fn list_workflows(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    match accessible_workflows(&state, &principal, WORKFLOW_LIST_PAGE).await {
        Ok(workflows) => json_list_response(&workflows, workflow_json),
        Err(response) => response,
    }
}

async fn create_workflow(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateWorkflow>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Create) {
        return response;
    }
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
        owner_id: Some(memory_owner_for_principal(&principal)),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    if let Err(error) = state.workflows().insert_workflow(&workflow).await {
        let status = if matches!(&error, PhoenixError::Conflict(_)) {
            StatusCode::CONFLICT
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        };
        return api_error(status, &error.to_string());
    }
    created_json_response(workflow_json(&workflow))
}

async fn get_workflow(
    State(state): State<AppState>,
    principal: Principal,
    Path(workflow_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    match load_accessible_workflow(&state, &principal, &workflow_id).await {
        Ok(workflow) => json_response(workflow_json(&workflow)),
        Err(response) => response,
    }
}

async fn delete_workflow(
    State(state): State<AppState>,
    principal: Principal,
    Path(workflow_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Delete) {
        return response;
    }
    if let Err(response) = load_accessible_workflow(&state, &principal, &workflow_id).await {
        return response;
    }
    match state.workflows().delete_workflow(&workflow_id).await {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "workflow not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_plans(
    State(state): State<AppState>,
    principal: Principal,
    Path(workflow_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    if let Err(response) = load_accessible_workflow(&state, &principal, &workflow_id).await {
        return response;
    }
    match state.workflows().list_workflow_plans(&workflow_id).await {
        Ok(plans) => json_list_response(&plans, plan_json),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn create_plan(
    State(state): State<AppState>,
    principal: Principal,
    Path(workflow_id): Path<String>,
    Json(body): Json<CreatePlan>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Write) {
        return response;
    }
    let workflow = match load_accessible_workflow(&state, &principal, &workflow_id).await {
        Ok(workflow) => workflow,
        Err(response) => return response,
    };
    if body.graph.is_none() {
        if let Err(error) = stored_json("workflow graph", &workflow.graph) {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, error);
        }
    }
    let mut conflict_message = None;
    for _ in 0..MAX_PLAN_CREATE_ATTEMPTS {
        let existing = match state.workflows().list_workflow_plans(&workflow.id).await {
            Ok(plans) => plans,
            Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        };
        let version = match existing.iter().map(|plan| plan.version).max() {
            Some(previous) => match previous.checked_add(1) {
                Some(version) => version,
                None => {
                    return api_error(
                        StatusCode::CONFLICT,
                        "the workflow plan version space is exhausted",
                    );
                }
            },
            None => 1,
        };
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
            author: Some(principal.id.to_string()),
            created_at: chrono::Utc::now().to_rfc3339(),
            approved_at: None,
        };
        match state.workflows().insert_workflow_plan(&plan).await {
            Ok(()) => return created_json_response(plan_json(&plan)),
            Err(PhoenixError::Conflict(message)) => conflict_message = Some(message),
            Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        }
    }
    match conflict_message {
        Some(message) => api_error(StatusCode::CONFLICT, &message),
        None => api_error(
            StatusCode::CONFLICT,
            "workflow plan creation did not complete; retry the request",
        ),
    }
}

async fn plan_diff(
    State(state): State<AppState>,
    principal: Principal,
    Path((workflow_id, version)): Path<(String, i64)>,
    Query(query): Query<DiffQuery>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    if let Err(response) = load_accessible_workflow(&state, &principal, &workflow_id).await {
        return response;
    }
    let plan = match state
        .workflows()
        .get_workflow_plan(&workflow_id, version)
        .await
    {
        Ok(Some(plan)) => plan,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "plan version not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let against_version = query
        .against
        .unwrap_or_else(|| version.saturating_sub(1).max(1));
    let other = match state
        .workflows()
        .get_workflow_plan(&workflow_id, against_version)
        .await
    {
        Ok(plan) => plan,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let other_graph = other
        .as_ref()
        .map(|plan| plan.graph.clone())
        .unwrap_or_else(|| "{}".into());
    let changed = other_graph != plan.graph;
    let graph = match serde_json::from_str::<Value>(&plan.graph) {
        Ok(graph) => graph,
        Err(error) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("stored workflow plan graph is invalid JSON: {error}"),
            );
        }
    };
    let previous = match serde_json::from_str::<Value>(&other_graph) {
        Ok(previous) => previous,
        Err(error) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("stored comparison plan graph is invalid JSON: {error}"),
            );
        }
    };
    Json(json!({
        "version": plan.version,
        "against": against_version,
        "changed": changed,
        "graph": graph,
        "previous": previous,
    }))
    .into_response()
}

/// Approve one draft plan version so a normal Start can resolve it.
///
/// Approval is a one-way transition: only a draft is approved, and a plan
/// that is already approved is refused instead of being re-stamped. Plans are
/// immutable versions, so an approval always refers to the exact graph the
/// admitted run pins.
async fn approve_plan(
    State(state): State<AppState>,
    principal: Principal,
    Path((workflow_id, version)): Path<(String, i64)>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Write) {
        return response;
    }
    if let Err(response) = load_accessible_workflow(&state, &principal, &workflow_id).await {
        return response;
    }
    let plan = match state
        .workflows()
        .get_workflow_plan(&workflow_id, version)
        .await
    {
        Ok(Some(plan)) => plan,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "plan version not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    if let Err(error) = plan_json(&plan) {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, error);
    }
    let approved_at = chrono::Utc::now().to_rfc3339();
    match state
        .workflows()
        .approve_workflow_plan(&workflow_id, version, &approved_at)
        .await
    {
        Ok(WorkflowPlanApprovalOutcome::Approved(plan)) => json_response(plan_json(&plan)),
        Ok(WorkflowPlanApprovalOutcome::NotFound) => {
            api_error(StatusCode::NOT_FOUND, "plan version not found")
        }
        Ok(WorkflowPlanApprovalOutcome::NotDraft { state: current }) => api_error(
            StatusCode::CONFLICT,
            format!("plan version {version} is `{current}`; only a draft can be approved"),
        ),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_runs(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<RunsQuery>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    let limit = query.limit.unwrap_or(200).clamp(1, 1000);
    let accessible_ids = if let Some(workflow_id) = query.workflow_id.as_deref() {
        if let Err(response) = load_accessible_workflow(&state, &principal, workflow_id).await {
            return response;
        }
        None
    } else {
        match accessible_workflow_ids(&state, &principal).await {
            Ok(ids) => Some(ids),
            Err(response) => return response,
        }
    };
    // The repository caps a run read before the host can drop runs whose
    // workflow the caller may not see, so one page can hold only other
    // accounts' runs. Grow the window while it keeps coming back full and
    // stop at the caller's page size, the end of the store, or the
    // repository's documented read cap.
    let mut window = limit;
    let mut accessible = loop {
        let runs = match state
            .workflows()
            .list_workflow_runs(query.workflow_id.as_deref(), window)
            .await
        {
            Ok(runs) => runs,
            Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        };
        let returned = runs.len();
        let accessible: Vec<WorkflowRunRow> = match accessible_ids.as_ref() {
            Some(ids) => runs
                .into_iter()
                .filter(|run| ids.contains(&run.workflow_id))
                .collect(),
            None => runs,
        };
        if accessible.len() >= limit {
            break accessible;
        }
        let Some(next) = next_list_window(window, returned) else {
            break accessible;
        };
        window = next;
    };
    accessible.truncate(limit);
    json_list_response(&accessible, run_json)
}

async fn start_run(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Execute) {
        return response;
    }
    let workflow_id = body
        .get("workflow_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let workflow = match load_accessible_workflow(&state, &principal, workflow_id).await {
        Ok(workflow) => workflow,
        Err(response) => return response,
    };
    let requested_version = body.get("plan_version").and_then(Value::as_i64);
    let project_id = body
        .get("project_id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    match phoenix_api_kernel::workflow_admission::admit_run(
        &state,
        &workflow.id,
        requested_version,
        project_id,
        "[]".into(),
    )
    .await
    {
        // admit_run dispatches the created run when an executor is wired.
        Ok(run) => created_json_response(run_json(&run)),
        Err(error) => workflow_error(error),
    }
}

async fn get_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => json_response(run_json(&run)),
        Err(response) => response,
    }
}

async fn step_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Execute) {
        return response;
    }
    let run = match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    if !can_step_run_state(&run.state) {
        return api_error(
            StatusCode::CONFLICT,
            format!("a run in state `{}` cannot accept a manual step", run.state),
        );
    }
    let node = body.get("node").and_then(Value::as_str).unwrap_or("");
    if node.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the node is required");
    }
    let result = body.get("result").cloned().unwrap_or(Value::Null);
    let mut results = match serde_json::from_str::<Value>(&run.results) {
        Ok(results) => results,
        Err(error) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("stored workflow results are invalid JSON: {error}"),
            );
        }
    };
    let Some(map) = results.as_object_mut() else {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "stored workflow results are not an object",
        );
    };
    map.insert(node.to_string(), result.clone());
    let updated = state
        .workflows()
        .update_workflow_run(WorkflowRunUpdate {
            id: &run.id,
            state: Some("running"),
            current_node: Some(node),
            results: Some(&results.to_string()),
            expected_updated_at: Some(run.revision()),
            ..Default::default()
        })
        .await;
    match updated {
        Ok(true) => {
            if let Err(error) = state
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
                .await
            {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("node result was saved but its event was not recorded: {error}"),
                );
            }
            // The posted result may unblock downstream nodes.
            dispatch_run(&state, &run.id);
            Json(json!({"id": run.id, "node": node, "state": "running"})).into_response()
        }
        Ok(false) => run_update_refusal(&state, &run.id).await,
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn resume_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Execute) {
        return response;
    }
    let run = match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    if let Some(conflict) = terminal_run_conflict(&run) {
        return conflict;
    }
    if !can_resume_run_state(&run.state) {
        return api_error(
            StatusCode::CONFLICT,
            format!(
                "only a suspended, waiting or paused run can resume; this run is {}",
                run.state
            ),
        );
    }
    apply_run_state(&state, run, "running", "run.resumed").await
}

async fn cancel_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Cancel) {
        return response;
    }
    if let Err(response) = load_accessible_run(&state, &principal, &run_id).await {
        return response;
    }
    // Stop any in-flight node work FIRST, then record the state — otherwise a
    // node completing between the two writes could resurrect the run.
    if let Some(executor) = state.workflow_executor.as_ref() {
        executor.cancel(&run_id);
    }
    set_run_state(&state, &run_id, "cancelled", "run.cancelled").await
}

async fn suspend_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Write) {
        return response;
    }
    if let Err(response) = load_accessible_run(&state, &principal, &run_id).await {
        return response;
    }
    if let Some(executor) = state.workflow_executor.as_ref() {
        executor.cancel(&run_id);
    }
    set_run_state(&state, &run_id, "suspended", "run.suspended").await
}

async fn signal_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Write) {
        return response;
    }
    let run = match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    if let Some(conflict) = terminal_run_conflict(&run) {
        return conflict;
    }
    let mut signals = match serde_json::from_str::<Vec<Value>>(&run.signals) {
        Ok(signals) => signals,
        Err(error) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("stored workflow signals are invalid JSON: {error}"),
            );
        }
    };
    signals.push(body.clone());
    let signal_count = signals.len();
    let signals = match serde_json::to_string(&signals) {
        Ok(signals) => signals,
        Err(error) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("workflow signals could not be encoded: {error}"),
            );
        }
    };
    let updated = state
        .workflows()
        .update_workflow_run(WorkflowRunUpdate {
            id: &run.id,
            signals: Some(&signals),
            expected_updated_at: Some(run.revision()),
            ..Default::default()
        })
        .await;
    match updated {
        Ok(true) => {
            if let Err(error) = state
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
                .await
            {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("signal was saved but its event was not recorded: {error}"),
                );
            }
            // A signal may satisfy a wait/signal-gated node.
            dispatch_run(&state, &run.id);
            Json(json!({"id": run.id, "signals": signal_count})).into_response()
        }
        Ok(false) => run_update_refusal(&state, &run.id).await,
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn sweep_waits(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    let run = match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    let events = match load_run_events(&state, &run.id, 1000).await {
        Ok(events) => events,
        Err(response) => return response,
    };
    let waits = events
        .iter()
        .filter(|event| event.kind == "node.waiting")
        .count();
    Json(json!({"id": run.id, "waits": waits, "swept": waits})).into_response()
}

async fn compensate_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Write) {
        return response;
    }
    let run = match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    let results = match serde_json::from_str::<Value>(&run.results) {
        Ok(results) => results,
        Err(error) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("stored workflow results are invalid JSON: {error}"),
            );
        }
    };
    let Some(result_map) = results.as_object() else {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "stored workflow results are not an object",
        );
    };
    let nodes = result_map.keys().cloned().collect::<Vec<_>>();
    if let Err(error) = state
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
        .await
    {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("compensation event was not recorded: {error}"),
        );
    }
    Json(json!({"id": run.id, "compensated": nodes.len(), "nodes": nodes})).into_response()
}

async fn recover_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Execute) {
        return response;
    }
    if let Err(response) = load_accessible_run(&state, &principal, &run_id).await {
        return response;
    }
    set_run_state(&state, &run_id, "running", "run.recovered").await
}

async fn replay_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    let run = match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    let events = match load_run_events(&state, &run.id, 1000).await {
        Ok(events) => events,
        Err(response) => return response,
    };
    let history = match events.iter().map(event_json).collect::<Result<Vec<_>, _>>() {
        Ok(history) => history,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    Json(json!({
        "id": run.id,
        "replayable": true,
        "events": events.len(),
        "history": history,
    }))
    .into_response()
}

async fn fork_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Execute) {
        return response;
    }
    let run = match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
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
    let response_body = match run_json(&fork) {
        Ok(value) => value,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    if let Err(error) = state.workflows().insert_workflow_run(&fork).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    let _ = body;
    // A fork is a fresh run of the same graph — it executes like one.
    dispatch_run(&state, &fork.id);
    (StatusCode::CREATED, Json(response_body)).into_response()
}

async fn patch_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Write) {
        return response;
    }
    let run = match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    if let Some(conflict) = terminal_run_conflict(&run) {
        return conflict;
    }
    let mut results = match serde_json::from_str::<Value>(&run.results) {
        Ok(results) => results,
        Err(error) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("stored workflow results are invalid JSON: {error}"),
            );
        }
    };
    let Some(map) = results.as_object_mut() else {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "stored workflow results are not an object",
        );
    };
    let Some(patch) = body.as_object() else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the workflow run patch must be a JSON object",
        );
    };
    for (key, value) in patch {
        map.insert(key.clone(), value.clone());
    }
    let updated = state
        .workflows()
        .update_workflow_run(WorkflowRunUpdate {
            id: &run.id,
            results: Some(&results.to_string()),
            expected_updated_at: Some(run.revision()),
            ..Default::default()
        })
        .await;
    match updated {
        Ok(true) => Json(json!({"id": run.id, "results": results})).into_response(),
        Ok(false) => run_update_refusal(&state, &run.id).await,
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn run_drift(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    let run = match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    let drift = match serde_json::from_str::<Value>(&run.drift) {
        Ok(drift) => drift,
        Err(error) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("stored workflow drift is invalid JSON: {error}"),
            );
        }
    };
    Json(json!({"id": run.id, "drift": drift})).into_response()
}

async fn run_report(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    let run = match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    let results = match serde_json::from_str::<Value>(&run.results) {
        Ok(results) => results,
        Err(error) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("stored workflow results are invalid JSON: {error}"),
            );
        }
    };
    if !results.is_object() {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "stored workflow results are not an object",
        );
    }
    let nodes = results.as_object().map_or(0, |map| map.len());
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

async fn run_history(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    let run = match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    let events = match load_run_events(&state, &run.id, 1000).await {
        Ok(events) => events,
        Err(response) => return response,
    };
    let event_values = match events.iter().map(event_json).collect::<Result<Vec<_>, _>>() {
        Ok(events) => events,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    Json(json!({
        "id": run.id,
        "created_at": run.created_at,
        "updated_at": run.updated_at,
        "started_at": run.started_at,
        "ended_at": run.ended_at,
        "events": event_values,
    }))
    .into_response()
}

async fn run_events(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    let run = match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    let events = match load_run_events(&state, &run.id, 10_000).await {
        Ok(events) => events,
        Err(response) => return response,
    };
    json_list_response(&events, event_json)
}

async fn run_events_durable(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    let run = match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    let events = match load_run_events(&state, &run.id, 5000).await {
        Ok(events) => events,
        Err(response) => return response,
    };
    let event_values = match events.iter().map(event_json).collect::<Result<Vec<_>, _>>() {
        Ok(events) => events,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    Json(json!({
        "id": run.id,
        "durable": true,
        "state": run.state,
        "events": event_values,
    }))
    .into_response()
}

async fn approve_node(
    State(state): State<AppState>,
    principal: Principal,
    Path((run_id, node_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Write) {
        return response;
    }
    if let Err(response) = load_accessible_run(&state, &principal, &run_id).await {
        return response;
    }
    let decision = match workflow_approvals::parse_decision(&body) {
        Ok(decision) => decision,
        Err(error) => return approval_error(error),
    };
    let expected_revision = match body.get("expected_revision") {
        None | Some(Value::Null) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "`expected_revision` is required and must identify the displayed waiting step",
            );
        }
        Some(value) => {
            let Some(revision) = value.as_i64() else {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "`expected_revision` must be an integer waiting-step revision",
                );
            };
            revision
        }
    };
    let note = body
        .get("note")
        .and_then(Value::as_str)
        .or_else(|| body.get("feedback").and_then(Value::as_str));
    let actor_id = principal.id.to_string();
    let workflows = state.workflows();
    match workflow_approvals::decide_approval(
        workflows.as_ref(),
        &run_id,
        &node_id,
        decision,
        expected_revision,
        &actor_id,
        principal.kind,
        note,
    )
    .await
    {
        Ok(outcome) => {
            if outcome.decision.approved() {
                dispatch_run(&state, &outcome.run_id);
            }
            Json(json!({
                "id": outcome.run_id,
                "node": outcome.node,
                "decision": outcome.decision.as_str(),
                "approved": outcome.decision.approved(),
                "awaiting_seq": outcome.awaiting_seq,
            }))
            .into_response()
        }
        Err(error) => approval_error(error),
    }
}

/// Map an approval failure to the route family's `{"error": ...}` contract:
/// unknown runs are 404, a decision that no longer applies is 409, a malformed
/// decision is 400, and everything else is a server failure.
fn approval_error(error: PhoenixError) -> Response {
    let status = match &error {
        PhoenixError::NotFound { .. } => StatusCode::NOT_FOUND,
        PhoenixError::Conflict(_) => StatusCode::CONFLICT,
        PhoenixError::Invalid(_) => StatusCode::BAD_REQUEST,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    api_error(status, error.to_string())
}

/// Map a run-admission failure to the same `{"error": ...}` contract: an
/// unknown workflow plan is 404, a workflow without a plan or a trigger that
/// can no longer admit is 409, and storage failures are 500.
fn workflow_error(error: PhoenixError) -> Response {
    let status = match &error {
        PhoenixError::NotFound { .. } => StatusCode::NOT_FOUND,
        PhoenixError::Conflict(_) => StatusCode::CONFLICT,
        PhoenixError::Invalid(_) => StatusCode::BAD_REQUEST,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    api_error(status, error.to_string())
}

async fn bind_project(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Write) {
        return response;
    }
    let run = match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    let project_id = body.get("project_id").and_then(Value::as_str).unwrap_or("");
    if project_id.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the project id is required");
    }
    if let Some(projects) = state.project_repository.as_ref() {
        match projects.get_project(project_id).await {
            Ok(Some(_)) => {}
            Ok(None) => return api_error(StatusCode::NOT_FOUND, "project not found"),
            Err(error) => {
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
            }
        }
    }
    // Previously this validated project_id and then wrote all-None fields,
    // so the binding never persisted despite returning success.
    match state
        .workflows()
        .bind_run_project(&run.id, project_id)
        .await
    {
        Ok(true) => Json(json!({"id": run.id, "project_id": project_id})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_worktrees(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    let run = match load_accessible_run(&state, &principal, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    let worktrees = match state.workflows().list_workflow_worktrees(&run.id).await {
        Ok(worktrees) => worktrees,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    Json(json!({"data": worktrees.iter().map(worktree_json).collect::<Vec<_>>()})).into_response()
}

async fn release_worktree(
    State(state): State<AppState>,
    principal: Principal,
    Path((run_id, node_id)): Path<(String, String)>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Write) {
        return response;
    }
    if let Err(response) = load_accessible_run(&state, &principal, &run_id).await {
        return response;
    }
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

async fn list_triggers(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<WorkflowTriggersQuery>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    let accessible_ids = match accessible_workflow_ids(&state, &principal).await {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    let mut workflow_ids = accessible_ids.into_iter().collect::<Vec<_>>();
    workflow_ids.sort_unstable();
    let limit = query
        .limit
        .unwrap_or(WORKFLOW_TRIGGER_PAGE_DEFAULT)
        .clamp(1, WORKFLOW_TRIGGER_PAGE_MAX);
    match state
        .workflows()
        .list_workflow_triggers_page(
            Some(workflow_ids.as_slice()),
            query.cursor.as_deref(),
            limit,
        )
        .await
    {
        Ok(page) => json_paginated_list_response(&page.triggers, page.next_cursor, trigger_json),
        Err(error) => workflow_trigger_page_error(error),
    }
}

async fn create_trigger(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Create) {
        return response;
    }
    let workflow_id = body
        .get("workflow_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    if workflow_id.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the workflow id is required");
    }
    if let Err(response) = load_accessible_workflow(&state, &principal, workflow_id).await {
        return response;
    }
    let pattern = body.get("pattern").and_then(Value::as_str).unwrap_or("");
    if pattern.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the pattern is required");
    }
    let due_at = match body.get("due_at").and_then(Value::as_str) {
        Some(due_at) if chrono::DateTime::parse_from_rfc3339(due_at).is_ok() => {
            Some(due_at.to_string())
        }
        Some(_) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "the due time must be an RFC 3339 timestamp",
            );
        }
        None => None,
    };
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
        due_at,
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
    created_json_response(trigger_json(&trigger))
}

fn trigger_is_due(due_at: Option<&str>, now: &str) -> Result<bool, chrono::ParseError> {
    match due_at {
        Some(due_at) => Ok(chrono::DateTime::parse_from_rfc3339(due_at)?
            <= chrono::DateTime::parse_from_rfc3339(now)?),
        None => Ok(true),
    }
}

async fn due_triggers(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<WorkflowTriggersQuery>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    let accessible_ids = match accessible_workflow_ids(&state, &principal).await {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    let mut workflow_ids = accessible_ids.iter().cloned().collect::<Vec<_>>();
    workflow_ids.sort_unstable();
    let limit = query
        .limit
        .unwrap_or(WORKFLOW_TRIGGER_PAGE_DEFAULT)
        .clamp(1, WORKFLOW_TRIGGER_PAGE_MAX);
    let page = match state
        .workflows()
        .list_workflow_triggers_page(
            Some(workflow_ids.as_slice()),
            query.cursor.as_deref(),
            limit,
        )
        .await
    {
        Ok(page) => page,
        Err(error) => return workflow_trigger_page_error(error),
    };
    let now = chrono::Utc::now().to_rfc3339();
    let mut due = Vec::new();
    for trigger in &page.triggers {
        if !accessible_ids.contains(&trigger.workflow_id) {
            continue;
        }
        if !trigger.enabled || trigger.state != "armed" {
            continue;
        }
        let is_due = match trigger_is_due(trigger.due_at.as_deref(), &now) {
            Ok(is_due) => is_due,
            Err(error) => {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("stored workflow trigger due_at is invalid: {error}"),
                );
            }
        };
        if is_due {
            due.push(trigger);
        }
    }
    json_paginated_list_response(&due, page.next_cursor, |trigger| trigger_json(*trigger))
}

async fn get_trigger(
    State(state): State<AppState>,
    principal: Principal,
    Path(trigger_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    match load_accessible_trigger(&state, &principal, &trigger_id).await {
        Ok(trigger) => json_response(trigger_json(&trigger)),
        Err(response) => response,
    }
}

async fn delete_trigger(
    State(state): State<AppState>,
    principal: Principal,
    Path(trigger_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Delete) {
        return response;
    }
    if let Err(response) = load_accessible_trigger(&state, &principal, &trigger_id).await {
        return response;
    }
    match state.workflows().delete_workflow_trigger(&trigger_id).await {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "trigger not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn arm_trigger(
    State(state): State<AppState>,
    principal: Principal,
    Path(trigger_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Write) {
        return response;
    }
    if let Err(response) = load_accessible_trigger(&state, &principal, &trigger_id).await {
        return response;
    }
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

async fn disarm_trigger(
    State(state): State<AppState>,
    principal: Principal,
    Path(trigger_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Write) {
        return response;
    }
    if let Err(response) = load_accessible_trigger(&state, &principal, &trigger_id).await {
        return response;
    }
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

async fn fire_trigger(
    State(state): State<AppState>,
    principal: Principal,
    Path(trigger_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Execute) {
        return response;
    }
    let trigger = match load_accessible_trigger(&state, &principal, &trigger_id).await {
        Ok(trigger) => trigger,
        Err(response) => return response,
    };
    // The atomic admission below re-checks this inside its transaction; the
    // early check only keeps the common refusal from doing that work.
    if !trigger.enabled {
        return api_error(StatusCode::CONFLICT, "the trigger is disabled");
    }
    match phoenix_api_kernel::workflow_admission::admit_trigger_run(&state, &trigger).await {
        // admit_trigger_run dispatches the admitted occurrence.
        Ok(run) => match run_json(&run) {
            Ok(run) => Json(json!({"trigger": trigger_id, "run": run})).into_response(),
            Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
        },
        Err(error) => workflow_error(error),
    }
}

async fn list_quarantine(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = require_workflow_operator(&state, &principal, Action::Read) {
        return response;
    }
    match state.workflows().list_workflow_quarantine(500).await {
        Ok(records) => json_list_response(&records, quarantine_json),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn get_quarantine(
    State(state): State<AppState>,
    principal: Principal,
    Path(record_id): Path<String>,
) -> Response {
    if let Err(response) = require_workflow_operator(&state, &principal, Action::Read) {
        return response;
    }
    match state.workflows().get_workflow_quarantine(&record_id).await {
        Ok(Some(record)) => json_response(quarantine_json(&record)),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "quarantine record not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn discard_quarantine(
    State(state): State<AppState>,
    principal: Principal,
    Path(record_id): Path<String>,
) -> Response {
    resolve_quarantine(&state, &principal, &record_id, "discarded").await
}

async fn replay_quarantine(
    State(state): State<AppState>,
    principal: Principal,
    Path(record_id): Path<String>,
) -> Response {
    resolve_quarantine(&state, &principal, &record_id, "replayed").await
}

/// Resolve one quarantine record exactly once and answer the state the store
/// holds afterwards.
///
/// An already-resolved record is refused instead of being flipped: replaying a
/// discarded record (or discarding a replayed one) would rewrite the
/// reconciliation evidence. The repository applies the resolution only while
/// the stored state and payload still match the open record this call read.
async fn resolve_quarantine(
    state: &AppState,
    principal: &Principal,
    record_id: &str,
    target: &str,
) -> Response {
    if let Err(response) = require_workflow_operator(state, principal, Action::Write) {
        return response;
    }
    let record = match state.workflows().get_workflow_quarantine(record_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "quarantine record not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    if record.state != "open" {
        return api_error(
            StatusCode::CONFLICT,
            format!(
                "quarantine record is already `{}` and cannot be resolved as `{target}`",
                record.state
            ),
        );
    }
    if let Err(error) = quarantine_json(&record) {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, error);
    }
    match state
        .workflows()
        .resolve_workflow_quarantine(record_id, target)
        .await
    {
        Ok(true) => match state.workflows().get_workflow_quarantine(record_id).await {
            Ok(Some(resolved)) => match quarantine_json(&resolved) {
                Ok(record) => Json(json!({
                    "id": resolved.id,
                    "state": resolved.state,
                    "record": record,
                }))
                .into_response(),
                Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
            },
            Ok(None) => api_error(StatusCode::NOT_FOUND, "quarantine record not found"),
            Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        },
        Ok(false) => match state.workflows().get_workflow_quarantine(record_id).await {
            Ok(Some(resolved)) => api_error(
                StatusCode::CONFLICT,
                format!(
                    "quarantine record was resolved concurrently as `{}`",
                    resolved.state
                ),
            ),
            Ok(None) => api_error(StatusCode::NOT_FOUND, "quarantine record not found"),
            Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        },
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn system_durability(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = require_system_action(&state, &principal, Action::Read) {
        return response;
    }
    let runs = match state.workflows().list_workflow_runs(None, 1000).await {
        Ok(runs) => runs,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let running = runs
        .iter()
        .filter(|run| matches!(run.state.as_str(), "running" | "waiting" | "suspended"))
        .count();
    // Read the engine from the live configuration instead of asserting it.
    let engine = match serde_json::to_value(state.config.database.engine) {
        Ok(engine) => engine,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    // Phoenix has no in-process journal: durability belongs to the external
    // store, and this read-only route runs no barrier, so it reports what it
    // actually observed (the store answers a health probe) instead of
    // claiming a durability it did not measure.
    let store_reachable = match state.store.health_check().await {
        Ok(()) => json!(true),
        Err(error) => json!({ "reachable": false, "error": error.to_string() }),
    };
    Json(json!({
        "engine": engine,
        "durable": Value::Null,
        "durability_reported": false,
        "store_reachable": store_reachable,
        "runs": runs.len(),
        "in_flight": running,
    }))
    .into_response()
}

async fn system_executors(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = require_system_action(&state, &principal, Action::Read) {
        return response;
    }
    let workflows = match state.workflows().list_workflows(1000).await {
        Ok(workflows) => workflows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let mut executors: Vec<String> = workflows.iter().map(|w| w.executor.clone()).collect();
    executors.sort();
    executors.dedup();
    Json(json!({"data": executors, "count": executors.len()})).into_response()
}

async fn system_registries(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = require_system_action(&state, &principal, Action::Read) {
        return response;
    }
    let workflows = match state.workflows().list_workflows(1000).await {
        Ok(workflows) => workflows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let trigger_count = match count_workflow_triggers(&state).await {
        Ok(count) => count,
        Err(response) => return response,
    };
    let runs = match state.workflows().list_workflow_runs(None, 1000).await {
        Ok(runs) => runs,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    Json(json!({
        "workflows": workflows.len(),
        "triggers": trigger_count,
        "runs": runs.len(),
        // The repository serves at most this many rows per list call.
        "runs_limit": 1000,
    }))
    .into_response()
}

async fn count_workflow_triggers(state: &AppState) -> Result<usize, Response> {
    let mut count = 0usize;
    let mut cursor: Option<String> = None;
    loop {
        let page = state
            .workflows()
            .list_workflow_triggers_page(None, cursor.as_deref(), WORKFLOW_TRIGGER_PAGE_MAX)
            .await
            .map_err(|error| api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()))?;
        count = count.checked_add(page.triggers.len()).ok_or_else(|| {
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "workflow trigger count exceeded the supported range",
            )
        })?;
        let Some(next_cursor) = page.next_cursor else {
            return Ok(count);
        };
        if cursor.as_deref() == Some(next_cursor.as_str()) {
            return Err(api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "workflow trigger pagination returned a repeated cursor",
            ));
        }
        cursor = Some(next_cursor);
    }
}

async fn dynamic_execute(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Create) {
        return response;
    }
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
        owner_id: Some(memory_owner_for_principal(&principal)),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    if let Err(error) = state.workflows().insert_workflow(&workflow).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    created_json_response(workflow_json(&workflow))
}

async fn dynamic_perceive(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    let workflows = match state.workflows().list_workflows(10_000).await {
        Ok(workflows) => workflows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let observed = workflows
        .iter()
        .filter(|workflow| can_access_workflow(&principal, workflow))
        .count();
    Json(json!({
        "observed": observed,
        "proposal": body.get("graph").cloned().unwrap_or(Value::Null),
    }))
    .into_response()
}

async fn hydrate(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    let workflow_id = body
        .get("workflow_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let workflow = match load_accessible_workflow(&state, &principal, workflow_id).await {
        Ok(workflow) => workflow,
        Err(response) => return response,
    };
    let plans = match state.workflows().list_workflow_plans(&workflow.id).await {
        Ok(plans) => plans,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let runs = match state
        .workflows()
        .list_workflow_runs(Some(&workflow.id), 100)
        .await
    {
        Ok(runs) => runs,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    Json(json!({
        "id": workflow.id,
        "plans": plans.len(),
        "runs": runs.len(),
        "hydrated": true,
    }))
    .into_response()
}

async fn simulate(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    let workflow_id = body
        .get("workflow_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let workflow = match load_accessible_workflow(&state, &principal, workflow_id).await {
        Ok(workflow) => workflow,
        Err(response) => return response,
    };
    let graph = match serde_json::from_str::<Value>(&workflow.graph) {
        Ok(graph) => graph,
        Err(error) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("stored workflow graph is invalid JSON: {error}"),
            );
        }
    };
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

async fn turns(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_workflow_action(&state, &principal, Action::Read) {
        return response;
    }
    let run_id = body.get("run_id").and_then(Value::as_str).unwrap_or("");
    let run = match load_accessible_run(&state, &principal, run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    let events = match load_run_events(&state, &run.id, 1000).await {
        Ok(events) => events,
        Err(response) => return response,
    };
    Json(json!({
        "id": run.id,
        "turns": events.iter().filter(|event| event.kind == "node.completed").count(),
    }))
    .into_response()
}

/// A run in one of these states is finished: nothing may advance it, restart
/// it or rewrite its recorded results. The only way forward is a fork.
fn is_terminal_run_state(state: &str) -> bool {
    matches!(state, "completed" | "failed" | "cancelled")
}

/// Manual step results can update an active run, but cannot replace an
/// approval decision or revive a parked or terminal run.
fn can_step_run_state(state: &str) -> bool {
    matches!(state, "created" | "running")
}

/// Only a parked run resumes. A created run has not started, a running run is
/// already going, and a terminal run is immutable, so none of those resume.
fn can_resume_run_state(state: &str) -> bool {
    matches!(state, "suspended" | "waiting" | "paused")
}

/// The 409 answer for a finished run, or `None` while it can still change.
fn terminal_run_conflict(run: &WorkflowRunRow) -> Option<Response> {
    is_terminal_run_state(&run.state).then(|| {
        api_error(
            StatusCode::CONFLICT,
            format!("the run is {} and can no longer change", run.state),
        )
    })
}

async fn set_run_state(
    state: &AppState,
    run_id: &str,
    new_state: &str,
    event_kind: &str,
) -> Response {
    let run = match load_run(state, run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    if let Some(conflict) = terminal_run_conflict(&run) {
        return conflict;
    }
    apply_run_state(state, run, new_state, event_kind).await
}

async fn apply_run_state(
    state: &AppState,
    run: WorkflowRunRow,
    new_state: &str,
    event_kind: &str,
) -> Response {
    let updated = state
        .workflows()
        .update_workflow_run(WorkflowRunUpdate {
            id: &run.id,
            state: Some(new_state),
            expected_updated_at: Some(run.revision()),
            ..Default::default()
        })
        .await;
    match updated {
        Ok(true) => {
            if let Err(error) = state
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
                .await
            {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("run state was updated but its event was not recorded: {error}"),
                );
            }
            // A run set back to "running" (resume/recover) may now be able to
            // make progress on its own.
            if new_state == "running" {
                dispatch_run(state, &run.id);
            }
            Json(json!({"id": run.id, "state": new_state})).into_response()
        }
        Ok(false) => match state.workflows().get_workflow_run(&run.id).await {
            Ok(Some(_)) => api_error(
                StatusCode::CONFLICT,
                "the run changed before the state transition could be applied",
            ),
            Ok(None) => api_error(StatusCode::NOT_FOUND, "run not found"),
            Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        },
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

fn workflow_json(workflow: &WorkflowRow) -> Result<Value, String> {
    let graph = stored_json("workflow graph", &workflow.graph)?;
    Ok(json!({
        "id": workflow.id,
        "name": workflow.name,
        "description": workflow.description,
        "graph": graph,
        "executor": workflow.executor,
        "state": workflow.state,
        "owner_id": workflow.owner_id,
        "created_at": workflow.created_at,
        "updated_at": workflow.updated_at,
    }))
}

fn plan_json(plan: &WorkflowPlanRow) -> Result<Value, String> {
    let graph = stored_json("workflow plan graph", &plan.graph)?;
    let criteria = stored_json("workflow plan criteria", &plan.criteria)?;
    Ok(json!({
        "id": plan.id,
        "workflow_id": plan.workflow_id,
        "version": plan.version,
        "graph": graph,
        "criteria": criteria,
        "state": plan.state,
        "author": plan.author,
        "created_at": plan.created_at,
        "approved_at": plan.approved_at,
    }))
}

fn stored_json(field: &str, value: &str) -> Result<Value, String> {
    serde_json::from_str(value)
        .map_err(|error| format!("stored workflow {field} is invalid JSON: {error}"))
}

fn run_json(run: &WorkflowRunRow) -> Result<Value, String> {
    let results = stored_json("run results", &run.results)?;
    let signals = stored_json("run signals", &run.signals)?;
    let drift = stored_json("run drift", &run.drift)?;
    Ok(json!({
        "id": run.id,
        "workflow_id": run.workflow_id,
        "plan_version": run.plan_version,
        "project_id": run.project_id,
        "state": run.state,
        "current_node": run.current_node,
        "results": results,
        "signals": signals,
        "drift": drift,
        "error": run.error,
        "created_at": run.created_at,
        "updated_at": run.updated_at,
        "started_at": run.started_at,
        "ended_at": run.ended_at,
    }))
}

fn json_response(value: Result<Value, String>) -> Response {
    match value {
        Ok(value) => Json(value).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

fn json_list_response<T>(rows: &[T], serialize: impl Fn(&T) -> Result<Value, String>) -> Response {
    match rows.iter().map(serialize).collect::<Result<Vec<_>, _>>() {
        Ok(data) => Json(json!({"data": data})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

fn json_paginated_list_response<T>(
    rows: &[T],
    next_cursor: Option<String>,
    serialize: impl Fn(&T) -> Result<Value, String>,
) -> Response {
    match rows.iter().map(serialize).collect::<Result<Vec<_>, _>>() {
        Ok(data) => Json(json!({"data": data, "next_cursor": next_cursor})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

fn workflow_trigger_page_error(error: PhoenixError) -> Response {
    let status = match &error {
        PhoenixError::Invalid(_) => StatusCode::BAD_REQUEST,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    api_error(status, error.to_string())
}

fn created_json_response(value: Result<Value, String>) -> Response {
    match value {
        Ok(value) => (StatusCode::CREATED, Json(value)).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

fn event_json(event: &WorkflowRunEventRow) -> Result<Value, String> {
    let payload = stored_json("workflow run event payload", &event.payload)?;
    Ok(json!({
        "id": event.id,
        "seq": event.seq,
        "kind": event.kind,
        "node": event.node,
        "message": event.message,
        "payload": payload,
        "created_at": event.created_at,
    }))
}

fn trigger_json(trigger: &WorkflowTriggerRow) -> Result<Value, String> {
    let payload = stored_json("workflow trigger payload", &trigger.payload)?;
    Ok(json!({
        "id": trigger.id,
        "workflow_id": trigger.workflow_id,
        "kind": trigger.kind,
        "pattern": trigger.pattern,
        "enabled": trigger.enabled,
        "due_at": trigger.due_at,
        "last_fired_at": trigger.last_fired_at,
        "state": trigger.state,
        "payload": payload,
        "created_at": trigger.created_at,
    }))
}

fn quarantine_json(record: &WorkflowQuarantineRow) -> Result<Value, String> {
    let payload = stored_json("workflow quarantine payload", &record.payload)?;
    Ok(json!({
        "id": record.id,
        "workflow_id": record.workflow_id,
        "run_id": record.run_id,
        "kind": record.kind,
        "reason": record.reason,
        "payload": payload,
        "state": record.state,
        "created_at": record.created_at,
        "resolved_at": record.resolved_at,
    }))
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

#[cfg(test)]
mod tests {
    use super::{
        can_access_workflow, can_resume_run_state, can_step_run_state, is_terminal_run_state,
        memory_owner_for_principal, next_list_window, trigger_is_due, WORKFLOW_LIST_HARD_CAP,
    };
    use phoenix_security::identity::{Principal, Role, UserId};
    use phoenix_storage_surrealdb::WorkflowRow;

    fn workflow(owner_id: Option<String>) -> WorkflowRow {
        WorkflowRow {
            id: "workflow-1".into(),
            name: "test workflow".into(),
            description: None,
            graph: "{}".into(),
            executor: "default".into(),
            state: "draft".into(),
            owner_id,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
        }
    }

    #[test]
    fn workflow_approvals_are_scoped_to_the_owner_or_an_admin() {
        let owner = Principal::user(
            UserId::new(),
            "owner@example.invalid",
            [Role::Operator].into(),
        );
        let other = Principal::user(
            UserId::new(),
            "other@example.invalid",
            [Role::Operator].into(),
        );
        let admin = Principal::user(UserId::new(), "admin@example.invalid", [Role::Admin].into());
        let owned = workflow(Some(memory_owner_for_principal(&owner)));
        let legacy_unowned = workflow(None);

        assert!(can_access_workflow(&owner, &owned));
        assert!(!can_access_workflow(&other, &owned));
        assert!(can_access_workflow(&admin, &owned));
        assert!(!can_access_workflow(&other, &legacy_unowned));
        assert!(can_access_workflow(&admin, &legacy_unowned));
    }

    #[test]
    fn a_terminal_run_is_immutable() {
        for state in ["completed", "failed", "cancelled"] {
            assert!(is_terminal_run_state(state), "{state} is terminal");
            assert!(!can_resume_run_state(state), "{state} must never resume");
        }
        for state in ["created", "running", "waiting", "suspended"] {
            assert!(!is_terminal_run_state(state), "{state} is not terminal");
        }
        assert!(!can_step_run_state("completed"));
        assert!(!can_step_run_state("failed"));
        assert!(!can_step_run_state("cancelled"));
    }

    #[test]
    fn manual_steps_cannot_bypass_a_waiting_approval_or_resume_a_parked_run() {
        assert!(can_step_run_state("created"));
        assert!(can_step_run_state("running"));
        assert!(!can_step_run_state("awaiting_approval"));
        assert!(!can_step_run_state("waiting"));
        assert!(!can_step_run_state("suspended"));
    }

    #[test]
    fn only_a_parked_run_resumes() {
        for state in ["suspended", "waiting", "paused"] {
            assert!(can_resume_run_state(state), "{state} can resume");
        }
        for state in ["created", "running"] {
            assert!(!can_resume_run_state(state), "{state} cannot resume");
        }
    }

    #[test]
    fn trigger_due_times_compare_instants_across_time_zones() {
        let now = "2026-01-01T12:30:00Z";
        assert!(
            trigger_is_due(Some("2026-01-01T13:00:00+01:00"), now).is_ok_and(|is_due| is_due),
            "12:00Z is due before 12:30Z even though its local hour is 13"
        );
        assert!(
            trigger_is_due(Some("2026-01-01T14:00:00+01:00"), now).is_ok_and(|is_due| !is_due),
            "13:00Z is not due at 12:30Z"
        );
        assert!(trigger_is_due(None, now).is_ok_and(|is_due| is_due));
        assert!(trigger_is_due(Some("not a timestamp"), now).is_err());
    }

    /// The owner filter runs after the read, so a fixed page can be entirely
    /// other accounts' rows. The window must keep growing while reads stay
    /// full, and stop exactly at a short read or the repository's cap.
    #[test]
    fn an_owner_filtered_list_window_grows_to_the_store_end_or_the_read_cap() {
        assert_eq!(
            next_list_window(500, 500),
            Some(1_000),
            "a full page doubles"
        );
        assert_eq!(next_list_window(1_000, 1_000), Some(2_000));
        assert_eq!(
            next_list_window(1_000, 999),
            None,
            "a short page is the end of the store"
        );
        assert_eq!(next_list_window(5_000, 5_000), Some(10_000));
        assert_eq!(
            next_list_window(WORKFLOW_LIST_HARD_CAP, WORKFLOW_LIST_HARD_CAP),
            None,
            "the repository read cap stops the loop instead of pretending to page past it"
        );
    }
}
