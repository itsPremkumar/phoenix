//! Authenticated live browser transport for an existing thread-scoped Phoenix browser.
//!
//! The socket only accepts the browser input vocabulary implemented by the browser tool;
//! arbitrary DevTools methods and script evaluation are intentionally not exposed here.

use std::sync::atomic::{AtomicUsize, Ordering};

use axum::extract::{
    ws::{Message, WebSocket, WebSocketUpgrade},
    FromRequestParts, Request, State,
};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use phoenix_core::ThreadId;
use phoenix_security::identity::{Action, Principal, Resource};
use phoenix_storage_surrealdb::{OwnedResource, Ownership};
use serde_json::{json, Value};
use tokio::time::{self, Duration, MissedTickBehavior};

use crate::AppState;

const MAX_ACTIVE_BROWSER_STREAMS: usize = 32;
const MAX_CONTROL_MESSAGE_BYTES: usize = 64 * 1024;
const JSON_FRAME_LIMIT_BYTES: usize = 12 * 1024 * 1024;
static ACTIVE_BROWSER_STREAMS: AtomicUsize = AtomicUsize::new(0);

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/api/threads/{thread_id}/browser/stream",
        get(browser_stream),
    )
}

async fn browser_stream(State(state): State<AppState>, request: Request) -> Response {
    let (mut parts, _body) = request.into_parts();
    let principal = parts
        .extensions
        .get::<Principal>()
        .cloned()
        .unwrap_or_else(Principal::anonymous);
    if !crate::routes::browser::origin_allowed(&state, &parts) {
        return crate::api_error(StatusCode::FORBIDDEN, "WebSocket Origin is not allowed");
    }
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        Resource::Runs,
        Action::Execute,
    ) {
        return response;
    }
    let path = parts.uri.path();
    let Some(raw_thread_id) = path
        .strip_prefix("/api/threads/")
        .and_then(|suffix| suffix.strip_suffix("/browser/stream"))
    else {
        return crate::api_error(StatusCode::BAD_REQUEST, "invalid browser stream path");
    };
    let thread_id = match raw_thread_id.parse::<ThreadId>() {
        Ok(thread_id) => thread_id,
        Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid thread id"),
    };
    match state
        .ownership_repository
        .check_ownership(OwnedResource::Threads, raw_thread_id, &principal)
        .await
    {
        Ok(Ownership::Owned) => {}
        Ok(Ownership::Foreign) => {
            return crate::api_error(
                StatusCode::FORBIDDEN,
                "this thread belongs to another account",
            );
        }
        Ok(Ownership::Missing) => {
            return crate::api_error(StatusCode::NOT_FOUND, "thread not found");
        }
        Err(error) => return crate::phoenix_error(error),
    }
    if !state
        .tools
        .specs()
        .iter()
        .any(|spec| spec.name == phoenix_tools::browser::NAVIGATE_TOOL)
    {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "browser streaming is disabled; enable the Phoenix browser toolset",
        );
    }
    let query: std::collections::HashMap<String, String> = parts
        .uri
        .query()
        .map(|query| {
            url::form_urlencoded::parse(query.as_bytes())
                .into_owned()
                .collect()
        })
        .unwrap_or_default();
    let binary_frames = match query.get("frame_format").map(String::as_str) {
        None => false,
        Some("binary") => true,
        Some(_) => {
            return crate::api_error(
                StatusCode::BAD_REQUEST,
                "frame_format must be binary when supplied",
            );
        }
    };
    let seed_url = query.get("seed").cloned();
    if let Some(seed) = &seed_url {
        if seed.len() > 8 * 1024 || !(seed.starts_with("http://") || seed.starts_with("https://")) {
            return crate::api_error(
                StatusCode::BAD_REQUEST,
                "seed must be an absolute http(s) URL of at most 8192 bytes",
            );
        }
    }
    if ACTIVE_BROWSER_STREAMS
        .try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
            (active < MAX_ACTIVE_BROWSER_STREAMS).then_some(active + 1)
        })
        .is_err()
    {
        return crate::api_error(
            StatusCode::TOO_MANY_REQUESTS,
            "browser stream capacity is full",
        );
    }
    let permit = BrowserStreamPermit;
    let upgrade = match WebSocketUpgrade::from_request_parts(&mut parts, &state).await {
        Ok(upgrade) => upgrade,
        Err(rejection) => return rejection.into_response(),
    };
    let owner_id = crate::memory_owner_for_principal(&principal);
    let thread_key = thread_id.to_string();
    let state_for_socket = state.clone();
    upgrade
        .max_message_size(JSON_FRAME_LIMIT_BYTES)
        .max_frame_size(JSON_FRAME_LIMIT_BYTES)
        .on_upgrade(move |socket| async move {
            let _permit = permit;
            serve_browser_stream(
                socket,
                state_for_socket,
                owner_id,
                thread_key,
                seed_url,
                binary_frames,
            )
            .await;
        })
        .into_response()
}

struct BrowserStreamPermit;

impl Drop for BrowserStreamPermit {
    fn drop(&mut self) {
        ACTIVE_BROWSER_STREAMS.fetch_sub(1, Ordering::AcqRel);
    }
}

async fn serve_browser_stream(
    mut socket: WebSocket,
    state: AppState,
    owner_id: String,
    thread_id: String,
    seed_url: Option<String>,
    binary_frames: bool,
) {
    if let Err(error) = state
        .tools
        .browser_live_open(owner_id.clone(), thread_id.clone(), seed_url)
        .await
    {
        tracing::warn!(%error, "could not open thread-scoped browser stream");
        let _ = socket
            .send(Message::Text(
                json!({"type":"error","message":"browser session could not be opened"})
                    .to_string()
                    .into(),
            ))
            .await;
        let _ = socket.send(Message::Close(None)).await;
        return;
    }
    if socket
        .send(Message::Text(json!({"type":"status","state":"connected","frame_format":if binary_frames {"binary"} else {"json-base64"}}).to_string().into()))
        .await
        .is_err()
    {
        return;
    }

    let mut interval = time::interval(Duration::from_millis(250));
    interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut last_url = String::new();
    loop {
        tokio::select! {
            _ = interval.tick() => {
                match state.tools.browser_live_frame(owner_id.clone(), thread_id.clone()).await {
                    Ok((bytes, url, title)) => {
                        if url != last_url {
                            last_url = url.clone();
                            let metadata = json!({"type":"url","url":url,"title":title});
                            if socket.send(Message::Text(metadata.to_string().into())).await.is_err() { break; }
                        }
                        let message = if binary_frames {
                            Message::Binary(bytes.into())
                        } else {
                            Message::Text(json!({"type":"frame","data":base64::engine::general_purpose::STANDARD.encode(bytes)}).to_string().into())
                        };
                        if socket.send(message).await.is_err() { break; }
                    }
                    Err(error) => {
                        tracing::warn!(%error, "browser stream frame capture failed");
                        let _ = socket.send(Message::Text(json!({"type":"error","message":"browser frame capture failed"}).to_string().into())).await;
                        break;
                    }
                }
            }
            incoming = socket.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if text.len() > MAX_CONTROL_MESSAGE_BYTES {
                            let _ = socket.send(Message::Text(json!({"type":"error","message":"control message exceeds 64 KiB"}).to_string().into())).await;
                            continue;
                        }
                        let event: Value = match serde_json::from_str::<Value>(&text) {
                            Ok(event) if event.is_object() => event,
                            _ => {
                                let _ = socket.send(Message::Text(json!({"type":"error","message":"control message must be a JSON object"}).to_string().into())).await;
                                continue;
                            }
                        };
                        match state.tools.browser_live_input(owner_id.clone(), thread_id.clone(), event).await {
                            Ok(()) => {}
                            Err(error) => {
                                let _ = socket.send(Message::Text(json!({"type":"input_error","message":error}).to_string().into())).await;
                            }
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        if socket.send(Message::Pong(payload)).await.is_err() { break; }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(Message::Binary(_))) => {
                        let _ = socket.send(Message::Text(json!({"type":"error","message":"binary control messages are not supported"}).to_string().into())).await;
                    }
                    Some(Ok(Message::Pong(_))) => {}
                }
            }
        }
    }
}
