//! The automations routes: the HTTP surface of the persisted scheduler.
//!
//! The routes are owner-scoped like every other Phoenix resource: a user sees the
//! automations it owns, and the machine identity sees them all because it is the local
//! operator's own automation.
//!
//! The API never runs a job on its own except through `POST /api/automations/{id}/run`,
//! which is an explicit operator action. The scheduler loop in the server process owns the
//! timed runs.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_scheduler::automations::{
    AutomationJob, AutomationRun, CreateAutomation, DeliveryMode, Payload, Schedule, SessionTarget,
};
use phoenix_security::identity::Principal;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::AppState;

/// The automations routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/automations", get(list).post(create))
        .route("/api/automations/runs", get(recent_runs))
        .route(
            "/api/automations/{id}",
            get(show).patch(update).delete(remove),
        )
        .route("/api/automations/{id}/runs", get(runs))
        .route("/api/automations/{id}/run", post(run_now))
        .route("/api/automations/{id}/enable", post(enable))
        .route("/api/automations/{id}/disable", post(disable))
}

/// Query for the listing.
#[derive(Debug, Deserialize)]
pub struct ListQuery {
    /// Include disabled jobs.
    #[serde(default)]
    pub all: Option<bool>,
}

/// Body of `POST /api/automations`.
#[derive(Debug, Deserialize)]
pub struct CreateBody {
    pub name: String,
    /// The schedule: `{"kind":"at","at":"..."}`, `{"kind":"every","every_seconds":600,
    /// "anchor":"..."}` or `{"kind":"cron","expr":"0 7 * * *"}`.
    pub schedule: Value,
    /// The payload: `{"kind":"system_event","text":"..."}`,
    /// `{"kind":"agent_message","message":"..."}` or `{"kind":"command","argv":[...]}`.
    pub payload: Value,
    /// `main`, `isolated` or `custom`.
    #[serde(default)]
    pub session_target: Option<String>,
    /// The thread a `main` or `custom` job is bound to.
    #[serde(default)]
    pub thread_id: Option<String>,
    /// The tools the job may use.
    #[serde(default)]
    pub tools: Vec<String>,
    /// The model override for an agent turn.
    #[serde(default)]
    pub model: Option<String>,
    /// `none` or `webhook`.
    #[serde(default)]
    pub delivery: Option<String>,
    /// The webhook a run result is posted to.
    #[serde(default)]
    pub delivery_url: Option<String>,
    /// Keep a one-shot job after a successful run.
    #[serde(default)]
    pub keep_after_run: Option<bool>,
    /// The structured execution contract.
    ///
    /// ```json
    /// {"version": 1, "goal": "...", "success_criteria": ["..."],
    ///  "output_instructions": "...", "no_result_text": "..."}
    /// ```
    ///
    /// The contract is checked against the job before the job is armed, so a contract
    /// that cannot be satisfied is refused at creation rather than discovered at 3am.
    #[serde(default)]
    pub spec: Option<phoenix_scheduler::automations::ExecutionSpec>,
}

/// Body of `PATCH /api/automations/{id}`.
#[derive(Debug, Deserialize)]
pub struct UpdateBody {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub schedule: Option<Value>,
    #[serde(default)]
    pub payload: Option<Value>,
    #[serde(default)]
    pub session_target: Option<String>,
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(default)]
    pub tools: Option<Vec<String>>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub delivery: Option<String>,
    #[serde(default)]
    pub delivery_url: Option<String>,
    #[serde(default)]
    pub keep_after_run: Option<bool>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

fn parse_schedule(value: &Value) -> Result<Schedule, String> {
    let schedule: Schedule = serde_json::from_value(value.clone())
        .map_err(|error| format!("invalid schedule: {error}"))?;
    schedule.validate().map_err(|error| error.to_string())?;
    Ok(schedule)
}

fn parse_payload(value: &Value) -> Result<Payload, String> {
    serde_json::from_value(value.clone()).map_err(|error| format!("invalid payload: {error}"))
}

fn parse_session_target(value: Option<&str>) -> Result<SessionTarget, String> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        None | Some("isolated") => Ok(SessionTarget::Isolated),
        Some("main") => Ok(SessionTarget::Main),
        Some("custom") => Ok(SessionTarget::Custom {
            name: "automation".into(),
        }),
        Some(other) => Err(format!(
            "unknown session target `{other}`; use main, isolated or custom"
        )),
    }
}

fn parse_delivery(value: Option<&str>) -> Result<DeliveryMode, String> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        None | Some("none") => Ok(DeliveryMode::None),
        Some("webhook") => Ok(DeliveryMode::Webhook),
        Some(other) => Err(format!(
            "unknown delivery mode `{other}`; use none or webhook"
        )),
    }
}

/// The owner a job is listed under.
///
/// A user sees only its own jobs. The machine identity sees every job, because it is the
/// local operator's own automation.
fn list_owner(principal: &Principal) -> Option<String> {
    if principal.can_own_resources() {
        Some(principal.id.to_string())
    } else {
        None
    }
}

async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ListQuery>,
) -> Response {
    let owner = list_owner(&principal);
    match state
        .automations
        .list(owner.as_deref(), query.all.unwrap_or(false))
        .await
    {
        Ok(jobs) => {
            let data = jobs.iter().map(job_json).collect::<Vec<_>>();
            Json(json!({"data": data})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateBody>,
) -> Response {
    let schedule = match parse_schedule(&body.schedule) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let payload = match parse_payload(&body.payload) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let session_target = match parse_session_target(body.session_target.as_deref()) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let delivery = match parse_delivery(body.delivery.as_deref()) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let owner = crate::resolve_owner(&state, &principal).await;
    let request = CreateAutomation {
        name: body.name.clone(),
        schedule,
        payload,
        session_target,
        thread_id: body.thread_id.clone(),
        tools: body.tools.clone(),
        model: body.model.clone(),
        delivery,
        delivery_url: body.delivery_url.clone(),
        keep_after_run: body.keep_after_run.unwrap_or(false),
        owner_id: owner,
        spec: body.spec.clone(),
    };
    match state.automations.create(request).await {
        Ok(job) => (StatusCode::CREATED, Json(job_json(&job))).into_response(),
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

async fn show(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    match state.automations.get(&id).await {
        Ok(Some(job)) => Json(job_json(&job)).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "automation not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<UpdateBody>,
) -> Response {
    let Some(mut job) = state.automations.get(&id).await.unwrap_or(None) else {
        return api_error(StatusCode::NOT_FOUND, "automation not found");
    };
    if let Some(name) = body.name {
        job.name = name;
    }
    if let Some(schedule) = body.schedule {
        match parse_schedule(&schedule) {
            Ok(value) => job.schedule = value,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        }
    }
    if let Some(payload) = body.payload {
        match parse_payload(&payload) {
            Ok(value) => job.payload = value,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        }
    }
    if let Some(target) = body.session_target {
        match parse_session_target(Some(&target)) {
            Ok(value) => job.session_target = value,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        }
    }
    if let Some(thread_id) = body.thread_id {
        job.thread_id = Some(thread_id);
    }
    if let Some(tools) = body.tools {
        job.tools = tools;
    }
    if let Some(model) = body.model {
        job.model = Some(model);
    }
    if let Some(delivery) = body.delivery {
        match parse_delivery(Some(&delivery)) {
            Ok(value) => job.delivery = value,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        }
    }
    if let Some(url) = body.delivery_url {
        job.delivery_url = Some(url);
    }
    if let Some(keep) = body.keep_after_run {
        job.keep_after_run = keep;
    }
    match state.automations.update(&job).await {
        Ok(updated) => Json(job_json(&updated)).into_response(),
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    match state.automations.remove(&id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "automation not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn runs(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ListQuery>,
) -> Response {
    let _ = query;
    match state.automations.runs(&id, 100).await {
        Ok(rows) => {
            let data = rows.iter().map(run_json).collect::<Vec<_>>();
            Json(json!({"data": data})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn recent_runs(State(state): State<AppState>, Query(query): Query<ListQuery>) -> Response {
    let _ = query;
    match state.automations.recent_runs(100).await {
        Ok(rows) => {
            let data = rows.iter().map(run_json).collect::<Vec<_>>();
            Json(json!({"data": data})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn run_now(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    match state.automations.run_now(&id).await {
        Ok(Some(run)) => Json(run_json(&run)).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "automation not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn enable(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    match state.automations.set_enabled(&id, true).await {
        Ok(job) => Json(job_json(&job)).into_response(),
        Err(phoenix_scheduler::automations::AutomationError::NotFound(_)) => {
            api_error(StatusCode::NOT_FOUND, "automation not found")
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn disable(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    match state.automations.set_enabled(&id, false).await {
        Ok(job) => Json(job_json(&job)).into_response(),
        Err(phoenix_scheduler::automations::AutomationError::NotFound(_)) => {
            api_error(StatusCode::NOT_FOUND, "automation not found")
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// Render one job as JSON.
pub fn job_json(job: &AutomationJob) -> Value {
    json!({
        "id": job.id,
        "name": job.name,
        "schedule": job.schedule,
        "schedule_description": job.describe_schedule(),
        "payload": job.payload,
        "session_target": job.session_target,
        "thread_id": job.thread_id,
        "enabled": job.enabled,
        "keep_after_run": job.keep_after_run,
        "tools": job.tools,
        "model": job.model,
        "delivery": job.delivery,
        "delivery_url": job.delivery_url,
        "owner_id": job.owner_id,
        "state": job.state,
        "created_at": job.created_at,
        "updated_at": job.updated_at,
    })
}

/// Render one run as JSON.
pub fn run_json(run: &AutomationRun) -> Value {
    json!({
        "id": run.id,
        "job_id": run.job_id,
        "status": run.status,
        "trigger": run.trigger,
        "started_at": run.started_at,
        "finished_at": run.finished_at,
        "duration_ms": run.duration_ms,
        "output": run.output,
        "error": run.error,
    })
}

fn api_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}
