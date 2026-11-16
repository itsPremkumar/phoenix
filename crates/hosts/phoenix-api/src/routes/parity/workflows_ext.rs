use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::{WorkflowRepository, WorkflowRunRow};

use super::{
    conflict, created, journal, ledger_for, map_error, new_id, not_found, record_json,
    required_str, unavailable,
};
use crate::AppState;

const REPLAN: &str = "workflow_replan_request";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/workflows/{workflow_id}/runs", post(start_run))
        .route("/api/workflows/runs/{run_id}/replan", post(replan_run))
}

fn repository(state: &AppState) -> Result<std::sync::Arc<dyn WorkflowRepository>, Response> {
    state.workflow_repository.clone().ok_or_else(|| {
        unavailable("the workflow repository is not configured for this installation")
    })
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
        project_id: body
            .get("project_id")
            .and_then(Value::as_str)
            .map(str::to_owned),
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
        return conflict(format!(
            "run `{run_id}` is `{}` and cannot be replanned",
            run.state
        ));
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
    match ledger
        .put(REPLAN, &request_id, "requested", record, Some(0))
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                REPLAN,
                &request_id,
                "replan_requested",
                json!({"run_id": record.body["run_id"]}),
            )
            .await;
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
