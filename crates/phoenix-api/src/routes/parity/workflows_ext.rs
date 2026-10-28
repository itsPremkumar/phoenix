//! Workflow authoring: plan versions, runs and triggers.
//!
//! Phoenix's workflow runtime is extensive. What it lacked was the authoring surface the
//! frontend uses: adding a plan version to a workflow, starting a run from that plan,
//! requesting a replan, and managing triggers.
//!
//! Storage is deliberate, not convenient:
//!
//! * **plans and runs go into the runtime's own tables** through
//!   [`WorkflowRepository`]. A plan added here is the same plan the runtime executes, and
//!   a run created here is a real `created` run row, not a parallel request record.
//! * triggers live in the capability ledger, because the runtime's trigger table has its
//!   own activation protocol; the ledger record is the authoring intent, and the response
//!   says so with `armed: false`.
//! * a replan is recorded as a durable request against a run that must exist. The
//!   runtime's `update_workflow_run` mutates execution state, and a route that impersonated
//!   that transition without the runtime's validation would corrupt a live run.
//!
//! `POST /api/workflows` is intentionally absent: the runtime already serves it.

use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_identity::Principal;
use phoenix_storage::{WorkflowPlanRow, WorkflowRepository, WorkflowRunRow};

use super::{
    bad, conflict, created, journal, ledger_for, map_error, new_id, not_found, ok, record_json,
    required_str, unavailable,
};
use crate::AppState;

const REPLAN: &str = "workflow_replan_request";
const TRIGGER: &str = "workflow_trigger";

/// The workflow authoring routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/workflows/{workflow_id}/plans", post(add_plan))
        .route("/api/workflows/{workflow_id}/runs", post(start_run))
        .route("/api/workflows/runs/{run_id}/replan", post(replan_run))
        .route("/api/workflows/triggers", post(create_trigger))
        .route("/api/workflows/triggers/{trigger_id}", delete(delete_trigger))
}

fn repository(state: &AppState) -> Result<std::sync::Arc<dyn WorkflowRepository>, Response> {
    state
        .workflow_repository
        .clone()
        .ok_or_else(|| unavailable("the workflow repository is not configured for this installation"))
}

async fn add_plan(
    State(state): State<AppState>,
    principal: Principal,
    Path(workflow_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    if let Err(error) = repository.get_workflow(&workflow_id).await {
        return map_error(error);
    }
    match repository.get_workflow(&workflow_id).await {
        Ok(Some(_)) => {}
        Ok(None) => return not_found(format!("workflow `{workflow_id}`")),
        Err(error) => return map_error(error),
    }
    let steps = match body.get("steps").and_then(Value::as_array) {
        Some(steps) if !steps.is_empty() => steps.clone(),
        _ => return bad("`steps` must be a non-empty array"),
    };
    let existing = match repository.list_workflow_plans(&workflow_id).await {
        Ok(plans) => plans,
        Err(error) => return map_error(error),
    };
    let version = existing.iter().map(|plan| plan.version).max().unwrap_or(0) + 1;
    let plan = WorkflowPlanRow {
        id: format!("{workflow_id}:v{version}"),
        workflow_id: workflow_id.clone(),
        version,
        graph: serde_json::to_string(&json!({"steps": steps})).unwrap_or_else(|_| "{}".into()),
        criteria: body
            .get("criteria")
            .map(|criteria| serde_json::to_string(criteria).unwrap_or_else(|_| "[]".into()))
            .unwrap_or_else(|| "[]".into()),
        state: "draft".into(),
        author: Some(super::owner(&principal)),
        created_at: crate::routes::iso_now(),
        approved_at: None,
    };
    match repository.insert_workflow_plan(&plan).await {
        Ok(()) => created(json!({
            "workflow_id": workflow_id,
            "version": version,
            "state": "draft",
            "note": "plan versions start as draft; approval is a runtime transition",
        })),
        Err(error) => map_error(error),
    }
}

async fn start_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(workflow_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let _ = principal;
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    match repository.get_workflow(&workflow_id).await {
        Ok(Some(_)) => {}
        Ok(None) => return not_found(format!("workflow `{workflow_id}`")),
        Err(error) => return map_error(error),
    }
    let version = match body.get("plan_version").and_then(Value::as_i64) {
        Some(version) => version,
        None => {
            let plans = match repository.list_workflow_plans(&workflow_id).await {
                Ok(plans) => plans,
                Err(error) => return map_error(error),
            };
            match plans.iter().map(|plan| plan.version).max() {
                Some(version) => version,
                None => return conflict("the workflow has no plan; add a plan version first"),
            }
        }
    };
    match repository.get_workflow_plan(&workflow_id, version).await {
        Ok(Some(_)) => {}
        Ok(None) => return not_found(format!("plan v{version} of workflow `{workflow_id}`")),
        Err(error) => return map_error(error),
    }
    let run_id = body
        .get("run_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| new_id("wrun"));
    let now = crate::routes::iso_now();
    let run = WorkflowRunRow {
        id: run_id.clone(),
        workflow_id: workflow_id.clone(),
        plan_version: version,
        project_id: body.get("project_id").and_then(Value::as_str).map(str::to_owned),
        state: "created".into(),
        current_node: None,
        results: "{}".into(),
        signals: "[]".into(),
        events: "[]".into(),
        drift: "{}".into(),
        error: None,
        created_at: now.clone(),
        updated_at: Some(now),
        started_at: None,
        ended_at: None,
    };
    match repository.insert_workflow_run(&run).await {
        Ok(()) => created(json!({
            "run_id": run_id,
            "workflow_id": workflow_id,
            "plan_version": version,
            "state": "created",
            "detail": "the run exists in the runtime's own run table; the runtime advances it",
        })),
        Err(error) => map_error(error),
    }
}

async fn replan_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let reason = match required_str(&body, "reason") {
        Ok(reason) => reason,
        Err(response) => return response,
    };
    let run = match repository.get_workflow_run(&run_id).await {
        Ok(Some(run)) => run,
        Ok(None) => return not_found(format!("workflow run `{run_id}`")),
        Err(error) => return map_error(error),
    };
    if matches!(run.state.as_str(), "completed" | "cancelled" | "failed") {
        return conflict(format!("run `{run_id}` is `{}` and cannot be replanned", run.state));
    }
    let request_id = new_id("replan");
    let record = json!({
        "run_id": run_id,
        "workflow_id": run.workflow_id,
        "plan_version": run.plan_version,
        "reason": reason,
        "steps": body.get("steps").cloned().unwrap_or(Value::Null),
        "requested_at": crate::routes::iso_now(),
    });
    match ledger.put(REPLAN, &request_id, "requested", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, REPLAN, &request_id, "replan_requested",
                json!({"run_id": record.body["run_id"]})).await;
            (
                axum::http::StatusCode::ACCEPTED,
                Json(json!({
                    "request_id": request_id,
                    "run_id": run_id,
                    "state": "requested",
                    "detail": "the replan is durable; the runtime applies it to the live run",
                    "record": record_json(&record),
                })),
            )
                .into_response()
        }
        Err(error) => map_error(error),
    }
}

async fn create_trigger(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let workflow_id = match required_str(&body, "workflow_id") {
        Ok(workflow_id) => workflow_id,
        Err(response) => return response,
    };
    match repository.get_workflow(&workflow_id).await {
        Ok(Some(_)) => {}
        Ok(None) => return not_found(format!("workflow `{workflow_id}`")),
        Err(error) => return map_error(error),
    }
    let kind = body.get("kind").and_then(Value::as_str).unwrap_or("manual").to_owned();
    if !matches!(kind.as_str(), "manual" | "schedule" | "event") {
        return bad("`kind` must be manual, schedule or event");
    }
    if kind == "schedule" && body.get("schedule").and_then(Value::as_str).is_none() {
        return bad("`schedule` is required for a schedule trigger");
    }
    let id = new_id("trigger");
    let record = json!({
        "trigger_id": id,
        "workflow_id": workflow_id,
        "kind": kind,
        "schedule": body.get("schedule").cloned().unwrap_or(Value::Null),
        "event": body.get("event").cloned().unwrap_or(Value::Null),
        "armed": false,
        "created_at": crate::routes::iso_now(),
    });
    match ledger.put(TRIGGER, &id, "created", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, TRIGGER, &id, "trigger_created", json!({"kind": kind})).await;
            created(json!({
                "trigger": record_json(&record),
                "armed": false,
                "detail": "the trigger definition is recorded; arming is the runtime's trigger protocol",
            }))
        }
        Err(error) => map_error(error),
    }
}

async fn delete_trigger(
    State(state): State<AppState>,
    principal: Principal,
    Path(trigger_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.delete(TRIGGER, &trigger_id).await {
        Ok(true) => {
            let _ = journal(&ledger, TRIGGER, &trigger_id, "trigger_deleted", json!({})).await;
            ok(json!({"trigger_id": trigger_id, "deleted": true}))
        }
        Ok(false) => not_found(format!("trigger `{trigger_id}`")),
        Err(error) => map_error(error),
    }
}