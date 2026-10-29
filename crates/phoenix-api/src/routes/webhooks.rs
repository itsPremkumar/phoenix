//! The GitHub webhook route.
//!
//! A webhook turns a repository event into a turn. Two rules make it safe to expose:
//!
//! * The payload is **verified** with the shared secret before anything is read out of
//!   it. The signature is compared in constant time, and a missing or wrong signature is
//!   refused without touching the body.
//! * The **event is narrowed** before it becomes a prompt. An event that is not in the
//!   configured list is acknowledged and ignored, so an operator decides which events may
//!   start work.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use uuid::Uuid;

use crate::AppState;

/// The webhook routes.
pub fn router() -> Router<AppState> {
    Router::new().route("/api/webhooks/github", post(github_webhook))
}

/// The header GitHub signs the payload with.
const SIGNATURE_HEADER: &str = "x-hub-signature-256";
/// The header that names the event.
const EVENT_HEADER: &str = "x-github-event";
/// GitHub's stable delivery identifier, used to make retries idempotent.
const DELIVERY_HEADER: &str = "x-github-delivery";

/// Verify the payload's signature.
///
/// The comparison is constant time: a timing difference must not tell an attacker whether
/// the prefix of the signature was right.
fn verify(secret: &str, body: &[u8], signature: &str) -> bool {
    let Some(provided) = signature.strip_prefix("sha256=") else {
        return false;
    };
    let Ok(provided) = hex::decode(provided.trim()) else {
        return false;
    };
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
        .expect("HMAC accepts a key of any length");
    mac.update(body);
    mac.verify_slice(&provided).is_ok()
}

/// The turn prompt for one event.
fn prompt_for(event: &str, payload: &Value) -> Option<String> {
    let repository = payload
        .get("repository")
        .and_then(|repository| repository.get("full_name"))
        .and_then(Value::as_str)
        .unwrap_or("an unknown repository");
    let action = payload.get("action").and_then(Value::as_str).unwrap_or("");
    let (kind, number, title, body) = match event {
        "pull_request" => {
            let pull = payload.get("pull_request");
            (
                "pull request",
                pull.and_then(|pull| pull.get("number"))
                    .and_then(Value::as_u64),
                pull.and_then(|pull| pull.get("title"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                pull.and_then(|pull| pull.get("body"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            )
        }
        "issue" => {
            let issue = payload.get("issue");
            (
                "issue",
                issue
                    .and_then(|issue| issue.get("number"))
                    .and_then(Value::as_u64),
                issue
                    .and_then(|issue| issue.get("title"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                issue
                    .and_then(|issue| issue.get("body"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            )
        }
        "issue_comment" | "pull_request_review_comment" => {
            let comment = payload.get("comment");
            (
                "comment",
                comment
                    .and_then(|comment| comment.get("id"))
                    .and_then(Value::as_u64),
                comment
                    .and_then(|comment| comment.get("body"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                "",
            )
        }
        "release" => {
            let release = payload.get("release");
            (
                "release",
                None,
                release
                    .and_then(|release| release.get("tag_name"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                release
                    .and_then(|release| release.get("body"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            )
        }
        "push" => {
            let commits = payload
                .get("commits")
                .and_then(Value::as_array)
                .map(|commits| commits.len())
                .unwrap_or(0);
            let reference = payload
                .get("ref")
                .and_then(Value::as_str)
                .unwrap_or("an unknown ref");
            return Some(format!(
                "The repository {repository} received a push to {reference} with {commits} commit(s). \
Review the change and report what changed and whether it needs attention."
            ));
        }
        _ => return None,
    };
    let number = match number {
        Some(number) => format!("#{number}"),
        None => String::new(),
    };
    let mut prompt =
        format!("The repository {repository} received a {kind} event ({action}){number}: {title}.");
    if !body.trim().is_empty() {
        prompt.push_str("\n\n");
        prompt.push_str(&body.trim());
    }
    prompt.push_str(
        "\n\nRead the change in the workspace and report what it does and whether it is safe to merge.",
    );
    Some(prompt)
}

/// Receive a GitHub event and start a turn for it.
async fn github_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(secret) = state.config.webhooks.github_secret.as_ref() else {
        // Without a secret the endpoint is closed: an unverified payload is never read.
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the GitHub webhook is not configured",
        );
    };
    let signature = headers
        .get(SIGNATURE_HEADER)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !verify(secret.expose(), &body, signature) {
        return crate::api_error(
            StatusCode::UNAUTHORIZED,
            "the webhook signature is not valid",
        );
    }
    let event = headers
        .get(EVENT_HEADER)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .trim()
        .to_string();
    if event.is_empty() {
        return crate::api_error(StatusCode::BAD_REQUEST, "the event header is missing");
    }
    let allowed = &state.config.webhooks.github_events;
    if !allowed.is_empty() && !allowed.iter().any(|name| name.trim() == event) {
        // The event is acknowledged and ignored: the operator did not ask for it.
        return Json(json!({"accepted": true, "event": event, "started": false})).into_response();
    }
    let payload: Value = match serde_json::from_slice(&body) {
        Ok(payload) => payload,
        Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "the payload is not JSON"),
    };
    let Some(prompt) = prompt_for(&event, &payload) else {
        return Json(json!({"accepted": true, "event": event, "started": false})).into_response();
    };
    let delivery_id = headers
        .get(DELIVERY_HEADER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value.trim()).ok());
    let Some(delivery_id) = delivery_id else {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "the GitHub delivery header must contain a valid UUID",
        );
    };
    let workspace = state
        .config
        .webhooks
        .github_workspace
        .clone()
        .or_else(|| state.config.security.workspace_roots.first().cloned());
    let title = format!("GitHub {event}");
    let thread_id = phoenix_core::ThreadId::from_uuid(delivery_id);
    let run_id = phoenix_core::RunId::from_uuid(delivery_id);
    let conversations = state
        .conversation_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()));
    match conversations.get_thread(thread_id).await {
        Ok(Some(_)) => {}
        Ok(None) => {
            let workspace = workspace
                .as_ref()
                .map(|path| path.to_string_lossy().to_string());
            if let Err(create_error) = conversations
                .create_thread(thread_id, Some(title.as_str()), workspace.as_deref())
                .await
            {
                // A concurrent retry may have won the unique-ID race. Accept it only if
                // the durable row can now be read; otherwise return the storage failure.
                match conversations.get_thread(thread_id).await {
                    Ok(Some(_)) => {}
                    Ok(None) | Err(_) => {
                        return crate::phoenix_error(create_error);
                    }
                }
            }
        }
        Err(error) => return crate::phoenix_error(error),
    }
    // Persist and start through the normal run lifecycle. If capacity is full, GitHub
    // receives 429 and can retry this same delivery ID without creating duplicate work.
    let started = match state
        .agent
        .start_api_run(run_id, thread_id, prompt, None)
        .await
    {
        Ok(started) => started,
        Err(phoenix_core::PhoenixError::RateLimited {
            provider,
            retry_after_ms,
        }) if provider == "gateway_run_capacity_exhausted" => {
            let retry_after = retry_after_ms.saturating_add(999) / 1_000;
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(axum::http::header::RETRY_AFTER, retry_after.to_string())],
                Json(json!({"detail":"Phoenix is at its active run limit; retry this delivery."})),
            )
                .into_response();
        }
        Err(error) => return crate::phoenix_error(error),
    };
    Json(json!({
        "accepted": true,
        "event": event,
        "started": started,
        "thread_id": thread_id.to_string(),
    }))
    .into_response()
}
