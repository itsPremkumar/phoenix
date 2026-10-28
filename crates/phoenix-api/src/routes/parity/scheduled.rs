//! `/api/scheduled-tasks`: the frontend's scheduled-task surface.
//!
//! Phoenix already served `/api/scheduled-jobs` over the durable
//! [`ScheduledJobRepository`]. The shared frontend calls `/api/scheduled-tasks`
//! instead, so this module is a *compatibility surface over the same repository* -
//! not a second scheduler and not a second store. A task created here is the same
//! record the scheduler claims, pauses and runs; `/api/scheduled-jobs` keeps working
//! unchanged.
//!
//! Two behaviours are deliberate:
//!
//! * `trigger` **claims** the due occurrence through the repository rather than
//!   inventing a run. If nothing is claimable the route answers 409, because a
//!   second execution of an at-most-once occurrence is exactly the bug the claim
//!   protocol exists to prevent.
//! * blueprints are stored in the capability ledger. A blueprint is a template, not
//!   a schedule, so it has no place in the job table until it is launched.

use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_identity::Principal;
use phoenix_storage::scheduled::{JobState, NewScheduledJob, ScheduledJob};

use super::{
    bad, conflict, created, journal, ledger_for, limit_from, load, map_error, mutate, new_id, not_found,
    ok, record_json, required_str, unavailable,
};
use crate::AppState;

const BLUEPRINTS: &str = "scheduled_blueprint";

/// The scheduled-task routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/scheduled-tasks", get(list_tasks).post(create_task))
        .route("/api/scheduled-tasks/{job_id}/pause", post(pause_task))
        .route("/api/scheduled-tasks/{job_id}/resume", post(resume_task))
        .route("/api/scheduled-tasks/{job_id}/runs", get(list_runs))
        .route("/api/scheduled-tasks/{job_id}/trigger", post(trigger_task))
        .route(
            "/api/scheduled-tasks/blueprints",
            get(list_blueprints).post(create_blueprint),
        )
        .route(
            "/api/scheduled-tasks/blueprints/{blueprint_id}/launch",
            post(launch_blueprint),
        )
}

fn job_json(job: &ScheduledJob) -> Value {
    json!({
        "id": job.id,
        "name": job.name,
        "prompt": job.prompt,
        "schedule": job.schedule,
        "schedule_kind": job.schedule_kind,
        "schedule_interval_seconds": job.schedule_interval_seconds,
        "schedule_instant": job.schedule_instant,
        "schedule_cron": job.schedule_cron,
        "next_run_at": job.next_run_at,
        "last_run_at": job.last_run_at,
        "last_status": job.last_status,
        "state": job.state.as_str(),
        "model": job.model,
        "provider": job.provider,
        "workdir": job.workdir,
        "context_from": job.context_from,
        "created_at": job.created_at,
        "updated_at": job.updated_at,
    })
}

fn repository(
    state: &AppState,
) -> Result<std::sync::Arc<dyn phoenix_storage::ScheduledJobRepository>, Response> {
    state
        .scheduled_job_repository
        .clone()
        .ok_or_else(|| {
            unavailable("the scheduled-job repository is not configured for this installation")
        })
}

fn job_state(value: Option<&str>) -> JobState {
    match value {
        Some("paused") => JobState::Paused,
        Some("completed") => JobState::Completed,
        Some("failed") => JobState::Failed,
        _ => JobState::Active,
    }
}

async fn list_tasks(
    State(state): State<AppState>,
    principal: Principal,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let _ = principal;
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let limited = limit_from(params.get("limit").map(String::as_str));
    match repository.list_scheduled_jobs().await {
        Ok(jobs) => {
            let state_filter = params.get("state").map(String::as_str);
            let rows: Vec<Value> = jobs
                .iter()
                .filter(|job| match state_filter {
                    Some(filter) => job.state.as_str() == filter,
                    None => true,
                })
                .take(limited)
                .map(job_json)
                .collect();
            ok(json!({"tasks": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn create_task(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let name = match required_str(&body, "name") {
        Ok(name) => name,
        Err(response) => return response,
    };
    let prompt = match required_str(&body, "prompt") {
        Ok(prompt) => prompt,
        Err(response) => return response,
    };
    let schedule = match required_str(&body, "schedule") {
        Ok(schedule) => schedule,
        Err(response) => return response,
    };
    let kind = body
        .get("schedule_kind")
        .and_then(Value::as_str)
        .unwrap_or("every")
        .to_owned();
    if !matches!(kind.as_str(), "every" | "cron" | "once") {
        return bad("`schedule_kind` must be `every`, `cron` or `once`");
    }
    if kind == "cron" && body.get("schedule_cron").and_then(Value::as_str).is_none() {
        return bad("`schedule_cron` is required when `schedule_kind` is `cron`");
    }
    if kind == "every" && body.get("schedule_interval_seconds").and_then(Value::as_i64).is_none() {
        return bad("`schedule_interval_seconds` is required when `schedule_kind` is `every`");
    }
    if kind == "once" && body.get("schedule_instant").and_then(Value::as_str).is_none() {
        return bad("`schedule_instant` is required when `schedule_kind` is `once`");
    }
    let id = body
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| new_id("job"));
    let job = NewScheduledJob {
        id: id.clone(),
        name,
        prompt,
        schedule,
        schedule_kind: kind,
        schedule_interval_seconds: body.get("schedule_interval_seconds").and_then(Value::as_i64),
        schedule_instant: body
            .get("schedule_instant")
            .and_then(Value::as_str)
            .map(str::to_owned),
        schedule_cron: body
            .get("schedule_cron")
            .and_then(Value::as_str)
            .map(str::to_owned),
        next_run_at: body
            .get("next_run_at")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(crate::routes::iso_now),
        model: body.get("model").and_then(Value::as_str).map(str::to_owned),
        provider: body
            .get("provider")
            .and_then(Value::as_str)
            .map(str::to_owned),
        workdir: body
            .get("workdir")
            .and_then(Value::as_str)
            .map(str::to_owned),
        context_from: body
            .get("context_from")
            .and_then(Value::as_str)
            .map(str::to_owned),
        owner_id: Some(super::owner(&principal)),
    };
    if let Err(error) = repository.create_scheduled_job(&job).await {
        return map_error(error);
    }
    match repository.get_scheduled_job(&id).await {
        Ok(Some(job)) => created(job_json(&job)),
        Ok(None) => created(json!({"id": id})),
        Err(error) => map_error(error),
    }
}

async fn set_state(
    state: AppState,
    job_id: String,
    next: JobState,
) -> Response {
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    match repository.get_scheduled_job(&job_id).await {
        Ok(Some(job)) => {
            if job.state == next {
                return ok(json!({"id": job_id, "state": next.as_str(), "changed": false}));
            }
            if matches!(job.state, JobState::Completed | JobState::Failed) {
                return conflict("a finished job cannot change state");
            }
        }
        Ok(None) => return not_found(format!("scheduled task `{job_id}`")),
        Err(error) => return map_error(error),
    }
    match repository.set_scheduled_job_state(&job_id, next).await {
        Ok(()) => ok(json!({"id": job_id, "state": next.as_str(), "changed": true})),
        Err(error) => map_error(error),
    }
}

async fn pause_task(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    let _ = principal;
    set_state(state, job_id, JobState::Paused).await
}

async fn resume_task(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    let _ = principal;
    set_state(state, job_id, JobState::Active).await
}

async fn list_runs(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let _ = principal;
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let limit = limit_from(params.get("limit").map(String::as_str));
    match repository.list_scheduled_runs(&job_id, limit).await {
        Ok(runs) => {
            let rows: Vec<Value> = runs
                .iter()
                .map(|run| {
                    json!({
                        "id": run.id,
                        "job_id": run.job_id,
                        "scheduled_instant": run.scheduled_instant,
                        "started_at": run.started_at,
                        "finished_at": run.finished_at,
                        "status": run.status,
                        "run_id": run.run_id,
                        "detail": run.detail,
                    })
                })
                .collect();
            ok(json!({"job_id": job_id, "runs": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn trigger_task(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    let _ = principal;
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let job = match repository.get_scheduled_job(&job_id).await {
        Ok(Some(job)) => job,
        Ok(None) => return not_found(format!("scheduled task `{job_id}`")),
        Err(error) => return map_error(error),
    };
    if job.state != JobState::Active {
        return conflict(format!(
            "`{job_id}` is `{}`; only an active task can be triggered",
            job.state.as_str()
        ));
    }
    let now = crate::routes::iso_now();
    match repository
        .claim_due_occurrence(&job_id, &now, Some(&job.next_run_at))
        .await
    {
        Ok(Some(occurrence)) => ok(json!({
            "triggered": true,
            "job_id": job_id,
            "occurrence": {
                "id": occurrence.id,
                "scheduled_instant": occurrence.scheduled_instant,
            },
        })),
        Ok(None) => conflict("the occurrence was already claimed; nothing to trigger"),
        Err(error) => map_error(error),
    }
}
async fn list_blueprints(
    State(state): State<AppState>,
    principal: Principal,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(BLUEPRINTS, None, 200).await {
        Ok(blueprints) => {
            let rows: Vec<Value> = blueprints.iter().map(record_json).collect();
            ok(json!({"blueprints": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn create_blueprint(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let name = match required_str(&body, "name") {
        Ok(name) => name,
        Err(response) => return response,
    };
    let prompt = match required_str(&body, "prompt") {
        Ok(prompt) => prompt,
        Err(response) => return response,
    };
    let schedule = match required_str(&body, "schedule") {
        Ok(schedule) => schedule,
        Err(response) => return response,
    };
    let id = new_id("blueprint");
    let blueprint = json!({
        "name": name,
        "prompt": prompt,
        "schedule": schedule,
        "schedule_kind": body.get("schedule_kind").and_then(Value::as_str).unwrap_or("every"),
        "schedule_interval_seconds": body.get("schedule_interval_seconds").cloned().unwrap_or(Value::Null),
        "schedule_cron": body.get("schedule_cron").cloned().unwrap_or(Value::Null),
        "schedule_instant": body.get("schedule_instant").cloned().unwrap_or(Value::Null),
        "model": body.get("model").cloned().unwrap_or(Value::Null),
        "provider": body.get("provider").cloned().unwrap_or(Value::Null),
        "workdir": body.get("workdir").cloned().unwrap_or(Value::Null),
        "context_from": body.get("context_from").cloned().unwrap_or(Value::Null),
        "launches": [],
    });
    match ledger.put(BLUEPRINTS, &id, "ready", blueprint, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, BLUEPRINTS, &id, "blueprint_created", json!({})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn launch_blueprint(
    State(state): State<AppState>,
    principal: Principal,
    Path(blueprint_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let blueprint = match load(&ledger, BLUEPRINTS, &blueprint_id).await {
        Ok(blueprint) => blueprint,
        Err(response) => return response,
    };
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| blueprint.body.get("name").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_else(|| blueprint_id.clone());
    let prompt = blueprint
        .body
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if prompt.is_empty() {
        return bad("the blueprint has no prompt to launch");
    }
    let schedule = blueprint
        .body
        .get("schedule")
        .and_then(Value::as_str)
        .unwrap_or("every 1h")
        .to_owned();
    let job_id = new_id("job");
    let job = NewScheduledJob {
        id: job_id.clone(),
        name,
        prompt,
        schedule,
        schedule_kind: blueprint
            .body
            .get("schedule_kind")
            .and_then(Value::as_str)
            .unwrap_or("every")
            .to_owned(),
        schedule_interval_seconds: blueprint
            .body
            .get("schedule_interval_seconds")
            .and_then(Value::as_i64),
        schedule_instant: blueprint
            .body
            .get("schedule_instant")
            .and_then(Value::as_str)
            .map(str::to_owned),
        schedule_cron: blueprint
            .body
            .get("schedule_cron")
            .and_then(Value::as_str)
            .map(str::to_owned),
        next_run_at: crate::routes::iso_now(),
        model: blueprint
            .body
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_owned),
        provider: blueprint
            .body
            .get("provider")
            .and_then(Value::as_str)
            .map(str::to_owned),
        workdir: blueprint
            .body
            .get("workdir")
            .and_then(Value::as_str)
            .map(str::to_owned),
        context_from: blueprint
            .body
            .get("context_from")
            .and_then(Value::as_str)
            .map(str::to_owned),
        owner_id: Some(super::owner(&principal)),
    };
    if let Err(error) = repository.create_scheduled_job(&job).await {
        return map_error(error);
    }
    let launched = mutate(&ledger, BLUEPRINTS, &blueprint_id, |current| {
        if !current.get("launches").map(Value::is_array).unwrap_or(false) {
            current["launches"] = json!([]);
        }
        current["launches"]
            .as_array_mut()
            .expect("array is ensured above")
            .push(json!({"job_id": job_id, "at": crate::routes::iso_now()}));
        Ok(())
    })
    .await;
    match launched {
        Ok(_) => {
            let _ = journal(&ledger, BLUEPRINTS, &blueprint_id, "blueprint_launched",
                json!({"job_id": job_id})).await;
            created(json!({"job_id": job_id, "blueprint_id": blueprint_id}))
        }
        Err(response) => response,
    }
}