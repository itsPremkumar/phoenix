use std::str::FromStr;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{header, request::Parts, HeaderMap, StatusCode};
use axum::response::{
    sse::{Event, KeepAlive},
    IntoResponse, Response, Sse,
};
use axum::routing::get;
use axum::{Json, Router};
use phoenix_core::{ApprovalId, PhoenixError, RunId, TaskId, ThreadId};
use phoenix_models::PublicDiagnostic;
use phoenix_security::identity::{Action, Permission, Principal, Resource};
use phoenix_storage_surrealdb::{
    EventRow, OwnedResource, Ownership, OwnershipRepository, RunRepository, RunRow,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::AppState;

fn run_repository(state: &AppState, principal: &Principal) -> std::sync::Arc<dyn RunRepository> {
    state
        .run_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&crate::memory_owner_for_principal(principal))
}

fn task_repository(
    state: &AppState,
    principal: &Principal,
) -> std::sync::Arc<dyn phoenix_storage_surrealdb::TaskRepository> {
    state
        .task_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&crate::memory_owner_for_principal(principal))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/runs/{run_id}/chat/events/stream", get(events))
        .route("/api/runs/{run_id}/inspector", get(inspect))
        .route("/api/approvals/{approval_id}", get(get_approval))
        .route(
            "/api/approvals/{approval_id}/resume/async",
            axum::routing::post(resume),
        )
        .route(
            "/api/goals/{goal_id}/tasks/{task_id}/inspection",
            get(inspect_task),
        )
}

/// Historical `routes::browser::require_permission` path. The implementation
/// is the kernel's shared auth helper: identical guard and identical
/// `phoenix_error` mapping, so all 403/503 bodies and sentences are unchanged.
pub use phoenix_api_kernel::require_permission;

pub fn origin_allowed(state: &AppState, parts: &Parts) -> bool {
    crate::http_security::origin_allowed(&state.config.server, &parts.headers, true)
}

/// Exact body contract of the browser diagnostic mapper. Kept as a pure
/// function so its keys and sentences can be characterized without building an
/// `AppState`. No kernel `ErrorProfile` emits this shape (it has both `detail`
/// and `diagnostic`), so this mapper is intentionally not rewired.
fn diagnostic_body(diagnostic: &PublicDiagnostic, unimplemented: bool) -> Value {
    let mut body = json!({"detail": diagnostic.message, "diagnostic": diagnostic});
    if unimplemented {
        body["unimplemented"] = json!(true);
    }
    body
}

pub(crate) fn diagnostic_error(state: &AppState, error: PhoenixError) -> Response {
    let diagnostic = PublicDiagnostic::from_error(&error, &state.agent.browser_redactor());
    // A facade that has no typed repository is an unimplemented operation,
    // not a server fault. Map it to an honest 501 instead of a misleading 500
    // (or a 503 that reads as a transient outage).
    let unimplemented = matches!(&error, PhoenixError::Unavailable(_));
    let status = match &error {
        PhoenixError::Invalid(_) => StatusCode::BAD_REQUEST,
        PhoenixError::NotFound { .. } => StatusCode::NOT_FOUND,
        PhoenixError::PermissionDenied(_) | PhoenixError::ApprovalRequired { .. } => {
            StatusCode::FORBIDDEN
        }
        PhoenixError::Unavailable(_) => StatusCode::NOT_IMPLEMENTED,
        PhoenixError::Config(_) => StatusCode::SERVICE_UNAVAILABLE,
        PhoenixError::RateLimited { .. } | PhoenixError::BudgetExhausted(_) => {
            StatusCode::TOO_MANY_REQUESTS
        }
        PhoenixError::Provider { .. } | PhoenixError::Timeout(_) => StatusCode::BAD_GATEWAY,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    let mut body = diagnostic_body(&diagnostic, unimplemented);
    let mut response = (status, Json(body)).into_response();
    if let PhoenixError::RateLimited {
        provider,
        retry_after_ms,
    } = error
    {
        if provider == "gateway_run_capacity_exhausted" {
            let retry_after_seconds = retry_after_ms.saturating_add(999) / 1_000;
            if let Ok(value) = axum::http::HeaderValue::from_str(&retry_after_seconds.to_string()) {
                response.headers_mut().insert(header::RETRY_AFTER, value);
            }
        }
    }
    response
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartRun {
    pub run_id: RunId,
    pub content: String,
    pub model: Option<String>,
}

pub async fn start_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_thread): Path<String>,
    Json(input): Json<StartRun>,
) -> Response {
    if let Err(response) = require_permission(&state, &principal, Resource::Runs, Action::Execute) {
        return response;
    }
    let thread = match ThreadId::from_str(&raw_thread) {
        Ok(thread) => thread,
        Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid thread id"),
    };
    let run = input.run_id;
    match state
        .agent
        .start_browser_run(run, thread, input.content, input.model)
        .await
    {
        Ok(created) => (
            StatusCode::ACCEPTED,
            Json(json!({
                "run_id":run, "thread_id":thread, "created":created,
                "events_url":format!("/api/runs/{run}/chat/events/stream"),
                "inspector_url":format!("/api/runs/{run}/inspector"),
            })),
        )
            .into_response(),
        Err(error) => diagnostic_error(&state, error),
    }
}

pub(crate) async fn visible_thread(
    state: &AppState,
    principal: &Principal,
    id: &str,
) -> Result<bool, PhoenixError> {
    if !principal.can_own_resources() {
        return Ok(true);
    }
    Ok(matches!(
        state
            .ownership_repository
            .check_ownership(OwnedResource::Threads, id, principal)
            .await?,
        Ownership::Owned
    ))
}

pub(crate) async fn checked_run(
    state: &AppState,
    principal: &Principal,
    id: RunId,
) -> Result<RunRow, Response> {
    require_permission(state, principal, Resource::Runs, Action::Read)?;
    let run = run_repository(state, principal)
        .get_run(id)
        .await
        .map_err(|error| diagnostic_error(state, error))?
        .ok_or_else(|| crate::api_error(StatusCode::NOT_FOUND, "run not found"))?;
    if !visible_thread(state, principal, &run.thread_id)
        .await
        .map_err(|error| diagnostic_error(state, error))?
    {
        return Err(crate::api_error(
            StatusCode::FORBIDDEN,
            "this run belongs to another account",
        ));
    }
    Ok(run)
}

pub(crate) fn event_json(row: EventRow) -> Value {
    json!({"id":row.id, "run_id":row.run_id, "seq":row.seq, "kind":row.kind,
        "severity":row.severity, "message":row.message,
        "payload":serde_json::from_str::<Value>(&row.payload).unwrap_or(Value::Null), "created_at":row.created_at})
}

fn run_json(run: &RunRow) -> Value {
    json!({"id":run.id, "thread_id":run.thread_id, "state":run.state, "model":run.model,
        "output":run.output, "error":run.error, "failure_class":run.failure_class,
        "steps":run.steps, "tokens_in":run.tokens_in, "tokens_out":run.tokens_out,
        "cost_micros":run.cost_micros, "cancel_requested":run.cancel_requested,
        "created_at":run.created_at, "started_at":run.started_at, "ended_at":run.ended_at})
}

#[derive(Deserialize, Default)]
struct EventQuery {
    cursor: Option<i64>,
}

async fn events(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw): Path<String>,
    headers: HeaderMap,
    Query(query): Query<EventQuery>,
) -> Response {
    let run = match raw.parse::<RunId>() {
        Ok(id) => id,
        Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    if let Err(response) = checked_run(&state, &principal, run).await {
        return response;
    }
    let cursor = match headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
    {
        Some(raw) => match raw.parse::<i64>() {
            Ok(value) => value,
            Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid event cursor"),
        },
        None => query.cursor.unwrap_or(0),
    };
    let repository = run_repository(&state, &principal);
    let latest = match repository.latest_event_seq(run).await {
        Ok(seq) => seq,
        Err(error) => return diagnostic_error(&state, error),
    };
    if cursor < 0 || cursor > latest {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "event cursor is outside this run's history",
        );
    }
    // The stream deadline is config-driven (the same agent request timeout the
    // model turn uses). Without it, a run wedged in `running` holds the SSE
    // connection open forever with no terminal frame.
    let stream_deadline = tokio::time::Instant::now()
        + std::time::Duration::from_secs(state.config.agent.request_timeout_seconds.max(1));
    let stream = async_stream::stream! {
        let mut cursor = cursor;
        let mut segment_id: Option<String> = None;
        let mut observed_close = false;
        'stream: loop {
            let rows = tokio::select! {
                _ = tokio::time::sleep_until(stream_deadline) => {
                    yield Ok(Event::default().event("error").data(json!({"message":"run observation deadline exceeded before a terminal state; reconnect with the last event ID","last_seq":cursor,"reconnect":true}).to_string()));
                    break 'stream;
                }
                result = repository.list_events_after(run, cursor, 128) => {
                    match result {
                        Ok(rows) => rows,
                        Err(error) => {
                            let message = PublicDiagnostic::from_error(&error, &state.agent.browser_redactor()).message;
                            yield Ok(Event::default().event("error").data(json!({"message":message,"last_seq":cursor,"reconnect":true}).to_string()));
                            break 'stream;
                        }
                    }
                }
            };
            let empty = rows.is_empty();
            for row in rows {
                cursor = row.seq;
                let payload: Value = serde_json::from_str(&row.payload).unwrap_or(Value::Null);
                if matches!(row.kind.as_str(), "chat.accepted" | "chat.resuming") {
                    segment_id = payload["segment_id"].as_str().map(str::to_owned);
                    observed_close = false;
                }
                if row.kind == "chat.closed" && segment_id.as_deref() == payload["segment_id"].as_str() { observed_close = true; }
                if row.kind == "run.recovered" { observed_close = true; }
                let data = state.agent.browser_redactor().redact_json(&event_json(row));
                yield Ok::<Event, std::convert::Infallible>(Event::default().event("run-event").id(cursor.to_string()).json_data(data).unwrap());
            }
            let run_row = match repository.get_run(run).await {
                Ok(row) => row,
                Err(error) => {
                    let message = PublicDiagnostic::from_error(&error, &state.agent.browser_redactor()).message;
                    yield Ok(Event::default().event("error").data(json!({"message":message,"last_seq":cursor,"reconnect":true}).to_string()));
                    break 'stream;
                }
            };
            let Some(row) = run_row else {
                yield Ok(Event::default().event("error").data(json!({"message":"Run observation unavailable; reconnect to the same run","last_seq":cursor,"reconnect":true}).to_string()));
                break 'stream;
            };
            let terminal = matches!(row.state.as_str(), "completed" | "failed" | "cancelled");
            let parked = row.state == "awaiting_approval";
            let closed = if observed_close { true } else {
                let closed = match repository.latest_event_kind(run, "chat.closed").await {
                    Ok(value) => value,
                    Err(error) => {
                        let message = PublicDiagnostic::from_error(&error, &state.agent.browser_redactor()).message;
                        yield Ok(Event::default().event("error").data(json!({"message":message,"last_seq":cursor,"reconnect":true}).to_string()));
                        break 'stream;
                    }
                };
                let recovered = match repository.latest_event_kind(run, "run.recovered").await {
                    Ok(value) => value,
                    Err(error) => {
                        let message = PublicDiagnostic::from_error(&error, &state.agent.browser_redactor()).message;
                        yield Ok(Event::default().event("error").data(json!({"message":message,"last_seq":cursor,"reconnect":true}).to_string()));
                        break 'stream;
                    }
                };
                let accepted = match repository.latest_event_kind(run, "chat.accepted").await {
                    Ok(value) => value,
                    Err(error) => {
                        let message = PublicDiagnostic::from_error(&error, &state.agent.browser_redactor()).message;
                        yield Ok(Event::default().event("error").data(json!({"message":message,"last_seq":cursor,"reconnect":true}).to_string()));
                        break 'stream;
                    }
                };
                let resumed = match repository.latest_event_kind(run, "chat.resuming").await {
                    Ok(value) => value,
                    Err(error) => {
                        let message = PublicDiagnostic::from_error(&error, &state.agent.browser_redactor()).message;
                        yield Ok(Event::default().event("error").data(json!({"message":message,"last_seq":cursor,"reconnect":true}).to_string()));
                        break 'stream;
                    }
                };
                let segment = accepted.iter().chain(resumed.iter()).max_by_key(|event| event.seq);
                let segment_start = segment.map(|event| event.seq).unwrap_or(0);
                let expected_segment = segment.and_then(|event| serde_json::from_str::<Value>(&event.payload).ok())
                    .and_then(|payload| payload["segment_id"].as_str().map(str::to_owned));
                closed.iter().any(|event| event.seq <= cursor && event.seq > segment_start
                    && serde_json::from_str::<Value>(&event.payload).ok().and_then(|payload| payload["segment_id"].as_str().map(str::to_owned)) == expected_segment)
                    || recovered.is_some_and(|event| event.seq <= cursor && event.seq > segment_start)
                    || (segment_start == 0 && terminal)
            };
            let latest = match repository.latest_event_seq(run).await {
                Ok(seq) => seq,
                Err(error) => {
                    let message = PublicDiagnostic::from_error(&error, &state.agent.browser_redactor()).message;
                    yield Ok(Event::default().event("error").data(json!({"message":message,"last_seq":cursor,"reconnect":true}).to_string()));
                    break 'stream;
                }
            };
            if cursor >= latest && closed && (terminal || parked) {
                let state = state.agent.browser_redactor().redact_json(&run_json(&row));
                yield Ok(Event::default().event("run-state").json_data(state).unwrap());
                break 'stream;
            }
            if empty { tokio::time::sleep(Duration::from_millis(120)).await; }
        }
    };
    let mut response = Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(10)))
        .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-cache".parse().unwrap());
    response
        .headers_mut()
        .insert("x-accel-buffering", "no".parse().unwrap());
    response
}

async fn inspect(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw): Path<String>,
) -> Response {
    let id = match raw.parse::<RunId>() {
        Ok(id) => id,
        Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    let run = match checked_run(&state, &principal, id).await {
        Ok(row) => row,
        Err(response) => return response,
    };
    let repository = run_repository(&state, &principal);
    let tasks = task_repository(&state, &principal);
    let result: Result<Value, PhoenixError> = async {
        let mut cursor = 0;
        let mut events = Vec::new();
        for _ in 0..16 {
            let rows = repository.list_events_after(id, cursor, 128).await?;
            if rows.is_empty() { break; }
            for row in rows { cursor = row.seq; events.push(event_json(row)); }
        }
        let diff = repository.latest_event_kind(id, "turn.diff").await?
            .and_then(|row| serde_json::from_str::<Value>(&row.payload).ok());
        let diagnostic = repository.latest_event_kind(id, "chat.error").await?
            .and_then(|row| serde_json::from_str::<Value>(&row.payload).ok());
        let verification = match tasks.task_for_run(id).await? {
            Some(task) => task_inspection(tasks.as_ref(), task).await?,
            None => json!({"status":"not_requested", "verified":false,
                "message":"This chat run has no task acceptance criteria. A completed reply is not independent verification."}),
        };
        Ok(json!({"run":run_json(&run), "events":events, "cursor":cursor,
            "truncated":repository.latest_event_seq(id).await? > cursor,
            "diff":diff, "diagnostic":diagnostic, "verification":verification}))
    }.await;
    match result {
        Ok(value) => Json(state.agent.browser_redactor().redact_json(&value)).into_response(),
        Err(error) => diagnostic_error(&state, error),
    }
}

#[derive(Deserialize, Default)]
pub struct ApprovalQuery {
    run_id: Option<String>,
}

pub async fn approvals(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ApprovalQuery>,
) -> Response {
    if let Err(response) = require_permission(&state, &principal, Resource::Approvals, Action::Read)
    {
        return response;
    }
    let repository = state
        .approval_repository
        .scoped_to(&crate::memory_owner_for_principal(&principal));
    let rows = match repository.list_pending_approvals(200).await {
        Ok(rows) => rows,
        Err(error) => return diagnostic_error(&state, error),
    };
    let mut visible = Vec::new();
    for row in rows {
        if query.run_id.as_ref().is_some_and(|id| *id != row.run_id) {
            continue;
        }
        let Some(thread) = row.thread_id.as_deref() else {
            continue;
        };
        match visible_thread(&state, &principal, thread).await {
            Ok(true) => visible.push(crate::approval_json(row)),
            Ok(false) => {}
            Err(error) => return diagnostic_error(&state, error),
        }
    }
    Json(json!({"data":visible})).into_response()
}

async fn get_approval(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw): Path<String>,
) -> Response {
    if let Err(response) = require_permission(&state, &principal, Resource::Approvals, Action::Read)
    {
        return response;
    }
    let id = match raw.parse::<ApprovalId>() {
        Ok(id) => id,
        Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid approval id"),
    };
    let repository = state
        .approval_repository
        .scoped_to(&crate::memory_owner_for_principal(&principal));
    match repository.get_approval(&id.to_string()).await {
        Ok(Some(row)) => {
            let mut value = crate::approval_json(row.clone());
            let arguments = row
                .args_json
                .as_deref()
                .and_then(|raw| serde_json::from_str::<Value>(raw).ok());
            value["arguments"] = arguments
                .as_ref()
                .map(|args| state.agent.browser_redactor().redact_json(args))
                .unwrap_or(Value::Null);
            value["consequence"] = state
                .tools
                .specs()
                .iter()
                .find(|tool| tool.name == row.tool)
                .and_then(|tool| {
                    arguments
                        .as_ref()
                        .map(|args| phoenix_security::analyze(&row.tool, tool.risk, args))
                })
                .and_then(|consequence| serde_json::to_value(consequence).ok())
                .unwrap_or(Value::Null);
            Json(state.agent.browser_redactor().redact_json(&value)).into_response()
        }
        Ok(None) => crate::api_error(StatusCode::NOT_FOUND, "approval not found"),
        Err(error) => diagnostic_error(&state, error),
    }
}

async fn resume(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw): Path<String>,
) -> Response {
    if let Err(response) =
        require_permission(&state, &principal, Resource::Approvals, Action::Execute)
    {
        return response;
    }
    let id = match raw.parse::<ApprovalId>() {
        Ok(id) => id,
        Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid approval id"),
    };
    if let Err(response) = require_permission(&state, &principal, Resource::Runs, Action::Execute) {
        return response;
    }
    let agent = state
        .agent
        .clone()
        .with_memory_owner(&crate::memory_owner_for_principal(&principal));
    match agent.resume_browser_approval(id).await {
        Ok((run_id, resumed)) => (
            StatusCode::ACCEPTED,
            Json(json!({"run_id":run_id,"resumed":resumed,
            "events_url":format!("/api/runs/{run_id}/chat/events/stream")})),
        )
            .into_response(),
        Err(error) => diagnostic_error(&state, error),
    }
}

async fn task_inspection(
    repository: &dyn phoenix_storage_surrealdb::TaskRepository,
    task: phoenix_storage_surrealdb::TaskRow,
) -> Result<Value, PhoenixError> {
    let id = task
        .id
        .parse::<TaskId>()
        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
    let events = repository.list_task_events(id, 200).await?;
    let mut report = Value::Null;
    let mut status = "unverified";
    let mut history = Vec::new();
    for event in events {
        let detail: Value = serde_json::from_str(&event.detail).unwrap_or(Value::Null);
        match event.kind.as_str() {
            "task.awaiting_verification" => {
                report = detail["verification_report"].clone();
                status = "awaiting_review";
            }
            "task.completed" if !detail["verification_evidence"].is_null() => {
                report = detail["verification_evidence"].clone();
                status = "evidence_verified";
            }
            "task.review_resolved" => {
                status = if detail["decision"] == "accept" {
                    "operator_accepted"
                } else {
                    "operator_rejected"
                };
                report = detail.clone();
            }
            _ => {}
        }
        history.push(json!({"kind":event.kind,"seq":event.seq,"detail":detail,"created_at":event.created_at}));
    }
    if task.state != "completed" && status == "evidence_verified" {
        status = "unverified";
    }
    Ok(
        json!({"task_id":task.id,"goal_id":task.goal_id,"title":task.title,"state":task.state,
        "status":status,"verified":status == "evidence_verified" && task.state == "completed",
        "acceptance":task.acceptance,"result":task.result,"error":task.error,"report":report,"history":history,
        "run_ids":repository.list_task_run_ids(id).await?}),
    )
}

async fn inspect_task(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_goal, raw_task)): Path<(String, String)>,
) -> Response {
    if let Err(response) = require_permission(&state, &principal, Resource::Tasks, Action::Read) {
        return response;
    }
    let (_, task) = match crate::parse_goal_task_ids(&raw_goal, &raw_task) {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    let repository = task_repository(&state, &principal);
    let row = match repository.get_task(task).await {
        Ok(Some(row)) if row.goal_id == raw_goal => row,
        Ok(_) => return crate::api_error(StatusCode::NOT_FOUND, "task not found"),
        Err(error) => return diagnostic_error(&state, error),
    };
    match task_inspection(repository.as_ref(), row).await {
        Ok(value) => Json(state.agent.browser_redactor().redact_json(&value)).into_response(),
        Err(error) => diagnostic_error(&state, error),
    }
}

#[cfg(test)]
mod diagnostic_contract_tests {
    use super::*;
    use phoenix_api_kernel::{error_body, ErrorProfile};

    fn sample_diagnostic() -> PublicDiagnostic {
        PublicDiagnostic {
            code: "browser_unavailable",
            message: "browser capability is not configured".into(),
            remediation: "enable the browser plugin",
            retryable: false,
            provider: None,
            upstream_status: None,
            request_id: None,
            retry_after_ms: None,
        }
    }

    #[test]
    fn diagnostic_body_preserves_exact_keys_and_sentence() {
        let diagnostic = sample_diagnostic();
        let body = diagnostic_body(&diagnostic, false);
        let mut keys = body
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        keys.sort();
        assert_eq!(keys, vec!["detail", "diagnostic"]);
        assert_eq!(
            body["detail"],
            json!("browser capability is not configured")
        );

        let body = diagnostic_body(&diagnostic, true);
        let mut keys = body
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        keys.sort();
        assert_eq!(keys, vec!["detail", "diagnostic", "unimplemented"]);
        assert_eq!(body["unimplemented"], json!(true));
    }

    #[test]
    fn no_error_profile_reproduces_the_browser_diagnostic_shape() {
        let diagnostic = sample_diagnostic();
        let body = diagnostic_body(&diagnostic, false);
        for profile in [
            ErrorProfile::Main,
            ErrorProfile::RouteFamily,
            ErrorProfile::Graph,
            ErrorProfile::Parity,
            ErrorProfile::Browser,
            ErrorProfile::Autopilot,
            ErrorProfile::SurrealRequired,
            ErrorProfile::SurrealUnavailable,
        ] {
            assert_ne!(
                error_body(profile, "browser capability is not configured"),
                body,
                "profile {profile:?} would change the browser diagnostic wire shape"
            );
        }
    }

    /// The deleted local helper's path still resolves to the kernel helper.
    #[test]
    fn require_permission_reexport_path_resolves() {
        let check: fn(&AppState, &Principal, Resource, Action) -> Result<(), Response> =
            require_permission;
        let _ = check;
    }
}
