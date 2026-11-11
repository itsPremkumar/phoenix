//! The scheduled-job routes.
//!
//! A job is a schedule, a prompt and a delivery target. These routes manage the jobs and
//! report what the scheduler has done with them. They never run a job directly: the
//! scheduler owns the dispatch, so a job started from here and a job started by the
//! clock take exactly the same path.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;

use phoenix_scheduler::cron::CronSchedule;
use phoenix_storage_surrealdb::{
    CronJobRow, CronJobUpdate, CronRepository, NewCronJob, StoreCronRepository,
};

use crate::{memory_owner_for_principal, AppState, Principal};

fn cron_repository(state: &AppState, principal: &Principal) -> std::sync::Arc<dyn CronRepository> {
    state
        .cron_repository
        .clone()
        .unwrap_or_else(|| {
            std::sync::Arc::new(StoreCronRepository::new(
                state.store.clone(),
                memory_owner_for_principal(principal),
            ))
        })
        .scoped_to(&memory_owner_for_principal(principal))
}

/// The scheduled-job routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/cron/jobs", get(list_jobs).post(create_job))
        .route("/api/cron/jobs/{job_id}", get(get_job).patch(update_job))
        .route("/api/cron/jobs/{job_id}", axum::routing::delete(delete_job))
        .route("/api/cron/jobs/{job_id}/run", post(run_now))
        .route("/api/cron/jobs/{job_id}/runs", get(list_runs))
        .route("/api/cron/status", get(status))
        .route("/api/cron/preview", get(preview))
}

/// The body of `POST /api/cron/jobs`.
#[derive(Debug, Deserialize)]
pub struct CreateJob {
    pub name: String,
    /// The five-field cron expression.
    pub expression: String,
    /// The IANA timezone the expression is evaluated in.
    #[serde(default)]
    pub timezone: Option<String>,
    pub prompt: String,
    /// `new` starts a fresh thread per run; `reuse` continues one thread.
    #[serde(default)]
    pub session_mode: Option<String>,
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub deliver_to: Option<String>,
    /// How many fire times to report back.
    #[serde(default)]
    pub upcoming: Option<usize>,
}

/// The body of `PATCH /api/cron/jobs/{job_id}`.
#[derive(Debug, Deserialize)]
pub struct UpdateJob {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub expression: Option<String>,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub prompt: Option<String>,
    #[serde(default)]
    pub session_mode: Option<String>,
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub deliver_to: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

/// The query of `GET /api/cron/preview`.
#[derive(Debug, Deserialize)]
pub struct PreviewQuery {
    pub expression: String,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub count: Option<usize>,
}

/// The JSON view of a job.
fn job_to_json(job: &CronJobRow) -> serde_json::Value {
    json!({
        "id": job.id,
        "owner_id": job.owner_id,
        "name": job.name,
        "expression": job.expression,
        "timezone": job.timezone,
        "prompt": job.prompt,
        "session_mode": job.session_mode,
        "model_id": job.model_id,
        "deliver_to": job.deliver_to,
        "enabled": job.enabled,
        "next_run_at": job.next_run_at,
        "last_run_at": job.last_run_at,
        "last_status": job.last_status,
        "last_error": job.last_error,
        "run_count": job.run_count,
        "created_at": job.created_at,
        "updated_at": job.updated_at,
    })
}

/// The default timezone. Phoenix schedules in UTC; operators convert on display.
fn default_timezone(_state: &AppState) -> String {
    "UTC".to_string()
}

async fn list_jobs(State(state): State<AppState>, principal: Principal) -> Response {
    let repository = cron_repository(&state, &principal);
    let jobs = match repository.list_cron_jobs(500).await {
        Ok(jobs) => jobs,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": error.to_string()})),
            )
                .into_response();
        }
    };
    Json(json!({
        "jobs": jobs.iter().map(job_to_json).collect::<Vec<_>>(),
        "count": jobs.len(),
    }))
    .into_response()
}

async fn get_job(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    match cron_repository(&state, &principal)
        .get_cron_job(&job_id)
        .await
    {
        Ok(Some(job)) => Json(job_to_json(&job)).into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "no such scheduled job"})),
        )
            .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

async fn create_job(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateJob>,
) -> Response {
    let timezone = body
        .timezone
        .clone()
        .unwrap_or_else(|| default_timezone(&state));
    let schedule = match CronSchedule::parse(&body.expression, &timezone) {
        Ok(schedule) => schedule,
        Err(error) => {
            let mut payload = json!({"error": error.to_string()});
            if let Some(hint) = error.hint() {
                payload["hint"] = json!(hint);
            }
            return (StatusCode::BAD_REQUEST, Json(payload)).into_response();
        }
    };
    let count = body.upcoming.unwrap_or(3).clamp(1, 10);
    let upcoming = schedule.upcoming_local(Utc::now(), count);
    let next_run_at = schedule.next_after(Utc::now()).map(|at| at.to_rfc3339());

    let job = match cron_repository(&state, &principal)
        .create_cron_job(NewCronJob {
            name: body.name.trim().to_string(),
            expression: body.expression.trim().to_string(),
            timezone,
            prompt: body.prompt.clone(),
            session_mode: body.session_mode.clone().unwrap_or_else(|| "new".into()),
            model_id: body.model_id.clone(),
            deliver_to: body.deliver_to.clone(),
            next_run_at,
            ..NewCronJob::default()
        })
        .await
    {
        Ok(job) => job,
        Err(error) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": error.to_string()})),
            )
                .into_response();
        }
    };
    (
        StatusCode::CREATED,
        Json(json!({"job": job_to_json(&job), "upcoming": upcoming})),
    )
        .into_response()
}

async fn update_job(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
    Json(body): Json<UpdateJob>,
) -> Response {
    let repository = cron_repository(&state, &principal);
    let existing = match repository.get_cron_job(&job_id).await {
        Ok(Some(job)) => job,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "no such scheduled job"})),
            )
                .into_response();
        }
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": error.to_string()})),
            )
                .into_response();
        }
    };
    let mut update = CronJobUpdate {
        name: body.name.clone(),
        expression: body.expression.clone(),
        timezone: body.timezone.clone(),
        prompt: body.prompt.clone(),
        model_id: body.model_id.clone(),
        deliver_to: body.deliver_to.clone(),
        enabled: body.enabled,
        ..CronJobUpdate::default()
    };
    if let Some(session_mode) = body.session_mode.clone() {
        update.session_mode = Some(session_mode);
    }
    // A new expression means a new schedule, so the next fire time has to be recomputed.
    if let Some(expression) = body.expression.as_deref() {
        let timezone = body
            .timezone
            .clone()
            .unwrap_or_else(|| existing.timezone.clone());
        match CronSchedule::parse(expression, &timezone) {
            Ok(schedule) => {
                update.next_run_at =
                    Some(schedule.next_after(Utc::now()).map(|at| at.to_rfc3339()));
            }
            Err(error) => {
                let mut payload = json!({"error": error.to_string()});
                if let Some(hint) = error.hint() {
                    payload["hint"] = json!(hint);
                }
                return (StatusCode::BAD_REQUEST, Json(payload)).into_response();
            }
        }
    }
    match repository.update_cron_job(&job_id, update).await {
        Ok(job) => Json(json!({"job": job_to_json(&job)})).into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

async fn delete_job(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    match cron_repository(&state, &principal)
        .delete_cron_job(&job_id)
        .await
    {
        Ok(true) => Json(json!({"deleted": job_id})).into_response(),
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "no such scheduled job"})),
        )
            .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

/// Mark a job so the scheduler runs it on its next tick.
async fn run_now(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    let repository = cron_repository(&state, &principal);
    let job = match repository.get_cron_job(&job_id).await {
        Ok(Some(job)) => job,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "no such scheduled job"})),
            )
                .into_response();
        }
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": error.to_string()})),
            )
                .into_response();
        }
    };
    let next = CronSchedule::parse(&job.expression, &job.timezone)
        .ok()
        .and_then(|schedule| schedule.next_after(Utc::now()))
        .map(|at| at.to_rfc3339());
    match repository
        .update_cron_job(
            &job_id,
            CronJobUpdate {
                next_run_at: Some(next),
                ..CronJobUpdate::default()
            },
        )
        .await
    {
        Ok(job) => Json(json!({
            "job": job_to_json(&job),
            "note": "the scheduler runs the job on its next tick",
        }))
        .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

async fn list_runs(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    match cron_repository(&state, &principal)
        .list_cron_runs(&job_id, 100)
        .await
    {
        Ok(runs) => Json(json!({
            "runs": runs.iter().map(|run| json!({
                "id": run.id,
                "job_id": run.job_id,
                "thread_id": run.thread_id,
                "run_id": run.run_id,
                "status": run.status,
                "error": run.error,
                "started_at": run.started_at,
                "ended_at": run.ended_at,
            })).collect::<Vec<_>>(),
            "count": runs.len(),
        }))
        .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

/// Report what the scheduler is doing.
async fn status(State(state): State<AppState>, principal: Principal) -> Response {
    let jobs = cron_repository(&state, &principal)
        .list_cron_jobs(500)
        .await
        .unwrap_or_default();
    let enabled = jobs.iter().filter(|job| job.enabled).count();
    let failing = jobs
        .iter()
        .filter(|job| job.last_status.as_deref() == Some("failed"))
        .count();
    Json(json!({
        "tick_seconds": state.config.scheduler.tick_seconds,
        "max_parallel_jobs": state.config.scheduler.max_parallel_jobs,
        "catch_up_missed": state.config.scheduler.catch_up_missed,
        "catch_up_grace_seconds": state.config.scheduler.catch_up_grace_seconds,
        "inactivity_timeout_seconds": state.config.scheduler.inactivity_timeout_seconds,
        "jobs": jobs.len(),
        "enabled_jobs": enabled,
        "failing_jobs": failing,
    }))
    .into_response()
}

/// Show when a schedule fires, without creating a job.
async fn preview(State(state): State<AppState>, Query(query): Query<PreviewQuery>) -> Response {
    let timezone = query
        .timezone
        .clone()
        .unwrap_or_else(|| default_timezone(&state));
    let count = query.count.unwrap_or(3).clamp(1, 10);
    match CronSchedule::parse(&query.expression, &timezone) {
        Ok(schedule) => {
            let upcoming = schedule.upcoming_local(Utc::now(), count);
            Json(json!({
                "expression": query.expression,
                "timezone": timezone,
                "satisfiable": !upcoming.is_empty(),
                "upcoming": upcoming,
            }))
            .into_response()
        }
        Err(error) => {
            let mut payload = json!({"error": error.to_string()});
            if let Some(hint) = error.hint() {
                payload["hint"] = json!(hint);
            }
            (StatusCode::BAD_REQUEST, Json(payload)).into_response()
        }
    }
}
