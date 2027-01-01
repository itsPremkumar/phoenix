use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use phoenix_storage_surrealdb::capability_ledger::CapabilityLedger;
use serde_json::{json, Value};

use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::scheduled::{JobState, NewScheduledJob, ScheduledJob};

use super::{
    bad, conflict, created, journal, ledger_for, limit_from, load, map_error, mutate, new_id,
    not_found, ok, record_json, required_str, unavailable,
};
use crate::AppState;

const BLUEPRINTS: &str = "scheduled_blueprint";

async fn list_job_ledger_records(
    ledger: &dyn CapabilityLedger,
    collection: &str,
    job_id: &str,
) -> Result<Vec<Value>, Response> {
    let rows = ledger
        .list(collection, None, 500)
        .await
        .map_err(map_error)?;
    Ok(rows
        .iter()
        .filter(|record| record.body.get("job_id").and_then(Value::as_str) == Some(job_id))
        .map(record_json)
        .collect())
}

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

/// 404 unless the addressed job exists in this owner's scope.
async fn require_task(
    repository: &std::sync::Arc<dyn phoenix_storage_surrealdb::ScheduledJobRepository>,
    job_id: &str,
) -> Result<(), Response> {
    match repository.get_scheduled_job(job_id).await {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(not_found(format!("scheduled task `{job_id}`"))),
        Err(error) => Err(map_error(error)),
    }
}

/// The scheduler evaluates every schedule in UTC. An editor timezone would be
/// silently dropped today, so anything but UTC is refused instead of ignored.
fn require_utc_timezone(body: &Value) -> Result<(), Response> {
    let Some(timezone) = body.get("timezone").and_then(Value::as_str) else {
        return Ok(());
    };
    let timezone = timezone.trim();
    if timezone.is_empty()
        || timezone.eq_ignore_ascii_case("utc")
        || timezone.eq_ignore_ascii_case("etc/utc")
        || timezone.eq_ignore_ascii_case("gmt")
    {
        Ok(())
    } else {
        Err(bad(format!(
            "timezone `{timezone}` is not supported: the scheduler evaluates schedules in UTC; \
             send `UTC` or omit the field"
        )))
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
    let state_filter = params.get("state").map(String::as_str);
    let cursor = params.get("cursor").map(String::as_str);
    match repository
        .list_scheduled_jobs_page(cursor, limited, state_filter)
        .await
    {
        Ok(page) => {
            let count = page.jobs.len();
            let rows: Vec<Value> = page.jobs.iter().map(job_json).collect();
            let mut body = json!({"tasks": rows, "count": count});
            if let Some(next_cursor) = page.next_cursor {
                body["next_cursor"] = Value::String(next_cursor);
            }
            ok(body)
        }
        Err(error) => map_error(error),
    }
}

async fn create_task(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_utc_timezone(&body) {
        return response;
    }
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
    // Components that belong to another kind are contradictions, not values
    // to silently ignore; the PATCH path refuses them the same way.
    if schedule_cron.is_some() && parsed.kind() != "cron" {
        return bad("`schedule_cron` requires a `cron` schedule");
    }
    if interval_seconds.is_some() && parsed.kind() != "every" {
        return bad("`schedule_interval_seconds` requires an `every` schedule");
    }
    if body
        .get("schedule_instant")
        .and_then(Value::as_str)
        .is_some()
        && parsed.kind() != "once"
    {
        return bad("`schedule_instant` requires a `once` schedule");
    }
    // There is no column to keep an assistant binding: accepting it would
    // promise a selection the job never carries.
    if body
        .get("assistant_id")
        .is_some_and(|value| !value.is_null())
    {
        return bad("`assistant_id` is not supported by scheduled tasks");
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

fn replacement_from(job: &ScheduledJob, next_run_at: String) -> NewScheduledJob {
    NewScheduledJob {
        id: job.id.clone(),
        name: job.name.clone(),
        prompt: job.prompt.clone(),
        schedule: job.schedule.clone(),
        schedule_kind: job.schedule_kind.clone(),
        schedule_interval_seconds: job.schedule_interval_seconds,
        schedule_instant: job.schedule_instant.clone(),
        schedule_cron: job.schedule_cron.clone(),
        next_run_at,
        model: job.model.clone(),
        provider: job.provider.clone(),
        workdir: job.workdir.clone(),
        context_from: job.context_from.clone(),
        owner_id: job.owner_id.clone(),
    }
}

async fn set_state(
    state: AppState,
    principal: &Principal,
    job_id: String,
    next: JobState,
    rearm_finished: bool,
) -> Response {
    let repository = match repository(&state, principal) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let job = match repository.get_scheduled_job(&job_id).await {
        Ok(Some(job)) => job,
        Ok(None) => return not_found(format!("scheduled task `{job_id}`")),
        Err(error) => return map_error(error),
    };
    let finished = matches!(job.state, JobState::Completed | JobState::Failed);
    if job.state == next && !finished {
        return ok(json!({"id": job_id, "state": next.as_str(), "changed": false}));
    }
    // Resume is the one recovery path for a recurring job that was wrongly
    // finished (for example by a claim that could not read a legacy cron
    // text): it re-arms the job only when the schedule still fires.
    if finished && (!rearm_finished || next != JobState::Active) {
        return conflict(format!(
            "`{job_id}` is `{}`; a finished job cannot change state",
            job.state.as_str()
        ));
    }
    if finished {
        let schedule = phoenix_scheduler::schedule::from_stored(
            &job.schedule_kind,
            &job.schedule,
            job.schedule_interval_seconds,
            job.schedule_instant.as_deref(),
            job.schedule_cron.as_deref(),
        );
        let next_run_at = match schedule {
            // A one-shot has no future occurrence; an explicit resume retries
            // it only when its last run did not succeed.
            Some(phoenix_scheduler::Schedule::Once(instant)) => {
                if job.last_status.as_deref().is_some_and(failed_run_status) {
                    Some(instant.max(Utc::now()))
                } else {
                    None
                }
            }
            Some(schedule) => schedule.next_after(Utc::now()),
            None => None,
        };
        let Some(next_run_at) = next_run_at else {
            return conflict(format!(
                "`{job_id}` is `{}` and has nothing to resume",
                job.state.as_str()
            ));
        };
        let replacement = replacement_from(&job, next_run_at.to_rfc3339());
        return match repository
            .update_scheduled_job(&job_id, &replacement, Some(JobState::Active))
            .await
        {
            Ok(Some(job)) => ok(json!({
                "id": job_id,
                "state": "active",
                "changed": true,
                "next_run_at": job.next_run_at,
            })),
            Ok(None) => not_found(format!("scheduled task `{job_id}`")),
            Err(error) => map_error(error),
        };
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
    set_state(state, &principal, job_id, JobState::Paused, false).await
}

async fn resume_task(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    set_state(state, &principal, job_id, JobState::Active, true).await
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
    if let Err(response) = require_task(&repository, &job_id).await {
        return response;
    }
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    let schedule_kind = blueprint
        .body
        .get("schedule_kind")
        .and_then(Value::as_str)
        .unwrap_or("every");
    let patch = match TaskPatch::schedule_from_body(&blueprint.body) {
        Ok(patch) => patch,
        Err(response) => return response,
    };
    // A launch must not bypass validation: the same derivation as create and
    // PATCH decides the stored columns and the first run.
    let derived = match derive_schedule(&schedule, schedule_kind, &patch, Utc::now()) {
        Ok(derived) => derived,
        Err(message) => {
            return bad(format!("the blueprint's schedule is invalid: {message}"));
        }
    };
    let job_id = new_id("job");
    let job = NewScheduledJob {
        id: job_id.clone(),
        name,
        prompt,
        schedule: derived.text,
        schedule_kind: derived.kind,
        schedule_interval_seconds: derived.interval_seconds,
        schedule_instant: derived.instant,
        schedule_cron: derived.cron,
        next_run_at: derived.next_run_at.to_rfc3339(),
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

/// One PATCH field: absent = unchanged, `Some(None)` = explicit null (clear),
/// `Some(Some(value))` = replace.
#[derive(Default)]
struct TaskPatch {
    name: Option<String>,
    prompt: Option<String>,
    schedule: Option<String>,
    schedule_kind: Option<String>,
    schedule_cron: Option<Option<String>>,
    schedule_interval_seconds: Option<Option<i64>>,
    schedule_instant: Option<Option<String>>,
    model: Option<Option<String>>,
    provider: Option<Option<String>>,
    workdir: Option<Option<String>>,
    context_from: Option<Option<String>>,
    state: Option<JobState>,
}

fn read_required(body: &Value, key: &str, target: &mut Option<String>) -> Result<(), Response> {
    match body.get(key) {
        None => Ok(()),
        Some(Value::String(text)) if !text.trim().is_empty() => {
            *target = Some(text.clone());
            Ok(())
        }
        Some(Value::String(_)) => Err(bad(format!("`{key}` cannot be empty"))),
        Some(Value::Null) => Err(bad(format!("`{key}` cannot be cleared"))),
        Some(_) => Err(bad(format!("`{key}` must be a string"))),
    }
}

impl TaskPatch {
    fn from_body(body: &Value) -> Result<Self, Response> {
        let mut patch = TaskPatch::default();
        for (key, target) in [("name", &mut patch.name), ("prompt", &mut patch.prompt)] {
            read_required(body, key, target)?;
        }
        patch.read_schedule(body)?;
        for (key, target) in [
            ("model", &mut patch.model),
            ("provider", &mut patch.provider),
            ("workdir", &mut patch.workdir),
            ("context_from", &mut patch.context_from),
        ] {
            match body.get(key) {
                None => {}
                Some(Value::String(text)) => *target = Some(Some(text.clone())),
                Some(Value::Null) => *target = Some(None),
                Some(_) => return Err(bad(format!("`{key}` must be a string or null"))),
            }
        }
        if let Some(state) = body.get("state").and_then(Value::as_str) {
            patch.state = Some(match state {
                "active" => JobState::Active,
                "paused" => JobState::Paused,
                other => return Err(bad(format!("`{other}` is not a settable job state"))),
            });
        }
        Ok(patch)
    }

    /// Only the schedule fields: a blueprint launch stores the rest of its
    /// body, which is not a job patch.
    fn schedule_from_body(body: &Value) -> Result<Self, Response> {
        let mut patch = TaskPatch::default();
        patch.read_schedule(body)?;
        Ok(patch)
    }

    fn read_schedule(&mut self, body: &Value) -> Result<(), Response> {
        for (key, target) in [
            ("schedule", &mut self.schedule),
            ("schedule_kind", &mut self.schedule_kind),
        ] {
            read_required(body, key, target)?;
        }
        for (key, target) in [
            ("schedule_cron", &mut self.schedule_cron),
            ("schedule_instant", &mut self.schedule_instant),
        ] {
            match body.get(key) {
                None => {}
                Some(Value::String(text)) => *target = Some(Some(text.clone())),
                Some(Value::Null) => *target = Some(None),
                Some(_) => return Err(bad(format!("`{key}` must be a string or null"))),
            }
        }
        match body.get("schedule_interval_seconds") {
            None => {}
            Some(Value::Number(number)) => match number.as_i64() {
                Some(seconds) => self.schedule_interval_seconds = Some(Some(seconds)),
                None => return Err(bad("`schedule_interval_seconds` must be an integer")),
            },
            Some(Value::Null) => self.schedule_interval_seconds = Some(None),
            Some(_) => {
                return Err(bad(
                    "`schedule_interval_seconds` must be an integer or null",
                ));
            }
        }
        Ok(())
    }

    /// Any edit other than the lifecycle state.
    fn touches_definition(&self) -> bool {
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

    /// A field the schedule derivation must re-validate.
    fn touches_schedule(&self) -> bool {
        self.schedule.is_some()
            || self.schedule_kind.is_some()
            || self.schedule_cron.is_some()
            || self.schedule_interval_seconds.is_some()
            || self.schedule_instant.is_some()
    }
}

/// The stored schedule columns re-derived from a validated edit.
struct DerivedSchedule {
    text: String,
    kind: String,
    interval_seconds: Option<i64>,
    instant: Option<String>,
    cron: Option<String>,
    next_run_at: DateTime<Utc>,
}

fn normalize_kind(kind: &str) -> &str {
    match kind {
        "interval" => "every",
        other => other,
    }
}

/// Run outcomes that an explicit resume may retry for a one-shot.
fn failed_run_status(status: &str) -> bool {
    matches!(
        status,
        "failed" | "timed_out" | "interrupted" | "cancelled" | "canceled"
    )
}

/// Validate the edited schedule and re-derive every stored column from it.
///
/// The text is authoritative: a supplied `schedule` is parsed directly, and a
/// supplied component (`schedule_kind`, `schedule_cron`,
/// `schedule_interval_seconds`, `schedule_instant`) without text rebuilds the
/// text from the job's current kind first. Nothing is copied verbatim.
fn derive_schedule(
    current_schedule: &str,
    current_kind: &str,
    patch: &TaskPatch,
    now: DateTime<Utc>,
) -> Result<DerivedSchedule, String> {
    let supplied_kind = patch.schedule_kind.as_deref().map(normalize_kind);
    let mut text = patch
        .schedule
        .clone()
        .unwrap_or_else(|| current_schedule.to_owned());
    if patch.schedule.is_none() {
        let kind = supplied_kind
            .map(str::to_owned)
            .unwrap_or_else(|| normalize_kind(current_kind).to_owned());
        match kind.as_str() {
            "cron" => {
                if let Some(Some(cron)) = &patch.schedule_cron {
                    text = cron.clone();
                }
            }
            "every" => {
                if let Some(Some(seconds)) = patch.schedule_interval_seconds {
                    text = format!("every {seconds} seconds");
                }
            }
            "once" => {
                if let Some(Some(instant)) = &patch.schedule_instant {
                    text = instant.clone();
                }
            }
            _ => {}
        }
    }
    let parsed =
        phoenix_scheduler::parse(&text).map_err(|error| format!("invalid schedule: {error}"))?;
    if let Some(kind) = supplied_kind.filter(|kind| *kind != parsed.kind()) {
        return Err(format!(
            "the supplied schedule type `{kind}` does not match the `{}` schedule expression",
            parsed.kind()
        ));
    }
    // A component belonging to another kind is a contradiction, not a value to
    // store verbatim.
    let cron_supplied = patch.schedule_cron.as_ref().is_some_and(Option::is_some);
    if cron_supplied && parsed.kind() != "cron" {
        return Err("`schedule_cron` requires a `cron` schedule".into());
    }
    let interval_supplied = patch
        .schedule_interval_seconds
        .is_some_and(|seconds| seconds.is_some());
    if interval_supplied && parsed.kind() != "every" {
        return Err("`schedule_interval_seconds` requires an `every` schedule".into());
    }
    let instant_supplied = patch.schedule_instant.as_ref().is_some_and(Option::is_some);
    if instant_supplied && parsed.kind() != "once" {
        return Err("`schedule_instant` requires a `once` schedule".into());
    }
    let next_run_at = parsed
        .next_after(now)
        .ok_or_else(|| "the schedule will never fire again".to_string())?;
    let stored = parsed.to_stored(&text);
    Ok(DerivedSchedule {
        text,
        kind: stored.kind,
        interval_seconds: stored.interval_seconds,
        instant: stored.instant.map(|instant| instant.to_rfc3339()),
        cron: stored
            .cron
            .as_ref()
            .and_then(|cron| serde_json::to_string(cron).ok()),
        next_run_at,
    })
}

async fn patch_task(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_utc_timezone(&body) {
        return response;
    }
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
    let finished = matches!(job.state, JobState::Completed | JobState::Failed);
    // The same terminal guard pause/resume enforce, also for a state-only edit.
    if finished && patch.state.is_some() {
        return conflict(format!(
            "`{job_id}` is `{}`; a finished job cannot change state",
            job.state.as_str()
        ));
    }
    if !patch.touches_definition() {
        let next = patch.state.unwrap_or(job.state);
        if next == job.state {
            return ok(json!({"id": job_id, "state": next.as_str(), "changed": false}));
        }
        return match repository.set_scheduled_job_state(&job_id, next).await {
            Ok(()) => ok(json!({"id": job_id, "state": next.as_str(), "changed": true})),
            Err(error) => map_error(error),
        };
    }
    let derived = if patch.touches_schedule() {
        match derive_schedule(&job.schedule, &job.schedule_kind, &patch, Utc::now()) {
            Ok(derived) => Some(derived),
            Err(message) => return bad(message),
        }
    } else {
        None
    };
    // A finished job keeps its terminal state and stale next_run_at: an edit
    // must not resurrect it. Resuming a recurring job re-arms it instead.
    let next_run_at = match &derived {
        Some(derived) if !finished => derived.next_run_at.to_rfc3339(),
        _ => job.next_run_at.clone(),
    };
    let replaced = NewScheduledJob {
        id: job_id.clone(),
        name: patch.name.clone().unwrap_or_else(|| job.name.clone()),
        prompt: patch.prompt.clone().unwrap_or_else(|| job.prompt.clone()),
        schedule: derived
            .as_ref()
            .map_or_else(|| job.schedule.clone(), |derived| derived.text.clone()),
        schedule_kind: derived
            .as_ref()
            .map_or_else(|| job.schedule_kind.clone(), |derived| derived.kind.clone()),
        schedule_interval_seconds: derived
            .as_ref()
            .map_or(job.schedule_interval_seconds, |derived| {
                derived.interval_seconds
            }),
        schedule_instant: derived.as_ref().map_or_else(
            || job.schedule_instant.clone(),
            |derived| derived.instant.clone(),
        ),
        schedule_cron: derived
            .as_ref()
            .map_or_else(|| job.schedule_cron.clone(), |derived| derived.cron.clone()),
        next_run_at,
        model: patch.model.clone().unwrap_or_else(|| job.model.clone()),
        provider: patch
            .provider
            .clone()
            .unwrap_or_else(|| job.provider.clone()),
        workdir: patch.workdir.clone().unwrap_or_else(|| job.workdir.clone()),
        context_from: patch
            .context_from
            .clone()
            .unwrap_or_else(|| job.context_from.clone()),
        owner_id: job.owner_id.clone(),
    };
    let state = if finished { None } else { patch.state };
    match repository
        .update_scheduled_job(&job_id, &replaced, state)
        .await
    {
        Ok(Some(job)) => ok(json!({"task": job_json(&job), "updated": true})),
        Ok(None) => not_found(format!("scheduled task `{job_id}`")),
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
    let repository = match repository(&state, &principal) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    if let Err(response) = require_task(&repository, &job_id).await {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let deliveries = match list_job_ledger_records(ledger.as_ref(), DELIVERY, &job_id).await {
        Ok(deliveries) => deliveries,
        Err(response) => return response,
    };
    let count = deliveries.len();
    ok(json!({"job_id": job_id, "deliveries": deliveries, "count": count}))
}

async fn claim_delivery(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    let repository = match repository(&state, &principal) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    if let Err(response) = require_task(&repository, &job_id).await {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let incidents = match list_job_ledger_records(ledger.as_ref(), INCIDENT, &job_id).await {
        Ok(incidents) => incidents,
        Err(response) => return response,
    };
    let count = incidents.len();
    ok(json!({"job_id": job_id, "incidents": incidents, "count": count}))
}

async fn resolve_incident(
    State(state): State<AppState>,
    principal: Principal,
    Path(incident_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    let requested_timezone = body
        .get("timezone")
        .and_then(Value::as_str)
        .unwrap_or("UTC")
        .trim()
        .to_owned();
    let count = body
        .get("count")
        .and_then(Value::as_u64)
        .unwrap_or(5)
        .clamp(1, 50) as usize;
    // Execution evaluates every schedule in UTC, so the preview must too:
    // showing local times here would promise times the worker never runs.
    let upcoming = match preview_upcoming(&expression, count, Utc::now()) {
        Ok(upcoming) => upcoming,
        Err(message) => return bad(message),
    };
    let mut response = json!({
        "expression": expression,
        "timezone": "UTC",
        "upcoming": upcoming,
        "count": upcoming.len(),
    });
    if !requested_timezone.is_empty() && !requested_timezone.eq_ignore_ascii_case("utc") {
        response["requested_timezone"] = json!(requested_timezone);
        response["note"] =
            json!("schedules run in UTC; the preview is shown in UTC, not the requested timezone");
    }
    ok(response)
}

/// The next `count` occurrences of a cron expression in UTC.
///
/// Uses [`phoenix_scheduler::parse`], the same parser create and execution
/// use, so the legacy day-of-week convention (0 = Sunday) is identical on all
/// three surfaces. `CronSchedule::parse` used to reject `0 4 * * 0` here while
/// the scheduler accepted it.
fn preview_upcoming(
    expression: &str,
    count: usize,
    now: DateTime<Utc>,
) -> Result<Vec<String>, String> {
    let schedule = match phoenix_scheduler::parse(expression) {
        Ok(phoenix_scheduler::Schedule::Cron(schedule)) => schedule,
        Ok(other) => {
            return Err(format!(
                "`{expression}` is a {} schedule, not a cron expression",
                other.kind()
            ));
        }
        Err(error) => return Err(format!("invalid cron expression: {error}")),
    };
    let mut upcoming = Vec::new();
    let mut cursor = now;
    for _ in 0..count {
        let Some(at) = schedule.next_after(cursor) else {
            break;
        };
        cursor = at;
        upcoming.push(at.format("%A %Y-%m-%d %H:%M %Z").to_string());
    }
    Ok(upcoming)
}

async fn queue_health(State(state): State<AppState>, principal: Principal) -> Response {
    let _ = principal;
    let repository = match repository(&state, &principal) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let jobs =
        match phoenix_storage_surrealdb::drain_scheduled_jobs(repository.as_ref(), None).await {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        "2026-12-17T00:00:00Z".parse().unwrap()
    }

    #[test]
    fn a_cron_schedule_patch_is_revalidated_and_rederived() {
        let patch = TaskPatch::from_body(&json!({"schedule": "0 4 * * 0"})).unwrap();
        let derived = derive_schedule("every 3600 seconds", "every", &patch, now()).unwrap();
        assert_eq!(derived.kind, "cron");
        assert_eq!(
            derived.next_run_at,
            "2026-12-20T04:00:00Z".parse::<DateTime<Utc>>().unwrap()
        );
        assert!(derived.cron.is_some(), "the parsed fields are stored");
        assert_eq!(derived.interval_seconds, None);
        assert_eq!(derived.text, "0 4 * * 0");
    }

    #[test]
    fn a_schedule_text_that_does_not_parse_is_refused() {
        let patch = TaskPatch::from_body(&json!({"schedule": "whenever"})).unwrap();
        assert!(derive_schedule("every 3600 seconds", "every", &patch, now()).is_err());
    }

    #[test]
    fn a_kind_that_contradicts_the_expression_is_refused() {
        let patch = TaskPatch::from_body(&json!({"schedule": "every 1h", "schedule_kind": "cron"}))
            .unwrap();
        assert!(derive_schedule("every 3600 seconds", "every", &patch, now()).is_err());
        let patch = TaskPatch::from_body(&json!({"schedule_cron": "0 4 * * 0"})).unwrap();
        assert!(
            derive_schedule("every 3600 seconds", "every", &patch, now()).is_err(),
            "an interval job cannot take a cron field"
        );
    }

    #[test]
    fn a_component_without_text_rebuilds_the_schedule() {
        let patch = TaskPatch::from_body(&json!({"schedule_interval_seconds": 60})).unwrap();
        let derived = derive_schedule("every 3600 seconds", "every", &patch, now()).unwrap();
        assert_eq!(derived.text, "every 60 seconds");
        assert_eq!(derived.interval_seconds, Some(60));

        let patch = TaskPatch::from_body(&json!({"schedule_cron": "0 9 * * 1"})).unwrap();
        let derived = derive_schedule("0 4 * * 0", "cron", &patch, now()).unwrap();
        assert_eq!(derived.kind, "cron");
        assert_eq!(derived.text, "0 9 * * 1");
    }

    #[test]
    fn the_preview_uses_the_same_cron_convention_as_create_and_execution() {
        let upcoming = preview_upcoming("0 4 * * 0", 2, now()).unwrap();
        assert_eq!(upcoming.len(), 2);
        assert!(
            upcoming[0].starts_with("Sunday 2026-12-20 04:00"),
            "legacy 0 is Sunday, as create and execution read it: {upcoming:?}"
        );
        assert!(preview_upcoming("every 1h", 1, now()).is_err());
        assert!(preview_upcoming("0 4 * *", 1, now()).is_err());
    }

    #[test]
    fn null_clears_an_optional_field_and_absence_keeps_it() {
        let patch = TaskPatch::from_body(&json!({"model": null})).unwrap();
        assert_eq!(patch.model, Some(None));
        let patch = TaskPatch::from_body(&json!({})).unwrap();
        assert_eq!(patch.model, None);
    }

    #[test]
    fn a_required_field_cannot_be_cleared_or_emptied() {
        assert!(TaskPatch::from_body(&json!({"name": null})).is_err());
        assert!(TaskPatch::from_body(&json!({"schedule": ""})).is_err());
    }

    #[test]
    fn a_non_utc_timezone_is_refused_instead_of_dropped() {
        assert!(require_utc_timezone(&json!({"timezone": "UTC"})).is_ok());
        assert!(require_utc_timezone(&json!({})).is_ok());
        let response = require_utc_timezone(&json!({"timezone": "Europe/Berlin"})).unwrap_err();
        assert_eq!(response.status(), axum::http::StatusCode::BAD_REQUEST);
    }
}
