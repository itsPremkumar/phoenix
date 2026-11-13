//! `/api/durable/*` routes. Read-only viewer deployments connect with
//! `read_only = true` and use only the GET/SSE routes.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{Stream, StreamExt};
use phoenix_durable_core::conversation::{SubmitInput, WhenBusy};
use phoenix_durable_core::doc::{AgentConfig, DOC_AGENT};
use phoenix_durable_core::{Ctx, Harness};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::DurableState;

pub fn router(state: DurableState) -> Router {
    Router::new()
        .route("/api/durable/conversations", post(create_conversation))
        .route("/api/durable/conversations/{id}", get(conversation_view))
        .route("/api/durable/conversations/{id}/submit", post(submit))
        .route("/api/durable/conversations/{id}/configure", post(configure))
        .route("/api/durable/conversations/{id}/reset", post(reset))
        .route("/api/durable/conversations/{id}/compact", post(compact))
        .route("/api/durable/conversations/{id}/abort", post(abort))
        .route("/api/durable/conversations/{id}/watch", get(watch))
        .route(
            "/api/durable/conversations/{id}/events",
            get(conversation_events),
        )
        .route(
            "/api/durable/documents/{conversation}/{kind}",
            get(document),
        )
        .route("/api/durable/submissions/{id}", get(submission))
        .route(
            "/api/durable/submissions/{id}/abort",
            post(abort_submission),
        )
        .route("/api/durable/task-graph", get(task_graph))
        .route("/api/durable/tasks/{id}/retry", post(retry_task))
        .route("/api/durable/tasks/{id}/abort", post(abort_task))
        .route("/api/durable/usage", get(usage))
        .with_state(Arc::new(state))
}

fn ctx() -> Ctx {
    Ctx::background()
}

fn error(e: impl std::fmt::Display) -> Json<Value> {
    Json(json!({ "error": e.to_string() }))
}

#[derive(Debug, Deserialize)]
struct CreateConversationBody {
    #[serde(default)]
    agent: Option<AgentConfig>,
}

async fn create_conversation(
    State(state): State<Arc<DurableState>>,
    body: Option<Json<CreateConversationBody>>,
) -> (axum::http::StatusCode, Json<Value>) {
    let agent = body.and_then(|Json(b)| b.agent);
    match state
        .harness
        .create_conversation(phoenix_durable_core::Ownership::Ownerless, agent, &ctx())
        .await
    {
        Ok(handle) => (
            axum::http::StatusCode::CREATED,
            Json(json!({ "id": handle.id() })),
        ),
        Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, error(e)),
    }
}

async fn conversation_view(
    State(state): State<Arc<DurableState>>,
    Path(id): Path<String>,
) -> Json<Value> {
    let harness = &state.harness;
    if !harness.all_entries(&id).is_empty() || harness.doc(&id, DOC_AGENT).is_some() {
        let (entries, docs) = harness.conversation(&id).view();
        let run = harness
            .active_generation_task(&id)
            .map(|t| json!({ "id": t.id, "status": t.status }));
        Json(json!({
            "id": id,
            "entries": entries,
            "documents": docs,
            "run": run,
        }))
    } else {
        Json(json!({ "id": id, "error": "not found" }))
    }
}

#[derive(Debug, Deserialize)]
struct SubmitBody {
    content: String,
    #[serde(default)]
    attachments: Vec<Value>,
    #[serde(default)]
    request_id: Option<String>,
    /// steer | follow_up | reject
    #[serde(default)]
    when_busy: Option<String>,
    #[serde(default)]
    wait: bool,
}

async fn submit(
    State(state): State<Arc<DurableState>>,
    Path(id): Path<String>,
    Json(body): Json<SubmitBody>,
) -> (axum::http::StatusCode, Json<Value>) {
    let when_busy = body.when_busy.as_deref().and_then(|s| match s {
        "steer" => Some(WhenBusy::Steer),
        "follow_up" => Some(WhenBusy::FollowUp),
        "reject" => Some(WhenBusy::Reject),
        _ => None,
    });
    let handle = state.harness.conversation(&id);
    match handle
        .submit(
            SubmitInput {
                content: body.content,
                attachments: body.attachments,
                request_id: body.request_id,
                when_busy,
            },
            &ctx(),
        )
        .await
    {
        Ok(submission) => {
            if body.wait {
                match submission.wait(&ctx()).await {
                    Ok(settled) => (
                        axum::http::StatusCode::OK,
                        Json(serde_json::to_value(&settled).unwrap_or(json!({}))),
                    ),
                    Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, error(e)),
                }
            } else {
                (
                    axum::http::StatusCode::ACCEPTED,
                    Json(json!({ "submission_id": submission.id() })),
                )
            }
        }
        Err(phoenix_durable_core::HarnessError::ConversationBusy(_)) => (
            axum::http::StatusCode::CONFLICT,
            error("conversation is busy"),
        ),
        Err(e) => (axum::http::StatusCode::BAD_REQUEST, error(e)),
    }
}

async fn configure(
    State(state): State<Arc<DurableState>>,
    Path(id): Path<String>,
    Json(agent): Json<AgentConfig>,
) -> Json<Value> {
    match state
        .harness
        .conversation(&id)
        .configure(agent, &ctx())
        .await
    {
        Ok(seq) => Json(json!({ "committed": seq })),
        Err(e) => error(e),
    }
}

#[axum::debug_handler]
async fn reset(
    State(state): State<Arc<DurableState>>,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> Json<Value> {
    let note = body.and_then(|Json(v)| v.get("note").and_then(|n| n.as_str()).map(String::from));
    match state.harness.conversation(&id).reset(note, &ctx()).await {
        Ok(seq) => Json(json!({ "committed": seq })),
        Err(e) => error(e),
    }
}

#[derive(Debug, Deserialize)]
struct CompactBody {
    #[serde(default)]
    instructions: Option<String>,
}

async fn compact(
    State(state): State<Arc<DurableState>>,
    Path(id): Path<String>,
    body: Option<Json<CompactBody>>,
) -> Json<Value> {
    let instructions = body.and_then(|Json(b)| b.instructions);
    match state
        .harness
        .conversation(&id)
        .compact(instructions, &ctx())
        .await
    {
        Ok(task_id) => Json(json!({ "task_id": task_id })),
        Err(e) => error(e),
    }
}

#[axum::debug_handler]
async fn abort(State(state): State<Arc<DurableState>>, Path(id): Path<String>) -> Json<Value> {
    match state.harness.conversation(&id).abort(&ctx()).await {
        Ok(()) => Json(json!({ "aborted": true })),
        Err(e) => error(e),
    }
}

/// SSE structural view: snapshot events then live commit events.
async fn watch(
    State(state): State<Arc<DurableState>>,
    Path(id): Path<String>,
) -> Sse<impl Stream<Item = Result<Event, std::convert::Infallible>>> {
    let (entries, docs, mut rx) = state.harness.watch(&id);
    let snapshot = Event::default()
        .event("snapshot")
        .data(json!({ "entries": entries, "documents": docs }).to_string());
    let initial = futures_util::stream::once(async move { Ok(snapshot) });
    let live = tokio_stream::wrappers::BroadcastStream::new(rx).filter_map(|item| async move {
        match item {
            Ok(event) => Some(Ok::<_, std::convert::Infallible>(
                Event::default().data(json!({ "event": format!("{event:?}") }).to_string()),
            )),
            Err(_) => None,
        }
    });
    Sse::new(initial.chain(live)).keep_alive(KeepAlive::default())
}

async fn conversation_events(
    State(state): State<Arc<DurableState>>,
    Path(id): Path<String>,
) -> Sse<impl Stream<Item = Result<Event, std::convert::Infallible>>> {
    let rx = state.harness.watch_events();
    let live = tokio_stream::wrappers::BroadcastStream::new(rx).filter_map(move |item| {
        let id = id.clone();
        async move {
            match item {
                Ok(event) if event.conversation_id == id => {
                    Some(Ok::<_, std::convert::Infallible>(
                        Event::default()
                            .event(format!("{:?}", event.kind))
                            .data(serde_json::to_string(&event).unwrap_or_default()),
                    ))
                }
                _ => None,
            }
        }
    });
    Sse::new(live).keep_alive(KeepAlive::default())
}

async fn document(
    State(state): State<Arc<DurableState>>,
    Path((conversation, kind)): Path<(String, String)>,
) -> Json<Value> {
    match state.harness.doc(&conversation, &kind) {
        Some(data) => Json(json!({ "conversation": conversation, "kind": kind, "data": data })),
        None => error("document not found"),
    }
}

async fn submission(State(state): State<Arc<DurableState>>, Path(id): Path<String>) -> Json<Value> {
    match state.harness.submission(&id) {
        Some(submission) => Json(serde_json::to_value(&submission).unwrap_or(json!({}))),
        None => error("submission not found"),
    }
}

async fn abort_submission(
    State(state): State<Arc<DurableState>>,
    Path(id): Path<String>,
) -> Json<Value> {
    let harness = &state.harness;
    match harness.submission(&id) {
        Some(_) => {
            let handle =
                phoenix_durable_core::SubmissionHandle::restore(harness.clone(), id.clone());
            match handle.abort(&ctx()).await {
                Ok(()) => Json(json!({ "withdrawn": true })),
                Err(e) => error(e),
            }
        }
        None => error("submission not found"),
    }
}

#[derive(Debug, Serialize)]
struct TaskGraphNode {
    id: String,
    kind: String,
    status: phoenix_durable_core::TaskStatus,
    owner: phoenix_durable_core::Ownership,
    conversation_id: Option<String>,
    background: bool,
    restarts: u32,
}

async fn task_graph(State(state): State<Arc<DurableState>>) -> Json<Value> {
    let nodes: Vec<TaskGraphNode> = state
        .harness
        .task_graph()
        .into_iter()
        .map(|t| TaskGraphNode {
            id: t.id,
            kind: t.kind,
            status: t.status,
            owner: t.owner,
            conversation_id: t.conversation_id,
            background: t.background,
            restarts: t.restarts,
        })
        .collect();
    Json(json!({ "tasks": nodes }))
}

async fn retry_task(State(state): State<Arc<DurableState>>, Path(id): Path<String>) -> Json<Value> {
    match state.harness.retry_task(&id).await {
        Ok(()) => Json(json!({ "retried": true })),
        Err(e) => error(e),
    }
}

#[axum::debug_handler]
async fn abort_task(State(state): State<Arc<DurableState>>, Path(id): Path<String>) -> Json<Value> {
    match state.harness.abort_task(&id).await {
        Ok(()) => Json(json!({ "aborted": true })),
        Err(e) => error(e),
    }
}

#[derive(Debug, Deserialize)]
struct UsageQuery {
    #[serde(default)]
    conversation: Option<String>,
}

async fn usage(
    State(state): State<Arc<DurableState>>,
    Query(query): Query<UsageQuery>,
) -> Json<Value> {
    match query.conversation {
        Some(conversation) => {
            let usage = state.harness.usage(&conversation);
            Json(serde_json::to_value(usage).unwrap_or(json!({})))
        }
        None => {
            // Session-wide totals: fold over all conversations.
            let mut total = phoenix_durable_core::doc::UsageDoc::default();
            for conversation in state.harness.conversation_ids() {
                let usage = state.harness.usage(&conversation);
                total.input_tokens += usage.input_tokens;
                total.output_tokens += usage.output_tokens;
                total.requests += usage.requests;
            }
            Json(serde_json::to_value(total).unwrap_or(json!({})))
        }
    }
}
