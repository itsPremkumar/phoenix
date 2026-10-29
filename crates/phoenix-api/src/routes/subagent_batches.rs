//! Owner-scoped, SurrealDB-backed subagent batches exposed at Alpha's thread API paths.
//!
//! Batch records use Phoenix's generic capability ledger, which is persisted by the
//! SurrealDB adapter. Each item dispatches a real Phoenix child run. Reads reconcile
//! run outcomes and admit queued work, so the shared frontend's existing polling loop
//! also drives bounded progress without a second database or a pretend worker.

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_core::{RunId, ThreadId};
use phoenix_identity::{Action, Principal, Resource};
use phoenix_storage::capability_ledger::{CapabilityLedger, LedgerRecord};
use phoenix_storage::{ConversationRepository, RunRepository};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::str::FromStr;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use crate::AppState;

const BATCHES: &str = "thread_subagent_batch";
const MAX_BATCH_ITEMS: usize = 100;
const MAX_CONCURRENT_ITEMS: usize = 2;
const STALE_LEASE_SECONDS: f64 = 300.0;
static ACTIVE_BATCH_WORKERS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/threads/{thread_id}/subagent-batches",
            get(list_batches).post(create_batch),
        )
        .route(
            "/api/threads/{thread_id}/subagent-batches/{batch_id}",
            get(get_batch),
        )
        .route(
            "/api/threads/{thread_id}/subagent-batches/{batch_id}/items",
            get(list_items),
        )
        .route(
            "/api/threads/{thread_id}/subagent-batches/{batch_id}/pause",
            post(pause_batch),
        )
        .route(
            "/api/threads/{thread_id}/subagent-batches/{batch_id}/resume",
            post(resume_batch),
        )
        .route(
            "/api/threads/{thread_id}/subagent-batches/{batch_id}/cancel",
            post(cancel_batch),
        )
        .route(
            "/api/threads/{thread_id}/subagent-batches/{batch_id}/items/{item_id}/retry",
            post(retry_item),
        )
        .route(
            "/api/threads/{thread_id}/subagent-batches/{batch_id}/results.jsonl",
            get(export_results),
        )
}

#[derive(Debug, Deserialize)]
struct BatchQuery {
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    20
}

fn valid_batch_limit(limit: usize) -> bool {
    (1..=100).contains(&limit)
}

fn valid_item_page(limit: usize) -> bool {
    (1..=500).contains(&limit)
}

/// Keep user-controlled path segments out of response headers. Phoenix-generated
/// batch ids use only this alphabet; malformed legacy ids receive a fixed name.
fn export_filename(id: &str) -> String {
    if !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        format!("{id}-results.jsonl")
    } else {
        "batch-results.jsonl".to_owned()
    }
}

#[derive(Debug, Deserialize)]
struct ItemQuery {
    #[serde(default)]
    offset: usize,
    #[serde(default = "default_item_limit")]
    limit: usize,
    status: Option<String>,
}

fn default_item_limit() -> usize {
    100
}

#[derive(Debug, Deserialize)]
struct CreateBatchRequest {
    title: String,
    items: Vec<CreateBatchItem>,
}

#[derive(Debug, Deserialize)]
struct CreateBatchItem {
    label: String,
    prompt: String,
}

fn require_read(state: &AppState, principal: &Principal) -> Result<(), Response> {
    crate::routes::browser::require_permission(state, principal, Resource::Threads, Action::Read)
}

fn require_write(state: &AppState, principal: &Principal) -> Result<(), Response> {
    crate::routes::browser::require_permission(state, principal, Resource::Threads, Action::Write)
}

fn owner(principal: &Principal) -> String {
    crate::memory_owner_for_principal(principal)
}

fn ledger_for(
    state: &AppState,
    principal: &Principal,
) -> Result<std::sync::Arc<dyn CapabilityLedger>, Response> {
    crate::routes::parity::ledger_for(state, principal)
}

fn parse_thread_id(raw: &str) -> Result<ThreadId, Response> {
    ThreadId::from_str(raw)
        .map_err(|_| crate::api_error(StatusCode::BAD_REQUEST, "invalid thread id"))
}

async fn ensure_parent_thread(
    state: &AppState,
    principal: &Principal,
    raw: &str,
) -> Result<ThreadId, Response> {
    let thread_id = parse_thread_id(raw)?;
    let Some(repository) = state.conversation_repository.as_ref() else {
        return Err(crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "conversation repository is unavailable",
        ));
    };
    match repository
        .scoped_to(&owner(principal))
        .get_thread(thread_id.clone())
        .await
    {
        Ok(Some(_)) => Ok(thread_id),
        Ok(None) => Err(crate::routes::parity::not_found("Thread")),
        Err(error) => Err(crate::routes::parity::map_error(error)),
    }
}

fn now_seconds() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64 / 1000.0
}

fn retryable_worker_error(response: &Response) -> bool {
    let status = response.status();
    status.is_server_error()
        || matches!(
            status,
            StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS | StatusCode::CONFLICT
        )
}

fn batch_id() -> String {
    crate::routes::parity::new_id("batch")
}

fn item_id() -> String {
    crate::routes::parity::new_id("batchitem")
}

fn get_items(body: &Value) -> Vec<Value> {
    body.get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn update_item(body: &mut Value, id: &str, update: impl FnOnce(&mut Value)) -> bool {
    let Some(items) = body.get_mut("items").and_then(Value::as_array_mut) else {
        return false;
    };
    let Some(item) = items
        .iter_mut()
        .find(|item| item.get("id").and_then(Value::as_str) == Some(id))
    else {
        return false;
    };
    update(item);
    true
}

fn reset_failed_item_for_retry(item: &mut Value) -> bool {
    if item.get("status").and_then(Value::as_str) != Some("failed") {
        return false;
    }
    let attempt = json!({
        "run_id": item.get("run_id"),
        "child_thread_id": item.get("child_thread_id"),
        "error": item.get("error"),
        "ended_at": item.get("ended_at"),
    });
    if !item.get("attempts").is_some_and(Value::is_array) {
        item["attempts"] = json!([]);
    }
    if let Some(attempts) = item.get_mut("attempts").and_then(Value::as_array_mut) {
        attempts.push(attempt);
    }
    item["status"] = json!("pending");
    item["attempt_count"] = json!(0);
    item["error"] = Value::Null;
    item["result"] = Value::Null;
    item["run_id"] = Value::Null;
    item["child_thread_id"] = Value::Null;
    item["started_at"] = Value::Null;
    item["leased_at"] = Value::Null;
    item["ended_at"] = Value::Null;
    true
}

fn derive_batch_state(body: &mut Value) {
    let items = get_items(body);
    let terminal = items.iter().all(|item| {
        matches!(
            item.get("status").and_then(Value::as_str),
            Some("succeeded" | "failed" | "cancelled")
        )
    });
    let failures = items
        .iter()
        .any(|item| item.get("status").and_then(Value::as_str) == Some("failed"));
    let active = items.iter().any(|item| {
        matches!(
            item.get("status").and_then(Value::as_str),
            Some("running" | "leased" | "cancelling")
        )
    });
    let cancel_requested = body.get("cancel_requested").and_then(Value::as_bool) == Some(true);
    let paused = body.get("paused").and_then(Value::as_bool) == Some(true);
    body["status"] = json!(if cancel_requested && terminal {
        "cancelled"
    } else if terminal && failures {
        "failed"
    } else if terminal {
        "completed"
    } else if cancel_requested {
        "cancelling"
    } else if paused {
        "paused"
    } else if active {
        "running"
    } else {
        "queued"
    });
    body["updated_at"] = json!(now_seconds());
}

fn batch_not_found() -> Response {
    crate::routes::parity::not_found("Subagent batch")
}

async fn read_owned_batch(
    state: &AppState,
    principal: &Principal,
    thread_id: &ThreadId,
    id: &str,
) -> Result<(std::sync::Arc<dyn CapabilityLedger>, LedgerRecord), Response> {
    let ledger = ledger_for(state, principal)?;
    match ledger.get(BATCHES, id).await {
        Ok(Some(record))
            if record.body.get("thread_id").and_then(Value::as_str).is_some_and(|value| value == thread_id.to_string()) =>
        {
            Ok((ledger, record))
        }
        Ok(Some(_)) | Ok(None) => Err(batch_not_found()),
        Err(error) => Err(crate::routes::parity::map_error(error)),
    }
}

async fn persist_batch(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    record: &LedgerRecord,
    mut body: Value,
    event: &str,
    event_body: Value,
) -> Result<LedgerRecord, Response> {
    derive_batch_state(&mut body);
    let state = body
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("queued")
        .to_owned();
    let (updated, _) = ledger
        .put_and_append_event(
            BATCHES,
            &record.record_id,
            &state,
            body,
            Some(record.version),
            event,
            event_body,
        )
        .await
        .map_err(crate::routes::parity::map_error)?;
    Ok(updated)
}

/// Reconcile finished child runs and dispatch up to two queued items. Every task
/// transition is persisted with optimistic concurrency before its side effect.
async fn advance_batch(
    state: &AppState,
    principal: &Principal,
    thread_id: &ThreadId,
    mut record: LedgerRecord,
) -> Result<LedgerRecord, Response> {
    let ledger = ledger_for(state, principal)?;
    let owner_id = owner(principal);
    let Some(repository) = state.run_repository.as_ref() else {
        return Err(crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "run repository is unavailable",
        ));
    };
    let runs = repository.scoped_to(&owner_id);
    let mut body = record.body.clone();
    let items = get_items(&body);
    let mut changed = false;
    for item in items {
        let status = item
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !matches!(status, "running" | "leased" | "cancelling") {
            continue;
        }
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let Some(raw_run) = item.get("run_id").and_then(Value::as_str) else {
            update_item(&mut body, &id, |item| {
                let cancelled = status == "cancelling";
                item["status"] = json!(if cancelled { "cancelled" } else { "failed" });
                if !cancelled {
                    item["error"] =
                        json!("Active batch item has no run identifier; retry is available.");
                }
                item["ended_at"] = json!(now_seconds());
            });
            changed = true;
            continue;
        };
        let run_id = match RunId::from_str(raw_run) {
            Ok(id) => id,
            Err(_) => {
                update_item(&mut body, &id, |item| {
                    item["status"] = json!("failed");
                    item["error"] = json!(
                        "Stored batch item has an invalid run identifier; retry is available."
                    );
                    item["ended_at"] = json!(now_seconds());
                });
                changed = true;
                continue;
            }
        };
        let run = runs
            .get_run(run_id)
            .await
            .map_err(crate::routes::parity::map_error)?;
        match run {
            Some(run)
                if run.thread_id
                    == item
                        .get("child_thread_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default() =>
            {
                match run.state.as_str() {
                    "completed" => {
                        update_item(&mut body, &id, |item| {
                            item["status"] = json!("succeeded");
                            item["result"] = json!(run.output.unwrap_or_default());
                            item["ended_at"] = json!(now_seconds());
                        });
                        changed = true;
                    }
                    "failed" => {
                        update_item(&mut body, &id, |item| {
                            item["status"] = json!("failed");
                            item["error"] =
                                json!(run.error.unwrap_or_else(|| "Phoenix run failed".to_owned()));
                            item["ended_at"] = json!(now_seconds());
                        });
                        changed = true;
                    }
                    "cancelled" => {
                        update_item(&mut body, &id, |item| {
                            item["status"] = json!("cancelled");
                            item["ended_at"] = json!(now_seconds());
                        });
                        changed = true;
                    }
                    _ if status == "cancelling" => {
                        // Cancellation is durable intent. Re-issue it from the
                        // worker because the control request may have raced run
                        // creation or the process may have stopped after writing
                        // the intent but before reaching the run repository.
                        runs.request_run_cancellation(run_id)
                            .await
                            .map_err(crate::routes::parity::map_error)?;
                    }
                    _ => {}
                }
            }
            Some(_) => {
                update_item(&mut body, &id, |item| {
                    item["status"] = json!("failed");
                    item["error"] = json!("Stored batch run does not belong to its recorded child thread; retry is available.");
                    item["ended_at"] = json!(now_seconds());
                });
                changed = true;
            }
            None if matches!(status, "leased" | "cancelling") => {
                let leased_at = item.get("leased_at").and_then(Value::as_f64).unwrap_or(0.0);
                if leased_at > 0.0 && now_seconds() - leased_at >= STALE_LEASE_SECONDS {
                    update_item(&mut body, &id, |item| {
                        let cancelled = status == "cancelling";
                        item["status"] = json!(if cancelled { "cancelled" } else { "failed" });
                        if !cancelled {
                            item["error"] = json!("No Phoenix run record appeared within five minutes; retry is available after confirming execution did not start.");
                        }
                        item["ended_at"] = json!(now_seconds());
                    });
                    changed = true;
                }
            }
            _ => {}
        }
    }
    if changed {
        record = persist_batch(
            &ledger,
            &record,
            body,
            "batch_runs_reconciled",
            json!({"thread_id": thread_id}),
        )
        .await?;
    }

    let mut body = record.body.clone();
    if body.get("paused").and_then(Value::as_bool) == Some(true)
        || body.get("cancel_requested").and_then(Value::as_bool) == Some(true)
    {
        return Ok(record);
    }
    let running = get_items(&body)
        .iter()
        .filter(|item| {
            matches!(
                item.get("status").and_then(Value::as_str),
                Some("running" | "leased")
            )
        })
        .count();
    let slots = MAX_CONCURRENT_ITEMS.saturating_sub(running);
    if slots == 0 {
        return Ok(record);
    }
    let pending: Vec<Value> = get_items(&body)
        .into_iter()
        .filter(|item| item.get("status").and_then(Value::as_str) == Some("pending"))
        .take(slots)
        .collect();
    let Some(conversations) = state.conversation_repository.as_ref() else {
        return Err(crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "conversation repository is unavailable",
        ));
    };
    let conversations = conversations.scoped_to(&owner_id);

    for candidate in pending {
        let id = candidate
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let label = candidate
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or("Subagent task")
            .to_owned();
        let prompt = candidate
            .get("prompt")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let child_thread = ThreadId::new();
        let run_id = RunId::new();
        let mut claimed = record.body.clone();
        update_item(&mut claimed, &id, |item| {
            item["status"] = json!("leased");
            item["run_id"] = json!(run_id.to_string());
            item["child_thread_id"] = json!(child_thread.to_string());
            item["leased_at"] = json!(now_seconds());
            item["attempt_count"] = json!(item
                .get("attempt_count")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .saturating_add(1));
        });
        record = persist_batch(
            &ledger,
            &record,
            claimed,
            "batch_item_leased",
            json!({"item_id": id, "run_id": run_id.to_string()}),
        )
        .await?;
        if let Err(error) = conversations
            .create_thread(child_thread.clone(), Some(&label), None)
            .await
        {
            let mut failed = record.body.clone();
            update_item(&mut failed, &id, |item| {
                item["status"] = json!("failed");
                item["error"] = json!(error.public_message());
                item["ended_at"] = json!(now_seconds());
            });
            record = persist_batch(
                &ledger,
                &record,
                failed,
                "batch_item_start_failed",
                json!({"item_id": id}),
            )
            .await?;
            continue;
        }
        match state
            .agent
            .clone()
            .with_memory_owner(&owner_id)
            .start_api_run(run_id.clone(), child_thread.clone(), prompt, None)
            .await
        {
            Ok(_) => {
                let mut running_body = record.body.clone();
                update_item(&mut running_body, &id, |item| {
                    item["status"] = json!("running");
                    item["started_at"] = json!(now_seconds());
                });
                record = persist_batch(&ledger, &record, running_body, "batch_item_started", json!({
                    "item_id": id, "run_id": run_id.to_string(), "child_thread_id": child_thread.to_string(),
                })).await?;
            }
            Err(error) => {
                let mut failed = record.body.clone();
                update_item(&mut failed, &id, |item| {
                    item["status"] = json!("failed");
                    item["error"] = json!(error.public_message());
                    item["ended_at"] = json!(now_seconds());
                });
                record = persist_batch(
                    &ledger,
                    &record,
                    failed,
                    "batch_item_start_failed",
                    json!({"item_id": id}),
                )
                .await?;
            }
        }
    }
    Ok(record)
}

/// Run one supervised queue worker per owner/batch. Durable item leases and CAS
/// versions coordinate the worker with requests and other Phoenix processes.
fn spawn_batch_worker(state: AppState, principal: Principal, thread_id: ThreadId, id: String) {
    let key = format!("{}\0{id}", owner(&principal));
    {
        let mut active = ACTIVE_BATCH_WORKERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !active.insert(key.clone()) {
            return;
        }
    }
    tokio::spawn(async move {
        let mut failures = 0u8;
        let mut backoff = Duration::from_millis(250);
        loop {
            let record = match read_owned_batch(&state, &principal, &thread_id, &id).await {
                Ok((_, record)) => record,
                Err(response) => {
                    failures = failures.saturating_add(1);
                    if !retryable_worker_error(&response) {
                        tracing::error!(batch_id = %id, status = %response.status(), "subagent batch worker stopped after a permanent record-read error");
                        break;
                    }
                    tracing::warn!(batch_id = %id, failures, status = %response.status(), "subagent batch worker will retry a transient record-read error");
                    tokio::time::sleep(backoff).await;
                    backoff = (backoff * 2).min(Duration::from_secs(30));
                    continue;
                }
            };
            match advance_batch(&state, &principal, &thread_id, record).await {
                Ok(record) => {
                    failures = 0;
                    backoff = Duration::from_millis(250);
                    let status = record
                        .body
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let has_active_items = get_items(&record.body).iter().any(|item| {
                        matches!(
                            item.get("status").and_then(Value::as_str),
                            Some("leased" | "running" | "cancelling")
                        )
                    });
                    if matches!(status, "completed" | "failed" | "cancelled")
                        || (status == "paused" && !has_active_items)
                    {
                        break;
                    }
                }
                Err(response) => {
                    failures = failures.saturating_add(1);
                    if !retryable_worker_error(&response) {
                        tracing::error!(batch_id = %id, failures, status = %response.status(), "subagent batch worker stopped after a permanent reconcile or dispatch error");
                        break;
                    }
                    tracing::warn!(batch_id = %id, failures, status = %response.status(), "subagent batch worker will retry a transient reconcile or dispatch error");
                    tokio::time::sleep(backoff).await;
                    backoff = (backoff * 2).min(Duration::from_secs(30));
                    continue;
                }
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        ACTIVE_BATCH_WORKERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&key);
    });
}

async fn list_batches(
    State(state): State<AppState>,
    Path(raw_thread_id): Path<String>,
    principal: Principal,
    Query(query): Query<BatchQuery>,
) -> Response {
    if let Err(response) = require_read(&state, &principal) {
        return response;
    }
    let thread_id = match ensure_parent_thread(&state, &principal, &raw_thread_id).await {
        Ok(id) => id,
        Err(response) => return response,
    };
    if !valid_batch_limit(query.limit) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "limit must be between 1 and 100",
        );
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let thread_key = thread_id.to_string();
    let rows = match ledger
        .list_by_thread_id(BATCHES, &thread_key, query.limit)
        .await
    {
        Ok(rows) => rows,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let batches: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            let status = row
                .body
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !matches!(status, "completed" | "failed" | "cancelled" | "paused") {
                spawn_batch_worker(
                    state.clone(),
                    principal.clone(),
                    thread_id.clone(),
                    row.record_id.clone(),
                );
            }
            row.body
        })
        .collect();
    Json(batches).into_response()
}

async fn create_batch(
    State(state): State<AppState>,
    Path(raw_thread_id): Path<String>,
    principal: Principal,
    Json(input): Json<CreateBatchRequest>,
) -> Response {
    if let Err(response) = require_write(&state, &principal) {
        return response;
    }
    let thread_id = match ensure_parent_thread(&state, &principal, &raw_thread_id).await {
        Ok(id) => id,
        Err(response) => return response,
    };
    let title = input.title.trim();
    if title.is_empty()
        || title.len() > 300
        || input.items.is_empty()
        || input.items.len() > MAX_BATCH_ITEMS
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "title must be non-empty (max 300 bytes) and batches may contain 1 to 100 items",
        );
    }
    if input.items.iter().any(|item| {
        item.label.trim().is_empty()
            || item.label.len() > 300
            || item.prompt.trim().is_empty()
            || item.prompt.len() > 32 * 1024
    }) {
        return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "each item needs a non-empty label and prompt; labels are limited to 300 bytes and prompts to 32 KiB");
    }
    if state.run_repository.is_none() || state.conversation_repository.is_none() {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "run and conversation repositories are required to execute a subagent batch",
        );
    }
    let item_count = input.items.len();
    let id = batch_id();
    let now = now_seconds();
    let items: Vec<Value> = input
        .items
        .into_iter()
        .map(|item| {
            json!({
                "id": item_id(), "label": item.label.trim(), "prompt": item.prompt,
                "status": "pending", "attempt_count": 0, "result": Value::Null,
                "error": Value::Null, "created_at": now, "started_at": Value::Null,
                "ended_at": Value::Null, "run_id": Value::Null, "child_thread_id": Value::Null,
            })
        })
        .collect();
    let body = json!({
        "id": id, "thread_id": thread_id.to_string(), "title": title,
        "status": "queued", "paused": false, "cancel_requested": false,
        "items": items, "created_at": now, "updated_at": now,
    });
    let ledger = match ledger_for(&state, &principal) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let (record, _) = match ledger
        .put_and_append_event(
            BATCHES,
            &id,
            "queued",
            body,
            Some(0),
            "batch_created",
            json!({"thread_id": thread_id, "item_count": item_count}),
        )
        .await
    {
        Ok(result) => result,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    spawn_batch_worker(state, principal, thread_id, id);
    (StatusCode::CREATED, Json(record.body)).into_response()
}

async fn get_batch(
    State(state): State<AppState>,
    Path((raw_thread_id, id)): Path<(String, String)>,
    principal: Principal,
) -> Response {
    if let Err(response) = require_read(&state, &principal) {
        return response;
    }
    let thread_id = match ensure_parent_thread(&state, &principal, &raw_thread_id).await {
        Ok(id) => id,
        Err(response) => return response,
    };
    let (_ledger, record) = match read_owned_batch(&state, &principal, &thread_id, &id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let status = record
        .body
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !matches!(status, "completed" | "failed" | "cancelled" | "paused") {
        spawn_batch_worker(state, principal, thread_id, id.clone());
    }
    Json(record.body).into_response()
}

async fn list_items(
    State(state): State<AppState>,
    Path((raw_thread_id, id)): Path<(String, String)>,
    principal: Principal,
    Query(query): Query<ItemQuery>,
) -> Response {
    if let Err(response) = require_read(&state, &principal) {
        return response;
    }
    let thread_id = match ensure_parent_thread(&state, &principal, &raw_thread_id).await {
        Ok(id) => id,
        Err(response) => return response,
    };
    let (_, record) = match read_owned_batch(&state, &principal, &thread_id, &id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let status = record
        .body
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !matches!(status, "completed" | "failed" | "cancelled" | "paused") {
        spawn_batch_worker(state, principal, thread_id, id.clone());
    }
    if query.status.as_deref().is_some_and(|status| {
        !matches!(
            status,
            "pending"
                | "queued"
                | "leased"
                | "running"
                | "succeeded"
                | "failed"
                | "cancelled"
                | "cancelling"
        )
    }) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "unknown batch item status",
        );
    }
    if !valid_item_page(query.limit) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "limit must be between 1 and 500",
        );
    }
    let items: Vec<Value> = get_items(&record.body)
        .into_iter()
        .filter(|item| {
            query
                .status
                .as_deref()
                .is_none_or(|status| item.get("status").and_then(Value::as_str) == Some(status))
        })
        .skip(query.offset)
        .take(query.limit)
        .map(|mut item| {
            item.as_object_mut().map(|o| o.remove("prompt"));
            item
        })
        .collect();
    Json(items).into_response()
}

async fn mutate_batch(
    state: &AppState,
    principal: &Principal,
    thread_id: &ThreadId,
    id: &str,
    action: &str,
) -> Result<LedgerRecord, Response> {
    let (ledger, record) = read_owned_batch(state, principal, thread_id, id).await?;
    let mut body = record.body.clone();
    match action {
        "pause" => {
            if body.get("cancel_requested").and_then(Value::as_bool) == Some(true) {
                return Err(crate::api_error(
                    StatusCode::CONFLICT,
                    "a cancelling batch cannot be paused",
                ));
            }
            body["paused"] = json!(true);
        }
        "resume" => {
            if body.get("cancel_requested").and_then(Value::as_bool) == Some(true) {
                return Err(crate::api_error(
                    StatusCode::CONFLICT,
                    "a cancelling batch cannot be resumed",
                ));
            }
            body["paused"] = json!(false);
        }
        "cancel" => {
            body["cancel_requested"] = json!(true);
            let items = get_items(&body);
            for item in items {
                let status = item
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let item_id = item
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                match status {
                    "pending" => {
                        update_item(&mut body, &item_id, |item| {
                            item["status"] = json!("cancelled")
                        });
                    }
                    "running" | "leased" => {
                        update_item(&mut body, &item_id, |item| {
                            item["status"] = json!("cancelling")
                        });
                    }
                    _ => {}
                }
            }
        }
        _ => {
            return Err(crate::api_error(
                StatusCode::BAD_REQUEST,
                "unknown batch operation",
            ))
        }
    }
    let updated = persist_batch(
        &ledger,
        &record,
        body,
        &format!("batch_{action}d"),
        json!({"thread_id": thread_id}),
    )
    .await?;
    if action == "cancel" {
        let Some(repository) = state.run_repository.as_ref() else {
            return Err(crate::api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "run repository is unavailable",
            ));
        };
        let runs = repository.scoped_to(&owner(principal));
        for item in get_items(&updated.body) {
            if item.get("status").and_then(Value::as_str) != Some("cancelling") {
                continue;
            }
            let Some(raw) = item.get("run_id").and_then(Value::as_str) else {
                continue;
            };
            let run_id = RunId::from_str(raw).map_err(|_| {
                crate::api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "stored batch contains an invalid run id",
                )
            })?;
            // A leased item may not have written its run row yet. The durable
            // cancellation intent is already saved above; the worker retries
            // once the run appears and expires a lease that never materializes.
            if let Some(run) = runs
                .get_run(run_id)
                .await
                .map_err(crate::routes::parity::map_error)?
            {
                let expected_thread = item
                    .get("child_thread_id")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if run.thread_id == expected_thread {
                    runs.request_run_cancellation(run_id)
                        .await
                        .map_err(crate::routes::parity::map_error)?;
                }
            }
        }
    }
    Ok(updated)
}

async fn control_batch(
    State(state): State<AppState>,
    Path((raw_thread_id, id)): Path<(String, String)>,
    principal: Principal,
    action: &'static str,
) -> Response {
    if let Err(response) = require_write(&state, &principal) {
        return response;
    }
    let thread_id = match ensure_parent_thread(&state, &principal, &raw_thread_id).await {
        Ok(id) => id,
        Err(response) => return response,
    };
    let updated = match mutate_batch(&state, &principal, &thread_id, &id, action).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if matches!(action, "pause" | "resume" | "cancel") {
        spawn_batch_worker(state, principal, thread_id, id.clone());
        Json(updated.body).into_response()
    } else {
        Json(updated.body).into_response()
    }
}

async fn pause_batch(
    state: State<AppState>,
    path: Path<(String, String)>,
    principal: Principal,
) -> Response {
    control_batch(state, path, principal, "pause").await
}

async fn resume_batch(
    state: State<AppState>,
    path: Path<(String, String)>,
    principal: Principal,
) -> Response {
    control_batch(state, path, principal, "resume").await
}

async fn cancel_batch(
    state: State<AppState>,
    path: Path<(String, String)>,
    principal: Principal,
) -> Response {
    control_batch(state, path, principal, "cancel").await
}

async fn retry_item(
    State(state): State<AppState>,
    Path((raw_thread_id, id, task_id)): Path<(String, String, String)>,
    principal: Principal,
) -> Response {
    if let Err(response) = require_write(&state, &principal) {
        return response;
    }
    let thread_id = match ensure_parent_thread(&state, &principal, &raw_thread_id).await {
        Ok(id) => id,
        Err(response) => return response,
    };
    let (ledger, record) = match read_owned_batch(&state, &principal, &thread_id, &id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let mut body = record.body.clone();
    let mut was_failed = false;
    update_item(&mut body, &task_id, |item| {
        was_failed = reset_failed_item_for_retry(item);
    });
    if !was_failed {
        return crate::api_error(StatusCode::CONFLICT, "only a failed item can be retried");
    }
    body["cancel_requested"] = json!(false);
    body["paused"] = json!(false);
    let updated = match persist_batch(
        &ledger,
        &record,
        body,
        "batch_item_retry_requested",
        json!({"item_id": task_id}),
    )
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };
    spawn_batch_worker(state, principal, thread_id, id);
    Json(updated.body).into_response()
}

async fn export_results(
    State(state): State<AppState>,
    Path((raw_thread_id, id)): Path<(String, String)>,
    principal: Principal,
) -> Response {
    if let Err(response) = require_read(&state, &principal) {
        return response;
    }
    let thread_id = match ensure_parent_thread(&state, &principal, &raw_thread_id).await {
        Ok(id) => id,
        Err(response) => return response,
    };
    let (_, record) = match read_owned_batch(&state, &principal, &thread_id, &id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let status = record
        .body
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !matches!(status, "completed" | "failed" | "cancelled" | "paused") {
        spawn_batch_worker(state, principal, thread_id, id.clone());
    }
    let lines = get_items(&record.body)
        .into_iter()
        .map(|mut item| {
            item.as_object_mut().map(|object| {
                object.remove("prompt");
            });
            serde_json::to_string(&item).unwrap_or_else(|_| "{}".to_owned())
        })
        .collect::<Vec<_>>()
        .join("\n");
    let body = if lines.is_empty() {
        String::new()
    } else {
        format!("{lines}\n")
    };
    let disposition = format!("attachment; filename=\"{}\"", export_filename(&id));
    let content_disposition = match HeaderValue::from_str(&disposition) {
        Ok(value) => value,
        Err(_) => {
            return crate::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not construct a safe subagent batch export header",
            );
        }
    };
    let mut response = body.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-ndjson"),
    );
    response
        .headers_mut()
        .insert(header::CONTENT_DISPOSITION, content_disposition);
    response
}

#[cfg(test)]
mod tests {
    use super::{
        export_filename, reset_failed_item_for_retry, retryable_worker_error, valid_batch_limit,
        valid_item_page,
    };
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use serde_json::{json, Value};

    #[test]
    fn batch_list_limit_matches_alpha_bounds() {
        assert!(!valid_batch_limit(0));
        assert!(valid_batch_limit(1));
        assert!(valid_batch_limit(20));
        assert!(valid_batch_limit(100));
        assert!(!valid_batch_limit(101));
    }

    #[test]
    fn batch_item_pagination_rejects_out_of_range_values() {
        assert!(valid_item_page(1));
        assert!(valid_item_page(500));
        assert!(!valid_item_page(0));
        assert!(!valid_item_page(501));
    }

    #[test]
    fn result_filename_uses_batch_id_only_for_safe_header_characters() {
        assert_eq!(
            export_filename("batch_123-abc"),
            "batch_123-abc-results.jsonl"
        );
        assert_eq!(export_filename("bad\"\r\nvalue"), "batch-results.jsonl");
    }

    #[test]
    fn manual_retry_resets_attempt_budget_and_retains_previous_attempt_details() {
        let mut item = json!({
            "status": "failed",
            "attempt_count": 3,
            "run_id": "run-old",
            "child_thread_id": "thread-old",
            "error": "provider failed",
            "result": "partial output",
            "started_at": 10.0,
            "leased_at": 9.0,
            "ended_at": 11.0,
        });

        assert!(reset_failed_item_for_retry(&mut item));
        assert_eq!(item["status"], "pending");
        assert_eq!(item["attempt_count"], 0);
        assert_eq!(item["run_id"], Value::Null);
        assert_eq!(item["child_thread_id"], Value::Null);
        assert_eq!(item["leased_at"], Value::Null);
        assert_eq!(item["attempts"][0]["run_id"], "run-old");
        assert_eq!(item["attempts"][0]["error"], "provider failed");
    }

    #[test]
    fn batch_worker_retries_transient_errors_but_stops_for_permanent_ones() {
        assert!(retryable_worker_error(
            &StatusCode::SERVICE_UNAVAILABLE.into_response()
        ));
        assert!(retryable_worker_error(&StatusCode::CONFLICT.into_response()));
        assert!(!retryable_worker_error(&StatusCode::NOT_FOUND.into_response()));
        assert!(!retryable_worker_error(&StatusCode::FORBIDDEN.into_response()));
    }
}
