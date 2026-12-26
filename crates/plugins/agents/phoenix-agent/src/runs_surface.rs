use std::{str::FromStr, sync::Arc};

use async_trait::async_trait;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::{
    extract::{Path, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Extension, Json, Router,
};
use phoenix_core::{NodeFailureClass, RunId};
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_security::identity::{Action, Permission, Principal, RbacPolicy, Resource};
use phoenix_storage_surrealdb::{
    ChildRunActivity, ConversationRepository, EventRow, MessageRow, RunRepository, RunRow,
    ToolInvocationRow, ToolLedgerRepository,
};
use serde_json::{json, Value};

/// Fail-safe default for how long an event stream may stay open for a run
/// that never reaches a terminal state. It is deliberately finite: a
/// permanently `running` run must not hold an SSE connection forever.
pub const DEFAULT_RUN_EVENTS_STREAM_DEADLINE: std::time::Duration =
    std::time::Duration::from_secs(900);

fn normalized_stream_deadline(deadline: std::time::Duration) -> std::time::Duration {
    if deadline.is_zero() {
        return DEFAULT_RUN_EVENTS_STREAM_DEADLINE;
    }
    deadline
}

pub fn owner_scope_for_principal(principal: &Principal) -> String {
    if principal.can_own_resources() {
        principal.id.to_string()
    } else {
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE.to_string()
    }
}

pub fn message_json(row: MessageRow) -> Value {
    let parts: Value = serde_json::from_str(&row.parts).unwrap_or(Value::Null);
    let tool_calls: Value = row
        .tool_calls
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .unwrap_or_else(|| Value::Array(Vec::new()));
    json!({"id":row.id,"thread_id":row.thread_id,"role":row.role,"parts":parts,"tool_calls":tool_calls,"tool_call_id":row.tool_call_id,"name":row.name,"created_at":row.created_at,"run_id":row.run_id})
}

pub fn active_runs_response(rows: Vec<RunRow>) -> Response {
    Json(json!({"data":rows.into_iter()
        .map(|run| json!({
            "id":run.id,"thread_id":run.thread_id,"state":run.state,
            "created_at":run.created_at,"started_at":run.started_at,
            "cancel_requested":run.cancel_requested,
        }))
        .collect::<Vec<_>>()}))
    .into_response()
}

pub fn run_detail_response(run: Option<RunRow>) -> Response {
    let Some(run) = run else {
        return surface_error(StatusCode::NOT_FOUND, "run not found");
    };
    Json(json!({
        "id":run.id,"thread_id":run.thread_id,"agent_id":run.agent_id,"state":run.state,"model":run.model,
        "created_at":run.created_at,"started_at":run.started_at,"ended_at":run.ended_at,
        "steps":run.steps,"tokens_in":run.tokens_in,"tokens_out":run.tokens_out,
        "cost_micros":run.cost_micros,"error":run.error,
        "failure_class":run.failure_class,
        "failure_rule":run.failure_class.as_deref().and_then(NodeFailureClass::parse).map(|class| class.rule()),
    }))
    .into_response()
}

pub fn run_messages_response(rows: Vec<MessageRow>) -> Response {
    Json(json!({"data":rows.into_iter().map(message_json).collect::<Vec<_>>()})).into_response()
}

pub fn child_runs_response(children: Vec<ChildRunActivity>) -> Response {
    Json(json!({"data":children.into_iter().map(|activity| {
        let run = activity.run;
        let progress = activity
            .latest_progress_payload
            .as_deref()
            .and_then(|payload| serde_json::from_str::<Value>(payload).ok())
            .and_then(|payload| {
                payload.get("note").and_then(Value::as_str).map(str::to_owned)
            });
        json!({
            "id":run.id,"parent_run_id":run.parent_run_id,"thread_id":run.thread_id,
            "agent_id":run.agent_id,"state":run.state,"model":run.model,
            "input":run.input,"output":run.output,"error":run.error,
            "created_at":run.created_at,"started_at":run.started_at,"ended_at":run.ended_at,
            "steps":run.steps,"tokens_in":run.tokens_in,"tokens_out":run.tokens_out,
            "cost_micros":run.cost_micros,
            "latest_progress":progress,"latest_progress_at":activity.latest_progress_at,
        })
    }).collect::<Vec<_>>()}))
    .into_response()
}

pub fn run_events_response(events: Vec<EventRow>) -> Response {
    Json(json!({"data":events.into_iter().map(event_json).collect::<Vec<_>>()})).into_response()
}

pub fn run_tool_invocations_response(
    run_id: RunId,
    invocations: Vec<ToolInvocationRow>,
) -> Response {
    Json(json!({
        "run_id": run_id.to_string(),
        "data": invocations.into_iter().map(|invocation| json!({
            "id": invocation.id,
            "call_id": invocation.call_id,
            "tool": invocation.tool,
            "args_digest": invocation.args_digest,
            "retry_safe": invocation.retry_safe,
            "status": invocation.status.as_str(),
            "started_at": invocation.started_at,
            "finished_at": invocation.finished_at,
        })).collect::<Vec<_>>(),
    }))
    .into_response()
}

fn event_json(event: EventRow) -> Value {
    // `Value::Null` would be indistinguishable from a valid JSON null payload.
    // A corrupt durable payload is disclosed as such instead of being reported
    // as a measured event body.
    let payload = match serde_json::from_str::<Value>(&event.payload) {
        Ok(payload) => payload,
        Err(error) => json!({"unparseable": true, "error": error.to_string()}),
    };
    json!({"id":event.id,"run_id":event.run_id,"seq":event.seq,"kind":event.kind,
        "severity":event.severity,"message":event.message,"payload":payload,"created_at":event.created_at})
}

/// The SSE event id of the run event stream: `<run_id>:<seq>`.
///
/// The run identity is part of the id on purpose. A cursor is only meaningful
/// for the run whose journal produced it; a bare sequence number from another
/// run would silently skip this run's events.
fn run_event_stream_id(run_id: RunId, seq: i64) -> String {
    format!("{run_id}:{seq}")
}

/// Parse a resume cursor (`Last-Event-ID` or `X-Phoenix-Event-Cursor`).
///
/// Accepts only the `<run_id>:<seq>` form emitted by [`run_event_stream_id`],
/// and only for the run being observed. Anything else is a client error: a
/// malformed value, a negative sequence, or a cursor bound to a different run.
fn parse_run_event_cursor(run_id: RunId, value: &str) -> Result<i64, Response> {
    let parsed = value.rsplit_once(':').and_then(|(raw_run, seq)| {
        Some((raw_run.parse::<RunId>().ok()?, seq.parse::<i64>().ok()?))
    });
    match parsed {
        Some((cursor_run, seq)) if cursor_run == run_id && seq >= 0 => Ok(seq),
        Some((cursor_run, _)) if cursor_run != run_id => Err(surface_error(
            StatusCode::BAD_REQUEST,
            "Last-Event-ID does not identify this run",
        )),
        _ => Err(surface_error(
            StatusCode::BAD_REQUEST,
            "event cursor must be `<run_id>:<event seq>`",
        )),
    }
}

pub async fn run_events_stream_response(
    repository: Arc<dyn RunRepository>,
    run_id: RunId,
    last_event_id: Option<&str>,
    query_cursor: Option<&str>,
) -> Response {
    run_events_stream_response_with_deadline(
        repository,
        run_id,
        last_event_id,
        query_cursor,
        DEFAULT_RUN_EVENTS_STREAM_DEADLINE,
    )
    .await
}

/// Same as `run_events_stream_response`, with an explicit finite deadline.
/// A permanently `running` run emits an honest `error` event at the deadline
/// and closes instead of hanging the connection forever.
pub async fn run_events_stream_response_with_deadline(
    repository: Arc<dyn RunRepository>,
    run_id: RunId,
    last_event_id: Option<&str>,
    query_cursor: Option<&str>,
    deadline: std::time::Duration,
) -> Response {
    match repository.get_run(run_id).await {
        Ok(Some(_)) => {}
        Ok(None) => return surface_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => {
            return surface_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message())
        }
    }
    let cursor = match last_event_id.or(query_cursor) {
        Some(value) => match parse_run_event_cursor(run_id, value) {
            Ok(cursor) => cursor,
            Err(response) => return response,
        },
        None => 0,
    };
    match repository.latest_event_seq(run_id).await {
        Ok(latest) if cursor <= latest => {}
        Ok(_) => {
            return surface_error(
                StatusCode::BAD_REQUEST,
                "event cursor is ahead of the run event history",
            )
        }
        Err(error) => {
            return surface_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message())
        }
    }
    let deadline = normalized_stream_deadline(deadline);
    let deadline_seconds = deadline.as_secs_f64();
    let expires_at = tokio::time::Instant::now() + deadline;
    // A repository error is a disclosure to the client, not a silent EOF. The
    // last delivered sequence is included so a reader can rejoin without
    // guessing which events it already saw. Never emit a bare `retry` here: a
    // transient read failure must be reported, not disguised as a clean close.
    let stream = async_stream::stream! {
        let mut last_sent = cursor;
        let deadline_event = |last_seq: i64| {
            Event::default().event("error").data(json!({
                "message": "run observation deadline exceeded before a terminal state; reconnect with the last event ID",
                "last_seq": last_seq,
                "deadline_seconds": deadline_seconds,
                "reconnect": true,
            }).to_string())
        };
        // A run that reached a terminal state ends with an explicit frame, so a
        // reader can tell completion from a dropped connection. The deadline and
        // repository-error paths keep their `error` frames instead.
        let terminal_event = |state: &str, last_seq: i64| {
            Event::default().event("end").data(json!({
                "run_id": run_id.to_string(),
                "state": state,
                "last_seq": last_seq,
            }).to_string())
        };
        'stream: loop {
            // Race every blocking read against the deadline. A reader must
            // always learn that the stream timed out, never just see it close.
            let rows = tokio::select! {
                _ = tokio::time::sleep_until(expires_at) => {
                    yield Ok::<Event, std::convert::Infallible>(deadline_event(last_sent));
                    break 'stream;
                }
                result = repository.list_events_after(run_id, last_sent, 128) => result,
            };
            match rows {
                Ok(rows) if !rows.is_empty() => {
                    for row in rows {
                        last_sent = row.seq;
                        let data = event_json(row);
                        match Event::default()
                            .id(run_event_stream_id(run_id, last_sent))
                            .json_data(data)
                        {
                            Ok(event) => yield Ok::<Event, std::convert::Infallible>(event),
                            Err(_) => {
                                yield Ok(Event::default().event("error").data(json!({"message":"event serialization failed","last_seq":last_sent}).to_string()));
                                break 'stream;
                            }
                        }
                    }
                    // A failed cursor-status read must NOT be treated as
                    // "caught up": only a successful latest-seq observation
                    // may license the terminal-state check below.
                    let latest = tokio::select! {
                        _ = tokio::time::sleep_until(expires_at) => {
                            yield Ok::<Event, std::convert::Infallible>(deadline_event(last_sent));
                            break 'stream;
                        }
                        result = repository.latest_event_seq(run_id) => match result {
                            Ok(seq) => seq,
                            Err(error) => {
                                yield Ok(Event::default().event("error").data(json!({"message":error.public_message(),"last_seq":last_sent}).to_string()));
                                break 'stream;
                            }
                        }
                    };
                    if last_sent >= latest {
                        let run = tokio::select! {
                            _ = tokio::time::sleep_until(expires_at) => {
                                yield Ok::<Event, std::convert::Infallible>(deadline_event(last_sent));
                                break 'stream;
                            }
                            result = repository.get_run(run_id) => result,
                        };
                        match run {
                            Ok(Some(run))
                                if matches!(run.state.as_str(), "completed" | "failed" | "cancelled") =>
                            {
                                yield Ok::<Event, std::convert::Infallible>(terminal_event(&run.state, last_sent));
                                break 'stream;
                            }
                            Ok(_) => {}
                            Err(error) => {
                                yield Ok(Event::default().event("error").data(json!({"message":error.public_message(),"last_seq":last_sent}).to_string()));
                                break 'stream;
                            }
                        }
                    }
                }
                Ok(_) => {
                    let run = tokio::select! {
                        _ = tokio::time::sleep_until(expires_at) => {
                            yield Ok::<Event, std::convert::Infallible>(deadline_event(last_sent));
                            break 'stream;
                        }
                        result = repository.get_run(run_id) => result,
                    };
                    match run {
                        Ok(Some(run))
                            if matches!(run.state.as_str(), "completed" | "failed" | "cancelled") =>
                        {
                            yield Ok::<Event, std::convert::Infallible>(terminal_event(&run.state, last_sent));
                            break 'stream;
                        }
                        Ok(_) => {}
                        Err(error) => {
                            yield Ok(Event::default().event("error").data(json!({"message":error.public_message(),"last_seq":last_sent}).to_string()));
                            break 'stream;
                        }
                    }
                    tokio::select! {
                        _ = tokio::time::sleep_until(expires_at) => {
                            yield Ok::<Event, std::convert::Infallible>(deadline_event(last_sent));
                            break 'stream;
                        }
                        _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {}
                    }
                }
                Err(error) => {
                    yield Ok(Event::default().event("error").data(json!({"message":error.public_message(),"last_seq":last_sent}).to_string()));
                    break 'stream;
                }
            }
        }
    };
    let mut response = Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-cache"),
    );
    response.headers_mut().insert(
        "x-accel-buffering",
        axum::http::HeaderValue::from_static("no"),
    );
    response
}

fn surface_error(status: StatusCode, detail: impl Into<String>) -> Response {
    (status, Json(json!({"detail": detail.into()}))).into_response()
}

pub struct RunsSurfacePlugin {
    manifest: PluginManifest,
    policy: Arc<RbacPolicy>,
    run_repository: Arc<dyn RunRepository>,
    conversation_repository: Arc<dyn ConversationRepository>,
    tool_ledger_repository: Arc<dyn ToolLedgerRepository>,
    stream_deadline: std::time::Duration,
}

impl RunsSurfacePlugin {
    pub const ID: &'static str = "phoenix.agent.runs";

    pub fn new(
        policy: RbacPolicy,
        run_repository: Arc<dyn RunRepository>,
        conversation_repository: Arc<dyn ConversationRepository>,
        tool_ledger_repository: Arc<dyn ToolLedgerRepository>,
    ) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("agents", "runs"));
        manifest.capabilities.push("runs.read".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self {
            manifest,
            policy: Arc::new(policy),
            run_repository,
            conversation_repository,
            tool_ledger_repository,
            stream_deadline: DEFAULT_RUN_EVENTS_STREAM_DEADLINE,
        }
    }

    /// Configure the finite deadline after which a still-active event stream
    /// emits an honest error event and closes. Zero reverts to the fail-safe
    /// default so nobody can accidentally configure an infinite wait.
    pub fn with_stream_deadline(mut self, deadline: std::time::Duration) -> Self {
        self.stream_deadline = normalized_stream_deadline(deadline);
        self
    }

    pub fn stream_deadline(&self) -> std::time::Duration {
        self.stream_deadline
    }
}

#[async_trait]
impl PhoenixPlugin for RunsSurfacePlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_required_route(
                "/api/plugins/phoenix.agent.runs/v1",
                create_router(
                    self.policy.clone(),
                    self.run_repository.clone(),
                    self.conversation_repository.clone(),
                    self.tool_ledger_repository.clone(),
                    self.stream_deadline,
                ),
            )
            .map_err(|error| error.to_string())
    }

    async fn deactivate(&self) -> Result<(), String> {
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Clone)]
struct RunSurfaceState {
    policy: Arc<RbacPolicy>,
    run_repository: Arc<dyn RunRepository>,
    conversation_repository: Arc<dyn ConversationRepository>,
    tool_ledger_repository: Arc<dyn ToolLedgerRepository>,
    stream_deadline: std::time::Duration,
}

fn create_router(
    policy: Arc<RbacPolicy>,
    run_repository: Arc<dyn RunRepository>,
    conversation_repository: Arc<dyn ConversationRepository>,
    tool_ledger_repository: Arc<dyn ToolLedgerRepository>,
    stream_deadline: std::time::Duration,
) -> Router {
    Router::new()
        .route("/runs", get(active_runs))
        .route("/runs/{run_id}", get(run_detail))
        .route("/runs/{run_id}/messages", get(run_messages))
        .route("/runs/{run_id}/children", get(run_children))
        .route("/runs/{run_id}/events", get(run_events))
        .route("/runs/{run_id}/events/stream", get(run_events_stream))
        .route("/runs/{run_id}/tools", get(run_tools))
        .with_state(RunSurfaceState {
            policy,
            run_repository,
            conversation_repository,
            tool_ledger_repository,
            stream_deadline: normalized_stream_deadline(stream_deadline),
        })
}

fn require_authorized_principal(
    principal: Option<Extension<Principal>>,
    policy: &RbacPolicy,
) -> Result<Principal, Response> {
    let Some(Extension(principal)) = principal else {
        return Err(surface_error(
            StatusCode::UNAUTHORIZED,
            "authentication required",
        ));
    };
    if !policy.allows(&principal, Permission::new(Resource::Runs, Action::Read)) {
        return Err(surface_error(
            StatusCode::FORBIDDEN,
            "run read permission is required",
        ));
    }
    Ok(principal)
}

async fn active_runs(
    State(state): State<RunSurfaceState>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let principal = match require_authorized_principal(principal, &state.policy) {
        Ok(principal) => principal,
        Err(response) => return response,
    };
    let repository = state
        .run_repository
        .scoped_to(&owner_scope_for_principal(&principal));
    match repository.list_active_runs().await {
        Ok(rows) => active_runs_response(rows),
        Err(error) => surface_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn run_detail(
    State(state): State<RunSurfaceState>,
    principal: Option<Extension<Principal>>,
    Path(raw_id): Path<String>,
) -> Response {
    let principal = match require_authorized_principal(principal, &state.policy) {
        Ok(principal) => principal,
        Err(response) => return response,
    };
    let Ok(run_id) = RunId::from_str(&raw_id) else {
        return surface_error(StatusCode::BAD_REQUEST, "invalid run id");
    };
    let repository = state
        .run_repository
        .scoped_to(&owner_scope_for_principal(&principal));
    match repository.get_run(run_id).await {
        Ok(found) => run_detail_response(found),
        Err(error) => surface_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn run_messages(
    State(state): State<RunSurfaceState>,
    principal: Option<Extension<Principal>>,
    Path(raw_id): Path<String>,
) -> Response {
    let principal = match require_authorized_principal(principal, &state.policy) {
        Ok(principal) => principal,
        Err(response) => return response,
    };
    let Ok(run_id) = RunId::from_str(&raw_id) else {
        return surface_error(StatusCode::BAD_REQUEST, "invalid run id");
    };
    let owner = owner_scope_for_principal(&principal);
    let runs = state.run_repository.scoped_to(&owner);
    match runs.get_run(run_id).await {
        Ok(Some(_)) => {}
        Ok(None) => return surface_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => {
            return surface_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message())
        }
    }
    let conversations = state.conversation_repository.scoped_to(&owner);
    match conversations
        .list_run_messages(&run_id.to_string(), 5000)
        .await
    {
        Ok(rows) => run_messages_response(rows),
        Err(error) => surface_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn run_children(
    State(state): State<RunSurfaceState>,
    principal: Option<Extension<Principal>>,
    Path(raw_id): Path<String>,
) -> Response {
    let principal = match require_authorized_principal(principal, &state.policy) {
        Ok(principal) => principal,
        Err(response) => return response,
    };
    let Ok(run_id) = RunId::from_str(&raw_id) else {
        return surface_error(StatusCode::BAD_REQUEST, "invalid run id");
    };
    let repository = state
        .run_repository
        .scoped_to(&owner_scope_for_principal(&principal));
    match repository.list_child_run_activity(run_id, 128).await {
        Ok(children) => child_runs_response(children),
        Err(error) => surface_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn run_events(
    State(state): State<RunSurfaceState>,
    principal: Option<Extension<Principal>>,
    Path(raw_id): Path<String>,
) -> Response {
    let principal = match require_authorized_principal(principal, &state.policy) {
        Ok(principal) => principal,
        Err(response) => return response,
    };
    let Ok(run_id) = RunId::from_str(&raw_id) else {
        return surface_error(StatusCode::BAD_REQUEST, "invalid run id");
    };
    let repository = state
        .run_repository
        .scoped_to(&owner_scope_for_principal(&principal));
    match repository.get_run(run_id).await {
        Ok(Some(_)) => {}
        Ok(None) => return surface_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => {
            return surface_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message())
        }
    }
    match repository.list_events_after(run_id, 0, 200).await {
        Ok(rows) => run_events_response(rows),
        Err(error) => surface_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn run_events_stream(
    State(state): State<RunSurfaceState>,
    principal: Option<Extension<Principal>>,
    Path(raw_id): Path<String>,
    headers: axum::http::HeaderMap,
) -> Response {
    let principal = match require_authorized_principal(principal, &state.policy) {
        Ok(principal) => principal,
        Err(response) => return response,
    };
    let Ok(run_id) = RunId::from_str(&raw_id) else {
        return surface_error(StatusCode::BAD_REQUEST, "invalid run id");
    };
    let header_cursor = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok());
    let query_cursor = headers
        .get("x-phoenix-event-cursor")
        .and_then(|value| value.to_str().ok());
    let repository = state
        .run_repository
        .scoped_to(&owner_scope_for_principal(&principal));
    run_events_stream_response_with_deadline(
        repository,
        run_id,
        header_cursor,
        query_cursor,
        state.stream_deadline,
    )
    .await
}

async fn run_tools(
    State(state): State<RunSurfaceState>,
    principal: Option<Extension<Principal>>,
    Path(raw_id): Path<String>,
) -> Response {
    let principal = match require_authorized_principal(principal, &state.policy) {
        Ok(principal) => principal,
        Err(response) => return response,
    };
    let Ok(run_id) = RunId::from_str(&raw_id) else {
        return surface_error(StatusCode::BAD_REQUEST, "invalid run id");
    };
    let owner = owner_scope_for_principal(&principal);
    let runs = state.run_repository.scoped_to(&owner);
    match runs.get_run(run_id).await {
        Ok(Some(_)) => {}
        Ok(None) => return surface_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => {
            return surface_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message())
        }
    }
    let ledger = state.tool_ledger_repository.scoped_to(&owner);
    match ledger.list_tool_invocations(run_id).await {
        Ok(invocations) => run_tool_invocations_response(run_id, invocations),
        Err(error) => surface_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use phoenix_security::identity::{Role, UserId};
    use phoenix_storage_surrealdb::ToolInvocationStatus;
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn owner_principal() -> Principal {
        let mut roles = BTreeSet::new();
        roles.insert(Role::Owner);
        Principal::user(
            UserId::from_uuid(uuid::Uuid::new_v4()),
            "owner@example.test",
            roles,
        )
    }

    fn run_row(id: &str, state: &str) -> RunRow {
        RunRow {
            id: id.to_string(),
            thread_id: "thr_test".to_string(),
            goal_id: None,
            parent_run_id: None,
            agent_id: None,
            state: state.to_string(),
            input: "do the work".to_string(),
            output: None,
            error: None,
            model: Some("test-model".to_string()),
            created_at: "2026-01-01T00:00:00Z".to_string(),
            started_at: Some("2026-01-01T00:00:01Z".to_string()),
            ended_at: None,
            steps: 1,
            tokens_in: 10,
            tokens_out: 20,
            cost_micros: 3,
            cancel_requested: false,
            checkpoint: None,
            failure_class: None,
        }
    }

    #[derive(Default)]
    struct MockRunShared {
        scoped_owner: std::sync::Mutex<Option<String>>,
        run: std::sync::Mutex<Option<RunRow>>,
        events: std::sync::Mutex<Vec<EventRow>>,
        children: std::sync::Mutex<Vec<ChildRunActivity>>,
        fail_next_event_read: AtomicBool,
        fail_latest_event_seq: AtomicBool,
        latest_event_seq_calls: AtomicUsize,
    }

    #[derive(Clone, Default)]
    struct MockRunRepository {
        shared: Arc<MockRunShared>,
    }

    impl MockRunRepository {
        fn scoped_owner(&self) -> Option<String> {
            self.shared
                .scoped_owner
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone()
        }

        fn set_run(&self, run: RunRow) {
            *self
                .shared
                .run
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(run);
        }

        fn fail_next_event_read(&self) {
            self.shared
                .fail_next_event_read
                .store(true, Ordering::SeqCst);
        }

        fn fail_latest_event_seq(&self) {
            self.shared
                .fail_latest_event_seq
                .store(true, Ordering::SeqCst);
        }
    }

    fn unexpected_repository_call<T>() -> phoenix_core::Result<T> {
        Err(phoenix_core::PhoenixError::Internal(String::from(
            "unexpected call to an unconfigured run-surface test repository method",
        )))
    }

    #[async_trait]
    impl RunRepository for MockRunRepository {
        fn scoped_to(&self, owner_id: &str) -> Arc<dyn RunRepository> {
            *self
                .shared
                .scoped_owner
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(owner_id.to_string());
            Arc::new(self.clone())
        }

        async fn recover_in_flight_runs(
            &self,
        ) -> phoenix_core::Result<phoenix_storage_surrealdb::RunRecoverySummary> {
            unexpected_repository_call()
        }

        async fn create_run_with_parent(
            &self,
            _: RunId,
            _: phoenix_core::ThreadId,
            _: &str,
            _: Option<RunId>,
        ) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn get_run(&self, id: RunId) -> phoenix_core::Result<Option<RunRow>> {
            let run = self
                .shared
                .run
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            Ok(run.filter(|run| run.id == id.to_string()))
        }

        async fn list_runs(&self, _: usize) -> phoenix_core::Result<Vec<RunRow>> {
            unexpected_repository_call()
        }

        async fn list_runs_for_thread(
            &self,
            _: phoenix_core::ThreadId,
            _: usize,
        ) -> phoenix_core::Result<Vec<RunRow>> {
            unexpected_repository_call()
        }

        async fn list_active_runs(&self) -> phoenix_core::Result<Vec<RunRow>> {
            let run = self
                .shared
                .run
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            Ok(run.into_iter().collect())
        }

        async fn count_run_outcomes(&self) -> phoenix_core::Result<(i64, i64)> {
            unexpected_repository_call()
        }

        async fn set_run_agent(&self, _: RunId, _: &str) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn set_run_model(&self, _: RunId, _: &str) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn classify_run_failure(&self, _: RunId, _: &str) -> phoenix_core::Result<bool> {
            unexpected_repository_call()
        }

        async fn transition_state(
            &self,
            _: RunId,
            _: phoenix_core::RunState,
            _: Option<&str>,
        ) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn complete_run_with_output(&self, _: RunId, _: &str) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn request_run_cancellation(&self, _: RunId) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn append_event(&self, _: &EventRow) -> phoenix_core::Result<i64> {
            unexpected_repository_call()
        }

        async fn list_events_after(
            &self,
            _: RunId,
            after_seq: i64,
            _: usize,
        ) -> phoenix_core::Result<Vec<EventRow>> {
            if self
                .shared
                .fail_next_event_read
                .swap(false, Ordering::SeqCst)
            {
                return Err(phoenix_core::PhoenixError::Storage(
                    "simulated transient event read failure".into(),
                ));
            }
            Ok(self
                .shared
                .events
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .iter()
                .filter(|event| event.seq > after_seq)
                .cloned()
                .collect())
        }

        async fn latest_event_seq(&self, _: RunId) -> phoenix_core::Result<i64> {
            // The first call validates the caller's cursor before the stream
            // is built. A later failure simulates the cursor-status read that
            // happens inside the stream loop.
            let calls = self
                .shared
                .latest_event_seq_calls
                .fetch_add(1, Ordering::SeqCst);
            if calls > 0 && self.shared.fail_latest_event_seq.load(Ordering::SeqCst) {
                return Err(phoenix_core::PhoenixError::Storage(
                    "simulated cursor status failure".into(),
                ));
            }
            Ok(self
                .shared
                .events
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .len() as i64)
        }

        async fn latest_event_kind(
            &self,
            _: RunId,
            _: &str,
        ) -> phoenix_core::Result<Option<EventRow>> {
            unexpected_repository_call()
        }

        // The mock persists one run row and no related records, so it can only
        // mirror the state/shape gate of the real predicates.
        async fn is_resumable_root_chat(&self, id: RunId) -> phoenix_core::Result<bool> {
            Ok(self.get_run(id).await?.is_some_and(|run| {
                run.state == "paused"
                    && !run.cancel_requested
                    && run.parent_run_id.is_none()
                    && run.agent_id.is_none()
            }))
        }

        async fn is_resumable_subagent(&self, id: RunId) -> phoenix_core::Result<bool> {
            Ok(self.get_run(id).await?.is_some_and(|run| {
                run.state == "paused"
                    && !run.cancel_requested
                    && run.parent_run_id.is_some()
                    && run.agent_id.is_some()
            }))
        }

        async fn list_child_run_activity(
            &self,
            _: RunId,
            _: usize,
        ) -> phoenix_core::Result<Vec<ChildRunActivity>> {
            Ok(self
                .shared
                .children
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone())
        }

        async fn append_agent_progress(&self, _: RunId, _: &str) -> phoenix_core::Result<bool> {
            unexpected_repository_call()
        }

        async fn create_recipe_run(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: &str,
            _: i64,
        ) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }
        async fn get_recipe_run(
            &self,
            _: &str,
        ) -> phoenix_core::Result<Option<phoenix_storage_surrealdb::RecipeRunRow>> {
            unexpected_repository_call()
        }
        async fn update_recipe_run(
            &self,
            _: &str,
            _: Option<&str>,
            _: Option<&str>,
            _: Option<&str>,
            _: Option<&str>,
            _: bool,
        ) -> phoenix_core::Result<bool> {
            unexpected_repository_call()
        }
        async fn list_recipe_runs_for_thread(
            &self,
            _: &str,
            _: usize,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::RecipeRunRow>> {
            unexpected_repository_call()
        }
        async fn list_resumable_recipe_runs(
            &self,
            _: usize,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::RecipeRunRow>> {
            unexpected_repository_call()
        }
    }

    #[derive(Default)]
    struct MockLedgerShared {
        scoped_owner: std::sync::Mutex<Option<String>>,
        invocations: std::sync::Mutex<Vec<ToolInvocationRow>>,
    }

    #[derive(Clone, Default)]
    struct MockToolLedgerRepository {
        shared: Arc<MockLedgerShared>,
    }

    impl MockToolLedgerRepository {
        fn scoped_owner(&self) -> Option<String> {
            self.shared
                .scoped_owner
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone()
        }

        fn set_invocations(&self, rows: Vec<ToolInvocationRow>) {
            *self
                .shared
                .invocations
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = rows;
        }
    }

    #[async_trait]
    impl ToolLedgerRepository for MockToolLedgerRepository {
        fn scoped_to(&self, owner_id: &str) -> Arc<dyn ToolLedgerRepository> {
            *self
                .shared
                .scoped_owner
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(owner_id.to_string());
            Arc::new(self.clone())
        }

        async fn begin_tool_invocation(
            &self,
            _: RunId,
            _: &str,
            _: &str,
            _: &str,
            _: bool,
        ) -> phoenix_core::Result<String> {
            unexpected_repository_call()
        }

        async fn finish_tool_invocation(
            &self,
            _: RunId,
            _: &str,
            _: ToolInvocationStatus,
        ) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn find_indeterminate_invocation(
            &self,
            _: RunId,
            _: &str,
            _: &str,
        ) -> phoenix_core::Result<Option<ToolInvocationRow>> {
            unexpected_repository_call()
        }

        async fn latest_invocation_for_digest(
            &self,
            _: RunId,
            _: &str,
            _: &str,
        ) -> phoenix_core::Result<Option<ToolInvocationRow>> {
            unexpected_repository_call()
        }

        async fn mark_pending_tool_invocations_indeterminate(&self) -> phoenix_core::Result<usize> {
            unexpected_repository_call()
        }

        async fn mark_pending_tool_invocations_indeterminate_for_run(
            &self,
            _: RunId,
        ) -> phoenix_core::Result<usize> {
            unexpected_repository_call()
        }

        async fn list_tool_invocations(
            &self,
            _: RunId,
        ) -> phoenix_core::Result<Vec<ToolInvocationRow>> {
            Ok(self
                .shared
                .invocations
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone())
        }

        async fn reconcile_indeterminate_invocation(
            &self,
            _: RunId,
            _: &str,
            _: &str,
            _: &str,
            _: &str,
            _: &Value,
        ) -> phoenix_core::Result<phoenix_storage_surrealdb::ToolEffectReconciliation> {
            unexpected_repository_call()
        }

        async fn list_tool_effect_reconciliations(
            &self,
            _: RunId,
            _: &str,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::ToolEffectReconciliation>>
        {
            unexpected_repository_call()
        }
    }

    fn surface(
        run_repository: &MockRunRepository,
        ledger: &MockToolLedgerRepository,
    ) -> RunSurfaceState {
        RunSurfaceState {
            policy: Arc::new(RbacPolicy::default_policy()),
            run_repository: Arc::new(run_repository.clone()),
            conversation_repository: Arc::new(MockConversationRepository),
            tool_ledger_repository: Arc::new(ledger.clone()),
            stream_deadline: DEFAULT_RUN_EVENTS_STREAM_DEADLINE,
        }
    }

    struct MockConversationRepository;

    #[async_trait]
    impl ConversationRepository for MockConversationRepository {
        fn scoped_to(&self, _: &str) -> Arc<dyn ConversationRepository> {
            Arc::new(MockConversationRepository)
        }

        async fn create_thread(
            &self,
            _: phoenix_core::ThreadId,
            _: Option<&str>,
            _: Option<&str>,
        ) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn get_thread(
            &self,
            _: phoenix_core::ThreadId,
        ) -> phoenix_core::Result<Option<phoenix_storage_surrealdb::ThreadRow>> {
            unexpected_repository_call()
        }

        async fn set_thread_bot(
            &self,
            _: phoenix_core::ThreadId,
            _: &str,
        ) -> phoenix_core::Result<bool> {
            unexpected_repository_call()
        }

        async fn thread_bot(
            &self,
            _: phoenix_core::ThreadId,
        ) -> phoenix_core::Result<Option<String>> {
            Ok(None)
        }

        async fn list_threads(
            &self,
            _: usize,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::ThreadRow>> {
            unexpected_repository_call()
        }

        async fn thread_mode(&self, _: phoenix_core::ThreadId) -> phoenix_core::Result<String> {
            unexpected_repository_call()
        }

        async fn set_thread_mode(
            &self,
            _: phoenix_core::ThreadId,
            _: &str,
        ) -> phoenix_core::Result<bool> {
            unexpected_repository_call()
        }

        async fn thread_session_name(
            &self,
            _: phoenix_core::ThreadId,
        ) -> phoenix_core::Result<Option<String>> {
            unexpected_repository_call()
        }

        async fn set_thread_session_name(
            &self,
            _: phoenix_core::ThreadId,
            _: &str,
        ) -> phoenix_core::Result<bool> {
            unexpected_repository_call()
        }

        async fn update_thread(
            &self,
            _: phoenix_core::ThreadId,
            _: Option<&str>,
            _: Option<&str>,
        ) -> phoenix_core::Result<bool> {
            unexpected_repository_call()
        }

        async fn fork_thread(
            &self,
            _: phoenix_core::ThreadId,
            _: phoenix_core::ThreadId,
            _: Option<&str>,
            _: Option<&str>,
        ) -> phoenix_core::Result<bool> {
            unexpected_repository_call()
        }

        async fn delete_thread(&self, _: phoenix_core::ThreadId) -> phoenix_core::Result<bool> {
            unexpected_repository_call()
        }

        async fn insert_message(&self, _: &MessageRow) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn list_messages(
            &self,
            _: phoenix_core::ThreadId,
            _: usize,
        ) -> phoenix_core::Result<Vec<MessageRow>> {
            unexpected_repository_call()
        }

        async fn list_recent_messages(
            &self,
            _: phoenix_core::ThreadId,
            _: usize,
        ) -> phoenix_core::Result<Vec<MessageRow>> {
            unexpected_repository_call()
        }

        async fn list_run_messages(
            &self,
            _: &str,
            _: usize,
        ) -> phoenix_core::Result<Vec<MessageRow>> {
            unexpected_repository_call()
        }

        async fn list_thread_state(
            &self,
            _: phoenix_core::ThreadId,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::ThreadStateRow>> {
            unexpected_repository_call()
        }

        async fn set_thread_state(
            &self,
            _: phoenix_core::ThreadId,
            _: &str,
            _: &str,
        ) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn list_thread_history(
            &self,
            _: phoenix_core::ThreadId,
            _: usize,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::ThreadHistoryRow>> {
            unexpected_repository_call()
        }

        async fn append_thread_history(
            &self,
            _: &phoenix_storage_surrealdb::ThreadHistoryRow,
        ) -> phoenix_core::Result<i64> {
            unexpected_repository_call()
        }

        async fn insert_thread_branch(
            &self,
            _: &phoenix_storage_surrealdb::ThreadBranchRow,
        ) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn list_thread_branches(
            &self,
            _: phoenix_core::ThreadId,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::ThreadBranchRow>> {
            unexpected_repository_call()
        }

        async fn insert_thread_artifact(
            &self,
            _: &phoenix_storage_surrealdb::ThreadArtifactRow,
        ) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn list_thread_artifacts(
            &self,
            _: &str,
            _: Option<&str>,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::ThreadArtifactRow>> {
            unexpected_repository_call()
        }

        async fn insert_thread_feedback(
            &self,
            _: &phoenix_storage_surrealdb::ThreadFeedbackRow,
        ) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn list_thread_feedback(
            &self,
            _: &str,
            _: Option<&str>,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::ThreadFeedbackRow>> {
            unexpected_repository_call()
        }

        async fn delete_thread_feedback(&self, _: &str, _: &str) -> phoenix_core::Result<bool> {
            unexpected_repository_call()
        }

        async fn insert_thread_upload(
            &self,
            _: &phoenix_storage_surrealdb::ThreadUploadRow,
        ) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn list_thread_uploads(
            &self,
            _: &str,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::ThreadUploadRow>> {
            unexpected_repository_call()
        }

        async fn delete_thread_upload(&self, _: &str, _: &str) -> phoenix_core::Result<bool> {
            unexpected_repository_call()
        }

        async fn insert_thread_agent_message(
            &self,
            _: &phoenix_storage_surrealdb::ThreadAgentMessageRow,
        ) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn list_thread_agent_messages(
            &self,
            _: &str,
            _: Option<&str>,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::ThreadAgentMessageRow>> {
            unexpected_repository_call()
        }

        async fn list_thread_suggestions(
            &self,
            _: &str,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::ThreadSuggestionRow>> {
            unexpected_repository_call()
        }

        async fn insert_thread_scheduled_task(
            &self,
            _: &phoenix_storage_surrealdb::ThreadScheduledTaskRow,
        ) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn list_thread_scheduled_tasks(
            &self,
            _: &str,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::ThreadScheduledTaskRow>> {
            unexpected_repository_call()
        }

        async fn upsert_thread_agent_roster(
            &self,
            _: &str,
            _: &str,
            _: Option<&str>,
            _: &str,
        ) -> phoenix_core::Result<()> {
            unexpected_repository_call()
        }

        async fn list_thread_agent_roster(
            &self,
            _: &str,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::ThreadAgentRosterRow>> {
            unexpected_repository_call()
        }

        async fn queue_message(
            &self,
            _: phoenix_core::ThreadId,
            _: &str,
        ) -> phoenix_core::Result<phoenix_storage_surrealdb::QueuedMessage> {
            unexpected_repository_call()
        }

        async fn list_queued_messages(
            &self,
            _: phoenix_core::ThreadId,
            _: usize,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::QueuedMessage>> {
            unexpected_repository_call()
        }

        async fn take_queued_messages(
            &self,
            _: phoenix_core::ThreadId,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::QueuedMessage>> {
            unexpected_repository_call()
        }
    }

    async fn body_json(response: Response) -> Value {
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[test]
    fn machine_principals_share_the_local_owner_never_a_user_owner() {
        assert_eq!(
            owner_scope_for_principal(&Principal::local_operator()),
            "local-user"
        );
        assert_eq!(
            owner_scope_for_principal(&Principal::service()),
            "local-user"
        );
        let owner = owner_principal();
        assert_eq!(owner_scope_for_principal(&owner), owner.id.to_string());
    }

    #[tokio::test]
    async fn active_runs_scopes_to_the_requesting_owner_and_answers_the_list_contract() {
        let runs = MockRunRepository::default();
        runs.set_run(run_row("run_01", "running"));
        let ledger = MockToolLedgerRepository::default();
        let principal = owner_principal();

        let response = active_runs(
            State(surface(&runs, &ledger)),
            Some(Extension(principal.clone())),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            runs.scoped_owner().as_deref(),
            Some(principal.id.to_string().as_str())
        );
        let body = body_json(response).await;
        assert_eq!(body["data"][0]["id"], "run_01");
        assert_eq!(body["data"][0]["thread_id"], "thr_test");
        assert_eq!(body["data"][0]["state"], "running");
        assert_eq!(body["data"][0]["cancel_requested"], false);
        assert!(body["data"][0].get("input").is_none());
    }

    #[tokio::test]
    async fn the_runs_surface_rejects_unauthorized_and_unauthenticated_callers() {
        let runs = MockRunRepository::default();
        let ledger = MockToolLedgerRepository::default();

        let response = active_runs(State(surface(&runs, &ledger)), None).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

        let denied = Principal::user(
            UserId::from_uuid(uuid::Uuid::new_v4()),
            "denied@example.test",
            BTreeSet::new(),
        );
        let response = active_runs(State(surface(&runs, &ledger)), Some(Extension(denied))).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn run_detail_discloses_the_failure_rule_next_to_the_class() {
        let runs = MockRunRepository::default();
        let run_id = RunId::new().to_string();
        let mut row = run_row(&run_id, "failed");
        row.failure_class = Some("timeout".to_string());
        runs.set_run(row);
        let ledger = MockToolLedgerRepository::default();

        let response = run_detail(
            State(surface(&runs, &ledger)),
            Some(Extension(owner_principal())),
            Path(run_id),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = body_json(response).await;
        assert_eq!(body["failure_class"], "timeout");
        assert_eq!(body["failure_rule"], NodeFailureClass::Timeout.rule());

        let missing = run_detail(
            State(surface(&runs, &ledger)),
            Some(Extension(owner_principal())),
            Path(RunId::new().to_string()),
        )
        .await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        let malformed = run_detail(
            State(surface(&runs, &ledger)),
            Some(Extension(owner_principal())),
            Path("not a run id".to_string()),
        )
        .await;
        assert_eq!(malformed.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn run_children_expose_the_latest_progress_note() {
        let runs = MockRunRepository::default();
        let ledger = MockToolLedgerRepository::default();
        *runs
            .shared
            .children
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = vec![ChildRunActivity {
            run: run_row("run_child", "completed"),
            latest_progress_payload: Some(r#"{"note":"step 3 of 9"}"#.to_string()),
            latest_progress_at: Some("2026-01-01T00:00:02Z".to_string()),
        }];

        let response = run_children(
            State(surface(&runs, &ledger)),
            Some(Extension(owner_principal())),
            Path(RunId::new().to_string()),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = body_json(response).await;
        assert_eq!(body["data"][0]["id"], "run_child");
        assert_eq!(body["data"][0]["latest_progress"], "step 3 of 9");
        assert_eq!(
            body["data"][0]["latest_progress_at"],
            "2026-01-01T00:00:02Z"
        );
    }

    #[tokio::test]
    async fn run_attribution_is_reported_on_detail_and_children_from_the_same_row() {
        let runs = MockRunRepository::default();
        let ledger = MockToolLedgerRepository::default();
        let run_id = RunId::new().to_string();
        let mut row = run_row(&run_id, "running");
        row.agent_id = Some("bot_researcher".to_string());
        runs.set_run(row.clone());
        *runs
            .shared
            .children
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = vec![ChildRunActivity {
            run: row,
            latest_progress_payload: None,
            latest_progress_at: None,
        }];

        let detail = run_detail(
            State(surface(&runs, &ledger)),
            Some(Extension(owner_principal())),
            Path(run_id),
        )
        .await;
        assert_eq!(detail.status(), StatusCode::OK);
        assert_eq!(body_json(detail).await["agent_id"], "bot_researcher");

        let children = run_children(
            State(surface(&runs, &ledger)),
            Some(Extension(owner_principal())),
            Path(RunId::new().to_string()),
        )
        .await;
        assert_eq!(children.status(), StatusCode::OK);
        assert_eq!(
            body_json(children).await["data"][0]["agent_id"],
            "bot_researcher"
        );
    }

    #[test]
    fn a_corrupt_event_payload_is_disclosed_not_reported_as_null() {
        let json = event_json(EventRow {
            id: "evt_corrupt".to_string(),
            run_id: "run_03".to_string(),
            seq: 7,
            kind: "tool.completed".to_string(),
            severity: "info".to_string(),
            message: "a tool call".to_string(),
            payload: "{not json".to_string(),
            created_at: "2026-01-01T00:00:03Z".to_string(),
        });
        assert_eq!(json["payload"]["unparseable"], json!(true));
        assert!(json["payload"]["error"].as_str().is_some());
    }

    #[tokio::test]
    async fn run_events_shape_the_durable_event_rows() {
        let runs = MockRunRepository::default();
        let run_id = RunId::new().to_string();
        runs.set_run(run_row(&run_id, "running"));
        *runs
            .shared
            .events
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = vec![EventRow {
            id: "evt_1".to_string(),
            run_id: run_id.clone(),
            seq: 1,
            kind: "tool.requested".to_string(),
            severity: "info".to_string(),
            message: "a tool call".to_string(),
            payload: "{\"tool\":\"fs.read\"}".to_string(),
            created_at: "2026-01-01T00:00:03Z".to_string(),
        }];
        let ledger = MockToolLedgerRepository::default();

        let response = run_events(
            State(surface(&runs, &ledger)),
            Some(Extension(owner_principal())),
            Path(run_id),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = body_json(response).await;
        assert_eq!(body["data"][0]["seq"], 1);
        assert_eq!(body["data"][0]["payload"]["tool"], "fs.read");

        let unknown = run_events(
            State(surface(&runs, &ledger)),
            Some(Extension(owner_principal())),
            Path(RunId::new().to_string()),
        )
        .await;
        assert_eq!(unknown.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn the_event_stream_rejects_bad_cursors_and_unknown_runs() {
        let runs = MockRunRepository::default();
        let ledger = MockToolLedgerRepository::default();
        let repository: Arc<dyn RunRepository> = Arc::new(runs.clone());

        let missing =
            run_events_stream_response(repository.clone(), RunId::new(), None, None).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        let run_id = RunId::new();
        runs.set_run(run_row(&run_id.to_string(), "running"));
        let bad_cursor =
            run_events_stream_response(repository.clone(), run_id, Some("not-a-number"), None)
                .await;
        assert_eq!(bad_cursor.status(), StatusCode::BAD_REQUEST);

        let negative =
            run_events_stream_response(repository.clone(), run_id, Some("-1"), None).await;
        assert_eq!(negative.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_resume_cursor_is_bound_to_the_run_that_minted_it() {
        let runs = MockRunRepository::default();
        let run_id = RunId::new();
        runs.set_run(run_row(&run_id.to_string(), "completed"));
        *runs
            .shared
            .events
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = vec![
            EventRow {
                id: "evt_first".to_string(),
                run_id: run_id.to_string(),
                seq: 1,
                kind: "tool.requested".to_string(),
                severity: "info".to_string(),
                message: "first".to_string(),
                payload: "{}".to_string(),
                created_at: "2026-01-01T00:00:01Z".to_string(),
            },
            EventRow {
                id: "evt_second".to_string(),
                run_id: run_id.to_string(),
                seq: 2,
                kind: "tool.requested".to_string(),
                severity: "info".to_string(),
                message: "second".to_string(),
                payload: "{}".to_string(),
                created_at: "2026-01-01T00:00:02Z".to_string(),
            },
        ];
        let repository: Arc<dyn RunRepository> = Arc::new(runs);

        // A cursor from this run resumes exactly after it.
        let response = run_events_stream_response(
            repository.clone(),
            run_id,
            Some(&format!("{run_id}:1")),
            None,
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 8192).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(
            body.contains(&format!("id: {run_id}:2")),
            "the second event must be replayed: {body:?}"
        );
        assert!(
            !body.contains(&format!("id: {run_id}:1\n")),
            "the first event was already delivered: {body:?}"
        );

        // A cursor minted by a different run is refused, never applied.
        let other_run = RunId::new();
        let mismatched =
            run_events_stream_response(repository, run_id, Some(&format!("{other_run}:1")), None)
                .await;
        assert_eq!(mismatched.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_repository_read_failure_emits_an_error_event_with_last_seq_and_closes() {
        let runs = MockRunRepository::default();
        let run_id = RunId::new();
        runs.set_run(run_row(&run_id.to_string(), "running"));
        runs.fail_next_event_read();
        let repository: Arc<dyn RunRepository> = Arc::new(runs);

        let response = run_events_stream_response(repository, run_id, None, None).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(
            body.contains("event: error"),
            "a repository failure must be disclosed as an error event: {body:?}"
        );
        assert!(
            body.contains("\"last_seq\":"),
            "the error event must carry the last delivered sequence: {body:?}"
        );
        assert!(
            !body.contains("retry: 500"),
            "a failed read must not be disguised as a clean retryable close: {body:?}"
        );
        assert!(
            !body.contains("simulated transient"),
            "internal storage errors must not leak into SSE: {body:?}"
        );
    }

    #[tokio::test]
    async fn a_failed_cursor_status_check_never_marks_the_stream_caught_up() {
        let runs = MockRunRepository::default();
        let run_id = RunId::new();
        runs.set_run(run_row(&run_id.to_string(), "running"));
        *runs
            .shared
            .events
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = vec![EventRow {
            id: "evt_cursor".to_string(),
            run_id: run_id.to_string(),
            seq: 7,
            kind: "chat.delta".to_string(),
            severity: "info".to_string(),
            message: "a delta".to_string(),
            payload: "{}".to_string(),
            created_at: "2026-01-01T00:00:03Z".to_string(),
        }];
        runs.fail_latest_event_seq();
        let repository: Arc<dyn RunRepository> = Arc::new(runs);

        let response = run_events_stream_response(repository, run_id, None, None).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(
            body.contains("event: error"),
            "the failed cursor read must be disclosed: {body:?}"
        );
        assert!(
            body.contains("\"last_seq\":7"),
            "the last delivered sequence must be reported: {body:?}"
        );
        assert!(
            !body.contains("event: run-state"),
            "an unverified cursor must not produce a terminal run state: {body:?}"
        );
    }

    #[tokio::test]
    async fn a_terminal_run_stream_ends_with_an_explicit_end_frame() {
        let runs = MockRunRepository::default();
        let run_id = RunId::new();
        runs.set_run(run_row(&run_id.to_string(), "completed"));
        *runs
            .shared
            .events
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = vec![
            EventRow {
                id: "evt_one".to_string(),
                run_id: run_id.to_string(),
                seq: 1,
                kind: "chat.delta".to_string(),
                severity: "info".to_string(),
                message: "first".to_string(),
                payload: "{}".to_string(),
                created_at: "2026-01-01T00:00:01Z".to_string(),
            },
            EventRow {
                id: "evt_two".to_string(),
                run_id: run_id.to_string(),
                seq: 2,
                kind: "chat.delta".to_string(),
                severity: "info".to_string(),
                message: "second".to_string(),
                payload: "{}".to_string(),
                created_at: "2026-01-01T00:00:02Z".to_string(),
            },
        ];
        let repository: Arc<dyn RunRepository> = Arc::new(runs);

        let response = run_events_stream_response(repository, run_id, None, None).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 8192).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(
            body.contains("event: end"),
            "a terminal run must close with an explicit frame: {body:?}"
        );
        assert!(body.contains("\"state\":\"completed\""), "{body:?}");
        assert!(body.contains("\"last_seq\":2"), "{body:?}");
        assert!(
            body.rfind("event: end").unwrap() > body.rfind("id: ").unwrap(),
            "the end frame comes after the last journal event: {body:?}"
        );
    }

    #[tokio::test]
    async fn a_terminal_run_without_events_still_ends_with_an_end_frame() {
        let runs = MockRunRepository::default();
        let run_id = RunId::new();
        runs.set_run(run_row(&run_id.to_string(), "failed"));
        let repository: Arc<dyn RunRepository> = Arc::new(runs);

        let response = run_events_stream_response(repository, run_id, None, None).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.contains("event: end"), "{body:?}");
        assert!(body.contains("\"state\":\"failed\""), "{body:?}");
        assert!(body.contains("\"last_seq\":0"), "{body:?}");
    }

    #[tokio::test]
    async fn run_tools_scope_the_ledger_and_answer_the_ledger_contract() {
        let runs = MockRunRepository::default();
        let run_id = RunId::new().to_string();
        runs.set_run(run_row(&run_id, "running"));
        let ledger = MockToolLedgerRepository::default();
        ledger.set_invocations(vec![ToolInvocationRow {
            id: "ti_1".to_string(),
            run_id: run_id.clone(),
            call_id: "call_1".to_string(),
            tool: "fs.read".to_string(),
            args_digest: "abc".to_string(),
            retry_safe: true,
            status: ToolInvocationStatus::Completed,
            started_at: "2026-01-01T00:00:04Z".to_string(),
            finished_at: Some("2026-01-01T00:00:05Z".to_string()),
        }]);
        let principal = owner_principal();

        let response = run_tools(
            State(surface(&runs, &ledger)),
            Some(Extension(principal.clone())),
            Path(run_id.clone()),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            ledger.scoped_owner().as_deref(),
            Some(principal.id.to_string().as_str())
        );
        let body = body_json(response).await;
        assert_eq!(body["run_id"], run_id);
        assert_eq!(body["data"][0]["tool"], "fs.read");
        assert_eq!(body["data"][0]["status"], "completed");
        assert_eq!(body["data"][0]["args_digest"], "abc");
        assert!(body["data"][0].get("args").is_none());
    }

    #[tokio::test]
    async fn the_runs_surface_contributes_its_route_through_the_kernel_seam() {
        use phoenix_plugins::{PluginActivation, PluginHost, PluginSet};

        let plugin = RunsSurfacePlugin::new(
            RbacPolicy::default_policy(),
            Arc::new(MockRunRepository::default()),
            Arc::new(MockConversationRepository),
            Arc::new(MockToolLedgerRepository::default()),
        );
        assert_eq!(plugin.manifest().id, RunsSurfacePlugin::ID);
        assert!(plugin
            .manifest()
            .requested_permissions
            .contains("routes.register"));

        let mut set = PluginSet::new();
        set.register(Arc::new(plugin)).unwrap();
        let mut activation = PluginActivation::default();
        activation.grants.insert("routes.register".into());
        set.configure(RunsSurfacePlugin::ID, activation).unwrap();
        let mut host = PluginHost::new();
        set.mount(&mut host).await.unwrap();

        let contributions = host.route_contributions();
        assert_eq!(contributions.len(), 1);
        assert_eq!(
            contributions[0].namespace(),
            "/api/plugins/phoenix.agent.runs/v1"
        );
        host.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn an_explicitly_disabled_runs_surface_mounts_nothing() {
        use phoenix_plugins::{PluginActivation, PluginHost, PluginSet, PluginState};

        let plugin = RunsSurfacePlugin::new(
            RbacPolicy::default_policy(),
            Arc::new(MockRunRepository::default()),
            Arc::new(MockConversationRepository),
            Arc::new(MockToolLedgerRepository::default()),
        );
        let mut set = PluginSet::new();
        set.register(Arc::new(plugin)).unwrap();
        let mut activation = PluginActivation {
            enabled: false,
            ..Default::default()
        };
        activation.grants.insert("routes.register".into());
        set.configure(RunsSurfacePlugin::ID, activation).unwrap();
        let mut host = PluginHost::new();
        set.mount(&mut host).await.unwrap();

        assert!(host.route_contributions().is_empty());
        let status = host
            .statuses()
            .iter()
            .find(|status| status.id == RunsSurfacePlugin::ID)
            .unwrap();
        assert_eq!(status.state, PluginState::Disabled);
        host.shutdown().await.unwrap();
    }

    /// A run that stays `running` forever used to hang the SSE connection.
    /// The configured deadline must emit an honest error event and close.
    #[tokio::test]
    async fn a_permanently_running_stream_ends_with_an_error_at_the_deadline() {
        let runs = MockRunRepository::default();
        let run_id = RunId::new();
        runs.set_run(run_row(&run_id.to_string(), "running"));
        let repository: Arc<dyn RunRepository> = Arc::new(runs);

        let response = run_events_stream_response_with_deadline(
            repository,
            run_id,
            None,
            None,
            std::time::Duration::from_millis(60),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);

        let body = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            to_bytes(response.into_body(), 4096),
        )
        .await
        .expect("the stream must terminate at the deadline, not hang")
        .unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(
            body.contains("event: error"),
            "a timeout must be disclosed as an error event: {body:?}"
        );
        assert!(
            body.contains("deadline exceeded"),
            "the error must say why the stream ended: {body:?}"
        );
        assert!(
            body.contains("\"last_seq\":0"),
            "the error must carry the last delivered sequence: {body:?}"
        );
        assert!(
            !body.contains("retry:"),
            "a deadline is not a clean retryable close: {body:?}"
        );
    }

    #[test]
    fn the_default_stream_deadline_is_finite_and_fail_safe() {
        assert!(!DEFAULT_RUN_EVENTS_STREAM_DEADLINE.is_zero());
        assert!(DEFAULT_RUN_EVENTS_STREAM_DEADLINE < std::time::Duration::from_secs(86_400));
        assert_eq!(
            normalized_stream_deadline(std::time::Duration::ZERO),
            DEFAULT_RUN_EVENTS_STREAM_DEADLINE
        );
        let plugin = RunsSurfacePlugin::new(
            RbacPolicy::default_policy(),
            Arc::new(MockRunRepository::default()),
            Arc::new(MockConversationRepository),
            Arc::new(MockToolLedgerRepository::default()),
        );
        assert_eq!(plugin.stream_deadline(), DEFAULT_RUN_EVENTS_STREAM_DEADLINE);
        assert_eq!(
            plugin
                .with_stream_deadline(std::time::Duration::from_millis(25))
                .stream_deadline(),
            std::time::Duration::from_millis(25)
        );
    }
}
