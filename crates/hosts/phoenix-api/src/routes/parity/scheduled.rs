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
//! * `trigger` queues the job by moving its next due instant to now. The durable
//!   worker remains the only component that claims an occurrence and executes it.
//!   This avoids recording a `running` occurrence that no worker can discover.
//! * blueprints are stored in the capability ledger. A blueprint is a template, not
//!   a schedule, so it has no place in the job table until it is launched.

use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_scheduler::cron::CronSchedule;
use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::scheduled::{JobState, NewScheduledJob, ScheduledJob};

use super::{
    bad, conflict, created, journal, ledger_for, limit_from, load, map_error, mutate, new_id,
    not_found, ok, record_json, required_str, unavailable,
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
        .route("/api/scheduled-tasks/queue-health", get(queue_health))
        .route("/api/scheduled-tasks/preview-cron", post(preview_cron))
        .route(
            "/api/scheduled-tasks/incidents/{incident_id}/resolve",
            post(resolve_incident),
        )
        .route(
            "/api/scheduled-tasks/{job_id}",
            get(get_task).patch(patch_task).delete(delete_task),
        )
        .route(
            "/api/scheduled-tasks/{job_id}/deliveries",
            get(list_deliveries),
        )
        .route(
            "/api/scheduled-tasks/{job_id}/deliveries/claim",
            post(claim_delivery),
        )
        .route(
            "/api/scheduled-tasks/{job_id}/deliveries/{occurrence_id}/mark",
            post(mark_delivery),
        )
        .route(
            "/api/scheduled-tasks/{job_id}/incidents",
            get(list_incidents),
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
    principal: &Principal,
) -> Result<std::sync::Arc<dyn phoenix_storage_surrealdb::ScheduledJobRepository>, Response> {
    state
        .scheduled_job_repository
        .clone()
        .map(|repository| repository.scoped_to(&super::owner(principal)))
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
    let repository = match repository(&state, &principal) {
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
    let repository = match repository(&state, &principal) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let name = body
        .get("name")
        .or_else(|| body.get("title"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_default();
    if name.is_empty() {
        return bad("`name` is required");
    }
    let prompt = match required_str(&body, "prompt") {
        Ok(prompt) => prompt,
        Err(response) => return response,
    };
    let spec = body.get("schedule_spec").and_then(Value::as_object);
    let supplied_kind = body
        .get("schedule_kind")
        .or_else(|| body.get("schedule_type"))
        .and_then(Value::as_str)
        .map(|kind| match kind {
            "interval" => "every",
            other => other,
        });
    let schedule_cron = body
        .get("schedule_cron")
        .and_then(Value::as_str)
        .or_else(|| {
            spec.and_then(|spec| spec.get("cron"))
                .and_then(Value::as_str)
        });
    let interval_seconds = body
        .get("schedule_interval_seconds")
        .and_then(Value::as_i64)
        .or_else(|| {
            spec.and_then(|spec| spec.get("every_seconds"))
                .and_then(Value::as_i64)
        });
    let schedule = body
        .get("schedule")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| match supplied_kind.unwrap_or("every") {
            "cron" => schedule_cron.map(str::to_owned),
            "interval" | "every" => {
                interval_seconds.map(|seconds| format!("every {seconds} seconds"))
            }
            "once" => body
                .get("schedule_instant")
                .and_then(Value::as_str)
                .map(str::to_owned),
            _ => None,
        })
        .unwrap_or_default();
    if schedule.is_empty() {
        return bad("a valid `schedule` or schedule specification is required");
    }
    let parsed = match phoenix_scheduler::parse(&schedule) {
        Ok(schedule) => schedule,
        Err(error) => return bad(format!("invalid schedule: {error}")),
    };
    if supplied_kind.is_some_and(|kind| kind != parsed.kind()) {
        return bad("the supplied schedule type does not match the schedule expression");
    }
    let now = chrono::Utc::now();
    let Some(next_run) = parsed.next_after(now) else {
        return bad("the schedule will never fire again");
    };
    let stored = parsed.to_stored(&schedule);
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
        schedule_kind: stored.kind,
        schedule_interval_seconds: stored.interval_seconds,
        schedule_instant: stored.instant.map(|instant| instant.to_rfc3339()),
        schedule_cron: stored
            .cron
            .as_ref()
            .and_then(|cron| serde_json::to_string(cron).ok()),
        next_run_at: next_run.to_rfc3339(),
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
    principal: &Principal,
    job_id: String,
    next: JobState,
) -> Response {
    let repository = match repository(&state, principal) {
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
    set_state(state, &principal, job_id, JobState::Paused).await
}

async fn resume_task(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    set_state(state, &principal, job_id, JobState::Active).await
}

async fn list_runs(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let repository = match repository(&state, &principal) {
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
    let repository = match repository(&state, &principal) {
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
    match repository.queue_scheduled_job_now(&job_id, &now).await {
        Ok(true) => ok(json!({
            "triggered": true,
            "queued": true,
            "job_id": job_id,
            "next_run_at": now,
        })),
        Ok(false) => conflict("the task is already running or is no longer active"),
        Err(error) => map_error(error),
    }
}
async fn list_blueprints(State(state): State<AppState>, principal: Principal) -> Response {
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
    match ledger
        .put(BLUEPRINTS, &id, "ready", blueprint, Some(0))
        .await
    {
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
    let repository = match repository(&state, &principal) {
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
        .or_else(|| {
            blueprint
                .body
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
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
        if !current
            .get("launches")
            .map(Value::is_array)
            .unwrap_or(false)
        {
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
            let _ = journal(
                &ledger,
                BLUEPRINTS,
                &blueprint_id,
                "blueprint_launched",
                json!({"job_id": job_id}),
            )
            .await;
            created(json!({"job_id": job_id, "blueprint_id": blueprint_id}))
        }
        Err(response) => response,
    }
}
// ---------------------------------------------------------------------------
// Detail, edit, delete, delivery ledger, incidents, cron preview, queue health
// ---------------------------------------------------------------------------

const DELIVERY: &str = "scheduled_delivery";
const INCIDENT: &str = "scheduled_incident";

async fn get_task(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    let repository = match repository(&state, &principal) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    match repository.get_scheduled_job(&job_id).await {
        Ok(Some(job)) => ok(job_json(&job)),
        Ok(None) => not_found(format!("scheduled task `{job_id}`")),
        Err(error) => map_error(error),
    }
}

#[derive(Default)]
struct TaskPatch {
    name: Option<String>,
    prompt: Option<String>,
    schedule: Option<String>,
    schedule_kind: Option<String>,
    schedule_cron: Option<String>,
    schedule_interval_seconds: Option<i64>,
    schedule_instant: Option<String>,
    model: Option<String>,
    provider: Option<String>,
    workdir: Option<String>,
    context_from: Option<String>,
    state: Option<JobState>,
}

impl TaskPatch {
    fn from_body(body: &Value) -> Result<Self, Response> {
        let mut patch = TaskPatch::default();
        for (key, target) in [
            ("name", &mut patch.name),
            ("prompt", &mut patch.prompt),
            ("schedule", &mut patch.schedule),
            ("schedule_kind", &mut patch.schedule_kind),
            ("schedule_cron", &mut patch.schedule_cron),
            ("schedule_instant", &mut patch.schedule_instant),
            ("model", &mut patch.model),
            ("provider", &mut patch.provider),
            ("workdir", &mut patch.workdir),
            ("context_from", &mut patch.context_from),
        ] {
            if let Some(value) = body.get(key) {
                match value.as_str() {
                    Some(text) => *target = Some(text.to_owned()),
                    None if value.is_null() => *target = None,
                    None => return Err(bad(format!("`{key}` must be a string or null"))),
                }
            }
        }
        patch.schedule_interval_seconds = body
            .get("schedule_interval_seconds")
            .and_then(Value::as_i64);
        if let Some(state) = body.get("state").and_then(Value::as_str) {
            patch.state = Some(match state {
                "active" => JobState::Active,
                "paused" => JobState::Paused,
                other => return Err(bad(format!("`{other}` is not a settable job state"))),
            });
        }
        Ok(patch)
    }

    fn touches_schedule(&self) -> bool {
        self.name.is_some()
            || self.prompt.is_some()
            || self.schedule.is_some()
            || self.schedule_kind.is_some()
            || self.schedule_cron.is_some()
            || self.schedule_interval_seconds.is_some()
            || self.schedule_instant.is_some()
            || self.model.is_some()
            || self.provider.is_some()
            || self.workdir.is_some()
            || self.context_from.is_some()
    }
}

async fn patch_task(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let repository = match repository(&state, &principal) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let patch = match TaskPatch::from_body(&body) {
        Ok(patch) => patch,
        Err(response) => return response,
    };
    let job = match repository.get_scheduled_job(&job_id).await {
        Ok(Some(job)) => job,
        Ok(None) => return not_found(format!("scheduled task `{job_id}`")),
        Err(error) => return map_error(error),
    };
    if !patch.touches_schedule() {
        // Only a lifecycle change: use the repository's own transition.
        let next = patch.state.unwrap_or(job.state.clone());
        return match repository.set_scheduled_job_state(&job_id, next).await {
            Ok(()) => ok(json!({"id": job_id, "state": next.as_str()})),
            Err(error) => map_error(error),
        };
    }
    // A schedule/field edit is a rewrite: the repository exposes create + remove, not
    // an update. Run history lives in `scheduled_runs`, which is keyed by job id and is
    // preserved; the denormalised `last_run_at`/`last_status` columns restart.
    let replaced = NewScheduledJob {
        id: job_id.clone(),
        name: patch.name.unwrap_or(job.name.clone()),
        prompt: patch.prompt.unwrap_or(job.prompt.clone()),
        schedule: patch.schedule.unwrap_or(job.schedule.clone()),
        schedule_kind: patch.schedule_kind.unwrap_or(job.schedule_kind.clone()),
        schedule_interval_seconds: patch
            .schedule_interval_seconds
            .or(job.schedule_interval_seconds),
        schedule_instant: patch.schedule_instant.or(job.schedule_instant.clone()),
        schedule_cron: patch.schedule_cron.or(job.schedule_cron.clone()),
        next_run_at: job.next_run_at.clone(),
        model: patch.model.or(job.model.clone()),
        provider: patch.provider.or(job.provider.clone()),
        workdir: patch.workdir.or(job.workdir.clone()),
        context_from: patch.context_from.or(job.context_from.clone()),
        owner_id: Some(super::owner(&principal)),
    };
    if let Err(error) = repository.remove_scheduled_job(&job_id).await {
        return map_error(error);
    }
    if let Err(error) = repository.create_scheduled_job(&replaced).await {
        return map_error(error);
    }
    if let Some(next) = patch.state {
        if let Err(error) = repository.set_scheduled_job_state(&job_id, next).await {
            return map_error(error);
        }
    }
    match repository.get_scheduled_job(&job_id).await {
        Ok(Some(job)) => ok(json!({
            "task": job_json(&job),
            "rewritten": true,
            "note": "run history is preserved; the denormalised last-run columns restart",
        })),
        Ok(None) => not_found(format!("scheduled task `{job_id}` after rewrite")),
        Err(error) => map_error(error),
    }
}

async fn delete_task(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    let repository = match repository(&state, &principal) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    match repository.remove_scheduled_job(&job_id).await {
        Ok(true) => ok(json!({"id": job_id, "deleted": true})),
        Ok(false) => not_found(format!("scheduled task `{job_id}`")),
        Err(error) => map_error(error),
    }
}

async fn list_deliveries(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(DELIVERY, None, 500).await {
        Ok(rows) => {
            let deliveries: Vec<Value> = rows
                .iter()
                .filter(|record| {
                    record.body.get("job_id").and_then(Value::as_str) == Some(job_id.as_str())
                })
                .map(record_json)
                .collect();
            ok(json!({"job_id": job_id, "deliveries": deliveries, "count": deliveries.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn claim_delivery(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let occurrence_id = match required_str(&body, "occurrence_id") {
        Ok(occurrence_id) => occurrence_id,
        Err(response) => return response,
    };
    let claimer = body
        .get("claimer")
        .and_then(Value::as_str)
        .unwrap_or("operator")
        .to_owned();
    let id = format!("{job_id}:{occurrence_id}");
    let record = json!({
        "job_id": job_id,
        "occurrence_id": occurrence_id,
        "claimer": claimer,
        "claimed_at": crate::routes::iso_now(),
    });
    match ledger.put(DELIVERY, &id, "claimed", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(
                &ledger,
                DELIVERY,
                &id,
                "delivery_claimed",
                json!({"claimer": claimer}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn mark_delivery(
    State(state): State<AppState>,
    principal: Principal,
    Path((job_id, occurrence_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let outcome = match required_str(&body, "outcome") {
        Ok(outcome) => outcome,
        Err(response) => return response,
    };
    if !matches!(outcome.as_str(), "delivered" | "failed" | "skipped") {
        return bad("`outcome` must be delivered, failed or skipped");
    }
    let id = format!("{job_id}:{occurrence_id}");
    let record = match load(&ledger, DELIVERY, &id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    // One version-guarded write, so a concurrent claim cannot be silently overwritten.
    let mut value = record.body.clone();
    value["outcome"] = json!(outcome);
    value["detail"] = body.get("detail").cloned().unwrap_or(Value::Null);
    value["marked_at"] = json!(crate::routes::iso_now());
    match ledger
        .put(DELIVERY, &id, &outcome, value, Some(record.version))
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                DELIVERY,
                &id,
                "delivery_marked",
                json!({"outcome": outcome}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn list_incidents(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(INCIDENT, None, 500).await {
        Ok(rows) => {
            let incidents: Vec<Value> = rows
                .iter()
                .filter(|record| {
                    record.body.get("job_id").and_then(Value::as_str) == Some(job_id.as_str())
                })
                .map(record_json)
                .collect();
            ok(json!({"job_id": job_id, "incidents": incidents, "count": incidents.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn resolve_incident(
    State(state): State<AppState>,
    principal: Principal,
    Path(incident_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let incident = match load(&ledger, INCIDENT, &incident_id).await {
        Ok(incident) => incident,
        Err(response) => return response,
    };
    if incident.state == "resolved" {
        return ok(json!({"incident_id": incident_id, "state": "resolved", "changed": false}));
    }
    let mut value = incident.body.clone();
    value["resolution"] = body.get("resolution").cloned().unwrap_or(Value::Null);
    value["resolved_at"] = json!(crate::routes::iso_now());
    match ledger
        .put(
            INCIDENT,
            &incident_id,
            "resolved",
            value,
            Some(incident.version),
        )
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                INCIDENT,
                &incident_id,
                "incident_resolved",
                json!({}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn preview_cron(
    State(_state): State<AppState>,
    _principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let expression = body
        .get("expression")
        .or_else(|| body.get("cron"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|expression| !expression.is_empty())
        .map(str::to_owned);
    let expression = match expression {
        Some(expression) => expression,
        None => return bad("`expression` or `cron` is required"),
    };
    let timezone = body
        .get("timezone")
        .and_then(Value::as_str)
        .unwrap_or("UTC")
        .to_owned();
    let count = body
        .get("count")
        .and_then(Value::as_u64)
        .unwrap_or(5)
        .clamp(1, 50) as usize;
    let schedule = match CronSchedule::parse(&expression, &timezone) {
        Ok(schedule) => schedule,
        Err(error) => return bad(format!("invalid cron expression: {error}")),
    };
    let upcoming = schedule.upcoming_local(chrono::Utc::now(), count);
    ok(json!({
        "expression": expression,
        "timezone": timezone,
        "upcoming": upcoming,
        "count": upcoming.len(),
    }))
}

async fn queue_health(State(state): State<AppState>, principal: Principal) -> Response {
    let _ = principal;
    let repository = match repository(&state, &principal) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let jobs = match repository.list_scheduled_jobs().await {
        Ok(jobs) => jobs,
        Err(error) => return map_error(error),
    };
    let now = crate::routes::iso_now();
    let mut by_state: BTreeMap<String, usize> = BTreeMap::new();
    let mut overdue: Vec<Value> = Vec::new();
    let mut next_due: Option<(String, String)> = None;
    for job in &jobs {
        *by_state.entry(job.state.as_str().to_owned()).or_default() += 1;
        if job.state == JobState::Active {
            if job.next_run_at < now {
                overdue.push(json!({"id": job.id, "next_run_at": job.next_run_at}));
            }
            match &next_due {
                Some((_, when)) if when <= &job.next_run_at => {}
                _ => next_due = Some((job.id.clone(), job.next_run_at.clone())),
            }
        }
    }
    ok(json!({
        "jobs": jobs.len(),
        "by_state": by_state,
        "overdue": overdue,
        "overdue_count": overdue.len(),
        "next_due": next_due.map(|(id, when)| json!({"id": id, "next_run_at": when})),
        "checked_at": now,
    }))
}
