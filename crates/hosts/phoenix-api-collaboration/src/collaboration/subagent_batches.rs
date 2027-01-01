use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_config::Config;
use phoenix_core::{
    ContentPart, PhoenixError, RiskLevel, RunId, ThreadId, ToolCall, ToolOutput, ToolSpec,
};
use phoenix_plugins::{PhoenixTool, PhoenixToolContext};
use phoenix_security::identity::{Action, Principal, Resource};
use phoenix_storage_surrealdb::capability_ledger::{CapabilityLedger, LedgerRecord};
use phoenix_storage_surrealdb::{BotRepository, ConversationRepository};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::str::FromStr;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

use super::supervision;
use phoenix_api_kernel::AppState;

const BATCHES: &str = "thread_subagent_batch";
const MAX_BATCH_ITEMS: usize = 100;
const MAX_BATCH_ACCEPTANCE_BYTES: usize = 256 * 1024;
const MAX_CONCURRENT_ITEMS: usize = 2;
const MAX_BATCH_WORKERS: usize = 128;
const RECOVERY_PAGE_SIZE: usize = 200;
const MAX_ACCEPTANCE_MESSAGES: usize = 5_000;
const MAX_ACCEPTANCE_EVENTS: usize = 50_000;
const MAX_ACCEPTANCE_ARTIFACT_BYTES: usize = 1 << 20;
const MAX_ACCEPTANCE_EVIDENCE_BYTES: usize = 16 << 20;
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

fn configured_batch_concurrency(
    configured: usize,
    requested: Option<usize>,
) -> Result<usize, usize> {
    let maximum = configured.clamp(1, MAX_BATCH_ITEMS);
    match requested {
        Some(value) if !(1..=maximum).contains(&value) => Err(maximum),
        Some(value) => Ok(value),
        None => Ok(maximum),
    }
}

fn keyed_batch_id(owner_id: &str, thread_id: &str, key: &str) -> String {
    use sha2::Digest;

    let scoped_key = format!("phoenix.subagent-batch.v1\0{owner_id}\0{thread_id}\0{key}");
    format!(
        "batch_{}",
        hex::encode(sha2::Sha256::digest(scoped_key.as_bytes()))
    )
}

fn batch_submission_digest(
    thread_id: &str,
    title: &str,
    requested_max_concurrent: Option<usize>,
    requested_max_live_items: Option<usize>,
    items: &[CreateBatchItem],
) -> Result<String, serde_json::Error> {
    use sha2::Digest;

    let payload = serde_json::to_vec(&(
        thread_id,
        title,
        requested_max_concurrent,
        requested_max_live_items,
        items,
    ))?;
    Ok(hex::encode(sha2::Sha256::digest(payload)))
}

fn batch_submission_digest_with_profile(
    thread_id: &str,
    title: &str,
    requested_max_concurrent: Option<usize>,
    requested_max_live_items: Option<usize>,
    subagent_type: Option<&str>,
    items: &[CreateBatchItem],
) -> Result<(String, String), serde_json::Error> {
    use sha2::Digest;

    let legacy = batch_submission_digest(
        thread_id,
        title,
        requested_max_concurrent,
        requested_max_live_items,
        items,
    )?;
    let Some(profile) = subagent_type else {
        return Ok((legacy.clone(), legacy));
    };
    let payload = serde_json::to_vec(&("profile-v1", &legacy, profile))?;
    let current = hex::encode(sha2::Sha256::digest(payload));
    Ok((current, legacy))
}

fn batch_submission_matches(
    record: &LedgerRecord,
    current_digest: &str,
    legacy_digest: &str,
    subagent_type: Option<&str>,
) -> bool {
    let stored_digest = record.body.get("submission_digest").and_then(Value::as_str);
    stored_digest == Some(current_digest)
        || (stored_digest == Some(legacy_digest)
            && record.body.get("subagent_type").and_then(Value::as_str) == subagent_type)
}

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
    #[serde(default)]
    include_result: bool,
    status: Option<String>,
}

fn default_item_limit() -> usize {
    100
}

#[derive(Debug, Deserialize)]
struct CreateBatchRequest {
    title: String,
    items: Vec<CreateBatchItem>,
    #[serde(default)]
    max_concurrent: Option<usize>,
    #[serde(default)]
    max_running_items: Option<usize>,
    #[serde(default)]
    subagent_type: Option<String>,
    #[serde(default)]
    idempotency_key: Option<String>,
    #[serde(default)]
    max_live_items: Option<usize>,
}

#[derive(Debug, Deserialize, Serialize)]
struct CreateBatchItem {
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    label: Option<String>,
    prompt: String,
    #[serde(default)]
    acceptance_criteria: Vec<String>,
}

#[derive(Debug)]
enum BatchSubmissionError {
    Invalid(String),
    Conflict(String),
    Storage(PhoenixError),
}

async fn persist_batch_submission(
    config: &Config,
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    owner_id: &str,
    thread_id: &ThreadId,
    input: CreateBatchRequest,
) -> Result<LedgerRecord, BatchSubmissionError> {
    let subagent_type = input
        .subagent_type
        .as_deref()
        .map(str::trim)
        .map(str::to_owned);
    if subagent_type
        .as_deref()
        .is_some_and(|name| name.is_empty() || name.len() > 128)
    {
        return Err(BatchSubmissionError::Invalid(
            "subagent_type must be a configured Phoenix bot name of at most 128 bytes".into(),
        ));
    }
    let title = input.title.trim();
    let item_count = input.items.len();
    if title.is_empty() || title.len() > 300 || item_count == 0 || item_count > MAX_BATCH_ITEMS {
        return Err(BatchSubmissionError::Invalid(
            "title must be non-empty (max 300 bytes) and batches may contain 1 to 100 items".into(),
        ));
    }
    if input.items.iter().any(|item| {
        item.label
            .as_deref()
            .is_some_and(|label| label.trim().is_empty() || label.len() > 300)
            || item.prompt.trim().is_empty()
            || item.prompt.len() > 32 * 1024
    }) || total_acceptance_bytes(&input.items) > MAX_BATCH_ACCEPTANCE_BYTES
    {
        return Err(BatchSubmissionError::Invalid("each item needs a non-empty prompt (max 32 KiB); labels must be non-empty and at most 300 bytes; acceptance criteria are limited to 256 KiB per batch".into()));
    }
    let mut keys = HashSet::new();
    if input.items.iter().any(|item| {
        item.key.as_deref().is_some_and(|key| {
            key.trim().is_empty()
                || key.len() > 128
                || key.trim() != key
                || key.chars().any(char::is_control)
                || !keys.insert(key)
        }) || !valid_acceptance_criteria(&item.acceptance_criteria)
    }) {
        return Err(BatchSubmissionError::Invalid("item keys must be unique and at most 128 bytes; acceptance criteria must be unique, non-empty values of at most 4,000 bytes (maximum 100)".into()));
    }
    let requested_concurrency =
        effective_requested_concurrency(input.max_concurrent, input.max_running_items).map_err(
            |()| {
                BatchSubmissionError::Invalid(
                    "max_concurrent and max_running_items must agree when both are supplied".into(),
                )
            },
        )?;
    let max_concurrent = configured_batch_concurrency(
        config.delegation.max_concurrent_children,
        requested_concurrency,
    )
    .map_err(|maximum| {
        BatchSubmissionError::Invalid(format!("max_concurrent must be between 1 and {maximum}"))
    })?;
    let max_live_items =
        effective_live_window(input.max_live_items, item_count).map_err(|maximum| {
            BatchSubmissionError::Invalid(format!("max_live_items must be between 1 and {maximum}"))
        })?;
    let idempotency_key = input.idempotency_key.as_deref();
    if idempotency_key.is_some_and(|key| {
        key.is_empty() || key.len() > 512 || key.trim() != key || key.chars().any(char::is_control)
    }) {
        return Err(BatchSubmissionError::Invalid("idempotency_key must be 1 to 512 bytes with no surrounding whitespace or control characters".into()));
    }
    let thread_text = thread_id.to_string();
    let digests = idempotency_key
        .map(|_| {
            batch_submission_digest_with_profile(
                &thread_text,
                title,
                requested_concurrency,
                input.max_live_items,
                subagent_type.as_deref(),
                &input.items,
            )
        })
        .transpose()
        .map_err(|error| {
            BatchSubmissionError::Storage(PhoenixError::Internal(error.to_string()))
        })?;
    let digest = digests.as_ref().map(|(current, _)| current.as_str());
    let id = idempotency_key
        .map(|key| keyed_batch_id(owner_id, &thread_text, key))
        .unwrap_or_else(batch_id);
    if let Some((expected, legacy)) = digests.as_ref() {
        match ledger
            .get(BATCHES, &id)
            .await
            .map_err(BatchSubmissionError::Storage)?
        {
            Some(existing)
                if batch_submission_matches(
                    &existing,
                    expected,
                    legacy,
                    subagent_type.as_deref(),
                ) =>
            {
                return Ok(existing)
            }
            Some(_) => {
                return Err(BatchSubmissionError::Conflict(
                    "idempotency_key was already used for a different batch payload".into(),
                ))
            }
            None => {}
        }
    }
    let now = supervision::timestamp_seconds();
    let items: Vec<Value> = input.items.into_iter().map(|item| {
        let item_id = item_id();
        let label = item.label.as_deref().map(str::trim).filter(|label| !label.is_empty())
            .map(str::to_owned).or_else(|| item.key.clone()).unwrap_or_else(|| "Subagent task".into());
        let acceptance = if item.acceptance_criteria.is_empty() { Value::Null } else {
            json!({"status":"pending","evaluator":Value::Null,"reason":"Phoenix evaluates only supported, correlated file-readback evidence; other criteria remain unverified.","evaluated_at":Value::Null})
        };
        json!({
            "id": item_id.clone(), "key": item.key.unwrap_or_else(|| item_id.clone()),
            "label": label, "prompt": item.prompt, "acceptance_criteria": item.acceptance_criteria,
            "acceptance": acceptance, "status": "pending", "attempt_count": 0, "attempts": [],
            "result": Value::Null, "result_preview": Value::Null, "result_truncated": false,
            "error": Value::Null, "created_at": now, "started_at": Value::Null, "ended_at": Value::Null,
            "run_id": Value::Null, "child_thread_id": Value::Null,
        })
    }).collect();
    let mut body = json!({
        "id": id, "thread_id": thread_text, "title": title, "subagent_type": subagent_type,
        "max_concurrent": max_concurrent, "max_live_items": max_live_items,
        "max_attempts": config.delegation.batch_max_attempts,
        "status": "queued", "paused": false, "cancel_requested": false,
        "items": items, "created_at": now, "updated_at": now,
    });
    if let Some(digest) = digest {
        body["submission_digest"] = json!(digest);
    }
    match ledger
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
        Ok((record, _)) => Ok(record),
        Err(error) => {
            if let Some((expected, legacy)) = digests.as_ref() {
                if let Some(existing) = ledger
                    .get(BATCHES, &id)
                    .await
                    .map_err(BatchSubmissionError::Storage)?
                {
                    if batch_submission_matches(
                        &existing,
                        expected,
                        legacy,
                        subagent_type.as_deref(),
                    ) {
                        return Ok(existing);
                    }
                    return Err(BatchSubmissionError::Conflict(
                        "idempotency_key was already used for a different batch payload".into(),
                    ));
                }
            }
            Err(BatchSubmissionError::Storage(error))
        }
    }
}

pub struct BatchTaskTool {
    config: Config,
    ledger: Option<std::sync::Arc<dyn CapabilityLedger>>,
    conversations: Option<std::sync::Arc<dyn ConversationRepository>>,
    bots: Option<std::sync::Arc<dyn BotRepository>>,
    recovery_notify: std::sync::Arc<Notify>,
}

impl BatchTaskTool {
    pub fn new(
        config: Config,
        ledger: Option<std::sync::Arc<dyn CapabilityLedger>>,
        conversations: Option<std::sync::Arc<dyn ConversationRepository>>,
        bots: Option<std::sync::Arc<dyn BotRepository>>,
        recovery_notify: std::sync::Arc<Notify>,
    ) -> Self {
        Self {
            config,
            ledger,
            conversations,
            bots,
            recovery_notify,
        }
    }
}

#[async_trait::async_trait]
impl PhoenixTool for BatchTaskTool {
    fn plugin_id(&self) -> &str {
        "phoenix.agents.subagent_batches"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            "batch_task",
            "Submit independent work items to Phoenix's durable SurrealDB subagent batch queue. Returns a batch id immediately; inspect progress through the thread batch API. Items should be independent and safe to retry.",
            json!({
                "type":"object","additionalProperties":false,
                "properties":{
                    "title":{"type":"string","minLength":1,"maxLength":300},
                    "subagent_type":{"type":"string","minLength":1,"maxLength":128},
                    "items":{"type":"array","minItems":1,"maxItems":100,"items":{
                        "type":"object","additionalProperties":false,
                        "properties":{
                            "key":{"type":"string","minLength":1,"maxLength":128},
                            "label":{"type":"string","minLength":1,"maxLength":300},
                            "prompt":{"type":"string","minLength":1,"maxLength":32768},
                            "acceptance_criteria":{"type":"array","maxItems":100,"items":{"type":"string","minLength":1,"maxLength":4000}}
                        },"required":["key","prompt"]
                    }},
                    "max_live_items":{"type":"integer","minimum":1,"maximum":100},
                    "max_running_items":{"type":"integer","minimum":1,"maximum":128}
                },"required":["title","items","subagent_type"]
            }),
            RiskLevel::Mutating,
        ).with_categories(&["agents","subagents","batching"]).with_idempotent(true)
            .with_timeout_ms(30_000).with_max_output_bytes(16 * 1024)
    }

    async fn execute(&self, _arguments: &Value) -> ToolOutput {
        ToolOutput::error("batch_task requires authenticated Phoenix invocation context")
    }

    async fn execute_with_context(
        &self,
        arguments: &Value,
        context: &PhoenixToolContext,
    ) -> ToolOutput {
        let Some(owner_id) = context
            .owner_id
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        else {
            return ToolOutput::error("batch submission requires an authenticated owner");
        };
        let Some(thread_id) = context.thread_id.as_ref() else {
            return ToolOutput::error("batch submission requires a parent thread");
        };
        let Some(call_id) = context
            .call_id
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        else {
            return ToolOutput::error(
                "batch submission requires a provider call id for idempotency",
            );
        };
        let Some(ledger) = self.ledger.as_ref() else {
            return ToolOutput::error(
                "durable subagent batches require SurrealDB capability storage",
            );
        };
        let Some(conversations) = self.conversations.as_ref() else {
            return ToolOutput::error(
                "durable subagent batches require the conversation repository",
            );
        };
        match conversations
            .scoped_to(owner_id)
            .get_thread(*thread_id)
            .await
        {
            Ok(Some(_)) => {}
            Ok(None) => {
                return ToolOutput::error("the parent thread does not exist for this owner")
            }
            Err(error) => {
                return ToolOutput::error(format!("could not validate parent thread: {error}"))
            }
        }
        let mut input: CreateBatchRequest = match serde_json::from_value(arguments.clone()) {
            Ok(value) => value,
            Err(error) => {
                return ToolOutput::error(format!("batch arguments are invalid: {error}"))
            }
        };
        let Some(name) = input
            .subagent_type
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            return ToolOutput::error(
                "subagent_type must name an owner-scoped Phoenix bot profile",
            );
        };
        let Some(bots) = self.bots.as_ref() else {
            return ToolOutput::error(
                "named subagent profiles are unavailable because bot storage is not configured",
            );
        };
        match bots.scoped_to(owner_id).get_bot_by_name(name).await {
            Ok(Some(bot)) if matches!(bot.state.as_str(), "active" | "sleeping") => {}
            Ok(Some(_)) => return ToolOutput::error("the selected bot profile is unavailable"),
            Ok(None) => {
                return ToolOutput::error("the selected bot profile was not found for this owner")
            }
            Err(error) => {
                return ToolOutput::error(format!("could not validate bot profile: {error}"))
            }
        }
        use sha2::Digest;
        let idempotency_scope = context
            .run_id
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_else(|| thread_id.to_string());
        let idempotency_payload = format!("{idempotency_scope}\0{call_id}");
        input.idempotency_key = Some(format!(
            "tool-{}",
            hex::encode(sha2::Sha256::digest(idempotency_payload.as_bytes()))
        ));
        let scoped_ledger = ledger.scoped_to(owner_id);
        match persist_batch_submission(&self.config, &scoped_ledger, owner_id, thread_id, input)
            .await
        {
            Ok(record) => {
                self.recovery_notify.notify_one();
                let summary = public_batch_summary(record.body);
                let result = json!({
                    "accepted":true,
                    "batch_id":summary.get("id").cloned().unwrap_or(Value::Null),
                    "status":summary.get("status").cloned().unwrap_or(Value::Null),
                    "total_items":summary.get("total_items").cloned().unwrap_or(Value::Null),
                    "counts":summary.get("counts").cloned().unwrap_or(Value::Null)
                });
                ToolOutput::ok(format!(
                    "Durable subagent batch {} accepted.",
                    result["batch_id"]
                ))
                .with_structured(result)
            }
            Err(BatchSubmissionError::Invalid(error) | BatchSubmissionError::Conflict(error)) => {
                ToolOutput::error(error)
            }
            Err(BatchSubmissionError::Storage(error)) => {
                ToolOutput::error(format!("batch submission could not be persisted: {error}"))
            }
        }
    }
}

fn effective_live_window(requested: Option<usize>, item_count: usize) -> Result<usize, usize> {
    let maximum = item_count.clamp(1, MAX_BATCH_ITEMS);
    match requested {
        Some(value) if !(1..=maximum).contains(&value) => Err(maximum),
        Some(value) => Ok(value),
        None => Ok(maximum.min(100)),
    }
}

fn effective_requested_concurrency(
    phoenix_limit: Option<usize>,
    alpha_limit: Option<usize>,
) -> Result<Option<usize>, ()> {
    match (phoenix_limit, alpha_limit) {
        (Some(left), Some(right)) if left != right => Err(()),
        (Some(value), _) | (_, Some(value)) => Ok(Some(value)),
        (None, None) => Ok(None),
    }
}

fn live_batch_item_ids(items: &[Value], max_live_items: usize) -> HashSet<String> {
    let mut live = HashSet::new();
    for item in items {
        let status = item
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if matches!(status, "succeeded" | "failed" | "cancelled") {
            continue;
        }
        if live.len() >= max_live_items {
            break;
        }
        if let Some(id) = item.get("id").and_then(Value::as_str) {
            live.insert(id.to_owned());
        }
    }
    live
}

fn valid_acceptance_criteria(criteria: &[String]) -> bool {
    criteria.len() <= 100
        && criteria
            .iter()
            .all(|criterion| !criterion.trim().is_empty() && criterion.len() <= 4_000)
        && criteria.iter().collect::<HashSet<_>>().len() == criteria.len()
}

fn total_acceptance_bytes(items: &[CreateBatchItem]) -> usize {
    items
        .iter()
        .flat_map(|item| item.acceptance_criteria.iter())
        .map(String::len)
        .fold(0usize, usize::saturating_add)
}

fn truncate_chars(value: &str, max_chars: usize) -> (String, bool) {
    let mut characters = value.chars();
    let text = characters.by_ref().take(max_chars).collect::<String>();
    (text, characters.next().is_some())
}

fn public_batch_summary(mut body: Value) -> Value {
    if let Some(object) = body.as_object_mut() {
        if let Some((total_items, counts)) =
            object.get("items").and_then(Value::as_array).map(|items| {
                let statuses = [
                    "pending",
                    "queued",
                    "leased",
                    "running",
                    "succeeded",
                    "failed",
                    "cancelled",
                    // A cancelled item stays `cancelling` until its work stops,
                    // so a cancelling batch used to lose those items from the
                    // counts and no longer sum to total_items.
                    "cancelling",
                ];
                let mut counts = serde_json::Map::new();
                for status in statuses {
                    let count = items
                        .iter()
                        .filter(|item| item.get("status").and_then(Value::as_str) == Some(status))
                        .count();
                    counts.insert(status.to_owned(), json!(count));
                }
                (items.len(), Value::Object(counts))
            })
        {
            object
                .entry("total_items")
                .or_insert_with(|| json!(total_items));
            object.insert("counts".to_owned(), counts);
        }
        object.remove("items");
    }
    body
}

fn public_batch_item(
    mut item: Value,
    include_result: bool,
    preview_chars: usize,
    max_result_chars: usize,
) -> Value {
    if let Some(object) = item.as_object_mut() {
        object.remove("prompt");
        if let Some(result) = object
            .get("result")
            .and_then(Value::as_str)
            .map(str::to_owned)
        {
            let (bounded_result, result_was_truncated) = truncate_chars(&result, max_result_chars);
            let (preview, _) = truncate_chars(&result, preview_chars);
            object
                .entry("result_preview")
                .or_insert_with(|| json!(preview));
            let was_already_truncated = object
                .get("result_truncated")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            object.insert(
                "result_truncated".to_string(),
                json!(was_already_truncated || result_was_truncated),
            );
            if include_result {
                object.insert("result".to_string(), json!(bounded_result));
            }
        }
        if !include_result {
            object.remove("result");
        }
    }
    item
}

fn require_read(state: &AppState, principal: &Principal) -> Result<(), Response> {
    phoenix_api_kernel::require_permission(state, principal, Resource::Threads, Action::Read)
}

fn require_write(state: &AppState, principal: &Principal) -> Result<(), Response> {
    phoenix_api_kernel::require_permission(state, principal, Resource::Threads, Action::Write)
}

/// Local `owner` helper replaced by the kernel's canonical owner resolver;
/// identical `memory_owner_for_principal` behavior for every principal.
pub use phoenix_api_kernel::parity_helpers::owner;

fn ledger_for(
    state: &AppState,
    principal: &Principal,
) -> Result<std::sync::Arc<dyn CapabilityLedger>, Response> {
    phoenix_api_kernel::parity_helpers::ledger_for(state, principal)
}

fn ledger_for_owner(
    state: &AppState,
    owner_id: &str,
) -> Result<std::sync::Arc<dyn CapabilityLedger>, Response> {
    state
        .capability_ledger
        .as_ref()
        .map(|ledger| ledger.scoped_to(owner_id))
        .ok_or_else(|| {
            phoenix_api_kernel::api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "the durable capability ledger is not configured",
            )
        })
}

async fn batch_agent(
    state: &AppState,
    owner_id: &str,
    actor: &str,
    subagent_type: Option<&str>,
    wake_sleeping: bool,
) -> Result<phoenix_agent::AgentRunner, Response> {
    let base = state.agent.clone().with_memory_owner(owner_id);
    let Some(name) = subagent_type else {
        return Ok(base);
    };
    let Some(repository) = state.bot_repository.as_ref() else {
        return Err(phoenix_api_kernel::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "bot profile storage is unavailable for named subagent execution",
        ));
    };
    let repository = repository.scoped_to(owner_id);
    let mut bot = repository
        .get_bot_by_name(name)
        .await
        .map_err(phoenix_api_kernel::parity_helpers::map_error)?
        .ok_or_else(|| {
            phoenix_api_kernel::api_error(
                StatusCode::NOT_FOUND,
                "configured subagent bot was not found",
            )
        })?;
    if wake_sleeping && bot.state == "sleeping" {
        bot = repository
            .wake_bot(&bot.id, actor)
            .await
            .map_err(phoenix_api_kernel::parity_helpers::map_error)?;
    }
    base.specialize_for_bot(&bot)
        .map(|agent| agent.with_memory_owner(owner_id))
        .map_err(phoenix_api_kernel::phoenix_error)
}

fn parse_thread_id(raw: &str) -> Result<ThreadId, Response> {
    ThreadId::from_str(raw)
        .map_err(|_| phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "invalid thread id"))
}

async fn ensure_parent_thread(
    state: &AppState,
    principal: &Principal,
    raw: &str,
) -> Result<ThreadId, Response> {
    let thread_id = parse_thread_id(raw)?;
    let Some(repository) = state.conversation_repository.as_ref() else {
        return Err(phoenix_api_kernel::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "conversation repository is unavailable",
        ));
    };
    match repository
        .scoped_to(&owner(principal))
        .get_thread(thread_id)
        .await
    {
        Ok(Some(_)) => Ok(thread_id),
        Ok(None) => Err(phoenix_api_kernel::parity_helpers::not_found("Thread")),
        Err(error) => Err(phoenix_api_kernel::parity_helpers::map_error(error)),
    }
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
    phoenix_api_kernel::parity_helpers::new_id("batch")
}

fn item_id() -> String {
    phoenix_api_kernel::parity_helpers::new_id("batchitem")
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

fn set_acceptance_outcome(item: &mut Value, status: &str, reason: &str) {
    if !item
        .get("acceptance_criteria")
        .and_then(Value::as_array)
        .is_some_and(|criteria| !criteria.is_empty())
    {
        return;
    }
    item["acceptance"] = json!({
        "status": status,
        "evaluator": Value::Null,
        "reason": reason,
        "evaluated_at": Value::Null,
    });
}

#[derive(Debug)]
struct BatchToolEvidence {
    name: String,
    path: String,
    content: Option<String>,
    requested_seq: i64,
    completed_seq: i64,
}

fn canonical_batch_file_tool(name: &str) -> Option<&'static str> {
    match name {
        "fs_write" | "write_file" => Some("fs_write"),
        "fs_read" | "read_file" => Some("fs_read"),
        _ => None,
    }
}

async fn evaluate_batch_item_acceptance(
    state: &AppState,
    owner_id: &str,
    run_id: &RunId,
    raw_criteria: Option<&Vec<Value>>,
) -> Result<Option<Value>, PhoenixError> {
    let Some(criteria) = raw_criteria else {
        return Ok(None);
    };
    if criteria.is_empty() {
        return Ok(None);
    }
    let Some(criteria) = criteria
        .iter()
        .map(Value::as_str)
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(None);
    };
    let Some(conversations) = state.conversation_repository.as_ref() else {
        return Ok(None);
    };
    let Some(runs) = state.run_repository.as_ref() else {
        return Ok(None);
    };
    let conversations = conversations.scoped_to(owner_id);
    let runs = runs.scoped_to(owner_id);
    let messages = conversations
        .list_run_messages(&run_id.to_string(), MAX_ACCEPTANCE_MESSAGES)
        .await?;
    if messages.len() >= MAX_ACCEPTANCE_MESSAGES {
        return Ok(None);
    }
    let message_bytes = messages.iter().fold(0_usize, |total, message| {
        total
            .saturating_add(message.parts.len())
            .saturating_add(message.tool_calls.as_ref().map_or(0, String::len))
    });
    if message_bytes > MAX_ACCEPTANCE_EVIDENCE_BYTES {
        return Ok(None);
    }

    let mut events = Vec::new();
    let mut cursor = 0_i64;
    let mut event_bytes = 0_usize;
    loop {
        let remaining = MAX_ACCEPTANCE_EVENTS.saturating_sub(events.len());
        if remaining == 0 {
            return Ok(None);
        }
        let page = runs
            .list_events_after(*run_id, cursor, remaining.min(1_000))
            .await?;
        if page.is_empty() {
            break;
        }
        event_bytes = page.iter().fold(event_bytes, |total, event| {
            total
                .saturating_add(event.payload.len())
                .saturating_add(event.message.len())
        });
        if event_bytes > MAX_ACCEPTANCE_EVIDENCE_BYTES {
            return Ok(None);
        }
        let Some(last) = page.last() else {
            return Ok(None);
        };
        cursor = last.seq;
        let page_len = page.len();
        events.extend(page);
        if page_len < remaining.min(1_000) {
            break;
        }
    }
    Ok(evaluate_batch_acceptance_records(
        &criteria, &messages, &events,
    ))
}

fn evaluate_batch_acceptance_records(
    criteria: &[&str],
    messages: &[phoenix_storage_surrealdb::MessageRow],
    events: &[phoenix_storage_surrealdb::EventRow],
) -> Option<Value> {
    use sha2::Digest;
    let mut requests = std::collections::HashMap::<String, (String, i64)>::new();
    let mut completions = std::collections::HashMap::<String, (bool, bool, i64)>::new();
    for event in events {
        if !matches!(
            event.kind.as_str(),
            "tool.requested" | "tool.completed" | "tool.failed" | "tool.denied"
        ) {
            continue;
        }
        let payload: Value = serde_json::from_str(&event.payload).ok()?;
        let Some(call_id) = payload.get("call_id").and_then(Value::as_str) else {
            continue;
        };
        match event.kind.as_str() {
            "tool.requested" => {
                let name = payload.get("tool_name").and_then(Value::as_str)?.to_owned();
                if requests
                    .insert(call_id.to_owned(), (name, event.seq))
                    .is_some()
                {
                    return None;
                }
            }
            "tool.completed" | "tool.failed" | "tool.denied" => {
                let succeeded = event.kind == "tool.completed"
                    && payload.get("is_error").and_then(Value::as_bool) == Some(false);
                let truncated = payload.get("truncated").and_then(Value::as_bool) == Some(true);
                if completions
                    .insert(call_id.to_owned(), (succeeded, truncated, event.seq))
                    .is_some()
                {
                    return None;
                }
            }
            _ => {}
        }
    }

    let mut calls = std::collections::HashMap::<String, ToolCall>::new();
    for message in messages {
        if message.role != "assistant" {
            continue;
        }
        let Some(raw_calls) = message.tool_calls.as_deref() else {
            continue;
        };
        let parsed: Vec<ToolCall> = serde_json::from_str(raw_calls).ok()?;
        for call in parsed {
            if calls.insert(call.id.clone(), call).is_some() {
                return None;
            }
        }
    }

    let mut tool_results = std::collections::HashMap::<String, (String, String)>::new();
    for message in messages {
        if message.role != "tool" {
            continue;
        }
        let (Some(call_id), Some(name)) =
            (message.tool_call_id.as_deref(), message.name.as_deref())
        else {
            continue;
        };
        let parts: Vec<ContentPart> = serde_json::from_str(&message.parts).ok()?;
        let mut content = String::new();
        for part in parts {
            if let ContentPart::Text { text } = part {
                content.push_str(&text);
            }
        }
        if tool_results
            .insert(call_id.to_owned(), (name.to_owned(), content))
            .is_some()
        {
            return None;
        }
    }

    let mut measured = Vec::new();
    for (call_id, call) in &calls {
        let Some((request_name, requested_seq)) = requests.get(call_id) else {
            continue;
        };
        if request_name != &call.name {
            return None;
        }
        let Some(canonical_name) = canonical_batch_file_tool(&call.name) else {
            continue;
        };
        let Some((true, false, completed_seq)) = completions.get(call_id).copied() else {
            continue;
        };
        if completed_seq <= *requested_seq {
            return None;
        }
        let (name, result) = tool_results.get(call_id).cloned()?;
        if name != call.name {
            return None;
        }
        let path = call.arguments.get("path").and_then(Value::as_str)?;
        if path.trim().is_empty() {
            return None;
        }
        let content = match canonical_name {
            "fs_write" => Some(call.arguments.get("content")?.as_str()?.to_owned()),
            "fs_read" => Some(result),
            _ => unreachable!("unsupported tool calls are skipped above"),
        };
        measured.push(BatchToolEvidence {
            name: canonical_name.to_owned(),
            path: path.to_owned(),
            content,
            requested_seq: *requested_seq,
            completed_seq,
        });
    }

    let exact_text = regex::Regex::new(
        r#"(?is)(?:exactly|exact(?:\s+text)?\s+of)\s+(?:`([^`]+)`|"([^"]+)"|'([^']+)')"#,
    )
    .ok()?;
    let artifact = regex::Regex::new(
        r#"(?i)\bfile\s+artifact\s+(?:at|path\s+is)\s+[`\"']([^`\"']+)[`\"']\s+(?:exists|is\s+present)\s+and\s+(?:is\s+)?non-empty\b"#,
    )
    .ok()?;
    let mut verdicts = Vec::with_capacity(criteria.len());
    let mut all_met = true;
    for criterion in criteria {
        let lowered = criterion.to_lowercase();
        let (kind, path, expected) = if *criterion == "Auto-detected project test suite passes." {
            ("auto_test", None, None)
        } else if lowered.contains("file") && lowered.contains("read") && lowered.contains("exact")
        {
            let captures = exact_text.captures(criterion)?;
            let expected = captures
                .get(1)
                .or_else(|| captures.get(2))
                .or_else(|| captures.get(3))?
                .as_str();
            if expected.is_empty() || expected.len() > 16_384 {
                return None;
            }
            ("exact_text_readback", None, Some(expected))
        } else {
            let captures = artifact.captures(criterion)?;
            let path = captures.get(1)?.as_str().trim();
            if path.is_empty() || path.len() > 1_024 {
                return None;
            }
            ("artifact_digest", Some(path), None)
        };

        if kind == "auto_test" {
            let (passed, evidence_text) =
                evaluate_auto_test_receipt(&calls, &requests, &completions, &tool_results)?;
            all_met &= passed;
            verdicts.push(json!({
                "criterion": criterion,
                "status": if passed { "met" } else { "not_met" },
                "evidence": evidence_text,
                "evidence_kind": "test_result",
            }));
            continue;
        }

        let mut latest_write: std::collections::HashMap<&str, &BatchToolEvidence> =
            std::collections::HashMap::new();
        for evidence in measured
            .iter()
            .filter(|evidence| evidence.name == "fs_write")
        {
            let replace = latest_write
                .get(evidence.path.as_str())
                .is_none_or(|previous| evidence.completed_seq > previous.completed_seq);
            if replace {
                latest_write.insert(&evidence.path, evidence);
            }
        }
        let mut candidates = Vec::new();
        for write in latest_write.values() {
            if path.is_some_and(|expected_path| expected_path != write.path.as_str()) {
                continue;
            }
            let read = measured
                .iter()
                .filter(|evidence| {
                    evidence.name == "fs_read"
                        && evidence.path == write.path
                        && evidence.requested_seq > write.completed_seq
                })
                .max_by_key(|evidence| evidence.completed_seq);
            if let Some(read) = read {
                candidates.push((write, read));
            }
        }
        if candidates.len() != 1 {
            return None;
        }
        let (write, read) = candidates[0];
        let read_content = read.content.as_deref()?;
        let (passed, evidence_text) = if let Some(expected) = expected {
            let passed = write.content.as_deref()? == expected && read_content == expected;
            (
                passed,
                format!(
                    "successful fs_write and later fs_read for {}; exact text {}",
                    write.path,
                    if passed { "matched" } else { "did not match" }
                ),
            )
        } else {
            let content_bytes = read_content.as_bytes();
            if content_bytes.len() > MAX_ACCEPTANCE_ARTIFACT_BYTES {
                return None;
            }
            let digest = hex::encode(sha2::Sha256::digest(content_bytes));
            (
                !read_content.is_empty(),
                format!(
                    "successful fs_read for {}; bytes={} sha256={digest}",
                    write.path,
                    content_bytes.len()
                ),
            )
        };
        all_met &= passed;
        verdicts.push(json!({
            "criterion": criterion,
            "status": if passed { "met" } else { "not_met" },
            "evidence": evidence_text,
            "evidence_kind": kind,
        }));
    }
    Some(json!({
        "status": if all_met { "met" } else { "not_met" },
        "evaluator": "phoenix_run_tool_evidence_v2",
        "reason": if all_met { "Every declared criterion has correlated Phoenix tool evidence." } else { "One or more declared criteria did not match the measured Phoenix tool evidence." },
        "criteria": verdicts,
        "evaluated_at": supervision::timestamp_seconds(),
    }))
}

fn evaluate_auto_test_receipt(
    calls: &std::collections::HashMap<String, ToolCall>,
    requests: &std::collections::HashMap<String, (String, i64)>,
    completions: &std::collections::HashMap<String, (bool, bool, i64)>,
    tool_results: &std::collections::HashMap<String, (String, String)>,
) -> Option<(bool, String)> {
    let mut candidates = calls
        .iter()
        .filter(|(_, call)| call.name == "auto_test_and_repair")
        .map(|(call_id, call)| {
            let (name, requested_seq) = requests.get(call_id)?;
            if name != "auto_test_and_repair" {
                return None;
            }
            Some((call_id.as_str(), call, *requested_seq))
        })
        .collect::<Option<Vec<_>>>()?;
    let latest_seq = candidates.iter().map(|(_, _, seq)| *seq).max()?;
    candidates.retain(|(_, _, seq)| *seq == latest_seq);
    if candidates.len() != 1 {
        return None;
    }
    let (call_id, call, requested_seq) = candidates.pop()?;
    let args = call.arguments.as_object()?;
    if args
        .keys()
        .any(|key| !matches!(key.as_str(), "cwd" | "timeout_seconds"))
    {
        return None;
    }
    if let Some(cwd) = args.get("cwd") {
        if !cwd.as_str().is_some_and(|value| !value.trim().is_empty()) {
            return None;
        }
    }
    if let Some(timeout) = args.get("timeout_seconds") {
        if !timeout
            .as_u64()
            .is_some_and(|value| (1..=600).contains(&value))
        {
            return None;
        }
    }
    let (succeeded, truncated, completed_seq) = completions.get(call_id).copied()?;
    if !succeeded || truncated || completed_seq <= requested_seq {
        return None;
    }
    let (tool_name, content) = tool_results.get(call_id)?;
    if tool_name != "auto_test_and_repair" {
        return None;
    }
    let receipt: Value = serde_json::from_str(content).ok()?;
    if receipt.get("execution").and_then(Value::as_str) != Some("argv")
        || receipt.get("timed_out").and_then(Value::as_bool) != Some(false)
        || receipt.get("truncated").and_then(Value::as_bool) != Some(false)
    {
        return None;
    }
    let command = receipt.get("command")?.as_array()?;
    if command.is_empty()
        || !command
            .iter()
            .all(|part| part.as_str().is_some_and(|text| !text.is_empty()))
    {
        return None;
    }
    let exit_code = receipt.get("exit_code")?.as_i64()?;
    let failure_count = receipt.get("failure_count")?.as_u64()?;
    let ecosystem = receipt.get("ecosystem")?.as_str()?;
    match receipt.get("status")?.as_str()? {
        "passed" if succeeded && exit_code == 0 && failure_count == 0 => Some((
            true,
            format!("correlated {ecosystem} argv test receipt; exit_code=0; failure_count=0"),
        )),
        "failed" if exit_code != 0 && failure_count > 0 => Some((
            false,
            format!("correlated {ecosystem} argv test receipt; exit_code={exit_code}; failure_count={failure_count}"),
        )),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RetryRefusal {
    BatchCancelling,
    /// The batch already reached a terminal state; retrying would resurrect it.
    BatchTerminal(String),
    ItemNotFailed,
}

/// Re-queues one failed item without touching the batch's operator controls:
/// a cancelled batch is never resurrected and a paused batch stays paused.
/// A finished batch is terminal, so it is refused too: only an explicit
/// reopen operation could legitimately revive it, and none exists.
fn prepare_item_retry(body: &mut Value, task_id: &str) -> Result<(), RetryRefusal> {
    let status = derived_batch_status(body);
    if body.get("cancel_requested").and_then(Value::as_bool) == Some(true) || status == "cancelled"
    {
        return Err(RetryRefusal::BatchCancelling);
    }
    if batch_is_finished(&status) {
        return Err(RetryRefusal::BatchTerminal(status));
    }
    let mut was_failed = false;
    update_item(body, task_id, |item| {
        was_failed = reset_failed_item_for_retry(item);
    });
    if was_failed {
        Ok(())
    } else {
        Err(RetryRefusal::ItemNotFailed)
    }
}

fn reset_failed_item_for_retry(item: &mut Value) -> bool {
    if item.get("status").and_then(Value::as_str) != Some("failed") {
        return false;
    }
    let attempt = json!({
        "key": item.get("key"),
        "run_id": item.get("run_id"),
        "child_thread_id": item.get("child_thread_id"),
        "attempt_count": item.get("attempt_count"),
        "result": item.get("result"),
        "result_preview": item.get("result_preview"),
        "result_truncated": item.get("result_truncated"),
        "acceptance": item.get("acceptance"),
        "error": item.get("error"),
        "started_at": item.get("started_at"),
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
    set_acceptance_outcome(
        item,
        "pending",
        "Acceptance checks run after completion when Phoenix can collect supported correlated evidence.",
    );
    true
}

fn recover_expired_lease(item: &mut Value, max_attempts: u64, now: f64) -> &'static str {
    let attempt_count = item
        .get("attempt_count")
        .and_then(Value::as_u64)
        .unwrap_or(max_attempts);
    let requeue = attempt_count < max_attempts;
    let outcome = if requeue {
        "lease_expired_requeued"
    } else {
        "lease_expired_exhausted"
    };
    let attempt = json!({
        "key": item.get("key"),
        "run_id": item.get("run_id"),
        "child_thread_id": item.get("child_thread_id"),
        "attempt_count": attempt_count,
        "status": item.get("status"),
        "result": item.get("result"),
        "result_preview": item.get("result_preview"),
        "result_truncated": item.get("result_truncated"),
        "acceptance": item.get("acceptance"),
        "error": "No Phoenix run record appeared before the worker lease expired.",
        "started_at": item.get("started_at"),
        "leased_at": item.get("leased_at"),
        "ended_at": now,
        "outcome": outcome,
    });
    if !item.get("attempts").is_some_and(Value::is_array) {
        item["attempts"] = json!([]);
    }
    if let Some(attempts) = item.get_mut("attempts").and_then(Value::as_array_mut) {
        attempts.push(attempt);
    }
    item["ended_at"] = json!(now);
    item["error"] = json!(if requeue {
        format!("Worker lease expired before run admission; retrying (attempt {attempt_count} of {max_attempts}).")
    } else {
        format!("Worker lease expired before run admission after {attempt_count} attempts.")
    });
    if requeue {
        item["status"] = json!("pending");
        item["run_id"] = Value::Null;
        item["child_thread_id"] = Value::Null;
        item["started_at"] = Value::Null;
        item["leased_at"] = Value::Null;
        item["ended_at"] = Value::Null;
        item["result"] = Value::Null;
        item["result_preview"] = Value::Null;
        item["result_truncated"] = json!(false);
        set_acceptance_outcome(
            item,
            "pending",
            "Acceptance checks run after completion when Phoenix can collect supported correlated evidence.",
        );
        "requeued"
    } else {
        item["status"] = json!("failed");
        set_acceptance_outcome(
            item,
            "not_evaluated",
            "The maximum retry count was reached before a verifiable child run started.",
        );
        "exhausted"
    }
}

/// How a failed child-run start is handled.
///
/// [`PhoenixError::RateLimited`] is the admission denial
/// (`gateway_run_capacity_exhausted`): the permit is released when an active
/// run ends, so it is transient and the item must be retried. Every other
/// start error is a permanent failure for this item as configured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartFailure {
    Requeue,
    Fail,
}

fn classify_start_failure(error: &PhoenixError) -> StartFailure {
    match error {
        PhoenixError::RateLimited { .. } => StartFailure::Requeue,
        _ => StartFailure::Fail,
    }
}

/// Returns a capacity-denied item to `pending` without failing it.
///
/// No child run was created, so the claim's run id, child thread and lease are
/// cleared (the claim itself stays in the attempt history for diagnosis) and
/// the attempt count is kept as-is. The item is retried on a later worker
/// tick; if the claim is lost first, the lease-expiry recovery path requeues
/// it instead.
fn requeue_capacity_denied_item(item: &mut Value, at: f64) {
    let attempt = json!({
        "key": item.get("key"),
        "run_id": item.get("run_id"),
        "child_thread_id": item.get("child_thread_id"),
        "attempt_count": item.get("attempt_count"),
        "status": item.get("status"),
        "error": "Phoenix is at its active run limit; the item was requeued.",
        "started_at": item.get("started_at"),
        "leased_at": item.get("leased_at"),
        "ended_at": at,
        "outcome": "capacity_requeued",
    });
    if !item.get("attempts").is_some_and(Value::is_array) {
        item["attempts"] = json!([]);
    }
    if let Some(attempts) = item.get_mut("attempts").and_then(Value::as_array_mut) {
        attempts.push(attempt);
    }
    item["status"] = json!("pending");
    item["run_id"] = Value::Null;
    item["child_thread_id"] = Value::Null;
    item["started_at"] = Value::Null;
    item["leased_at"] = Value::Null;
    item["ended_at"] = Value::Null;
    item["error"] = Value::Null;
    set_acceptance_outcome(
        item,
        "pending",
        "Acceptance checks run after completion when Phoenix can collect supported correlated evidence.",
    );
}

fn cancel_pending_item(item: &mut Value, at: f64) {
    item["status"] = json!("cancelled");
    item["error"] = json!("Cancelled by user");
    item["ended_at"] = json!(at);
    set_acceptance_outcome(
        item,
        "not_evaluated",
        "The item was cancelled before acceptance evidence could be evaluated.",
    );
}

fn derive_batch_state(body: &mut Value) {
    let items = get_items(body);
    let terminal = !items.is_empty()
        && items.iter().all(|item| {
            matches!(
                item.get("status").and_then(Value::as_str),
                Some("succeeded" | "failed" | "cancelled")
            )
        });
    let failures = items
        .iter()
        .any(|item| item.get("status").and_then(Value::as_str) == Some("failed"));
    let any_cancelled = items
        .iter()
        .any(|item| item.get("status").and_then(Value::as_str) == Some("cancelled"));
    let active = items.iter().any(|item| {
        matches!(
            item.get("status").and_then(Value::as_str),
            Some("running" | "leased" | "cancelling")
        )
    });
    let cancel_requested = body.get("cancel_requested").and_then(Value::as_bool) == Some(true);
    let paused = body.get("paused").and_then(Value::as_bool) == Some(true);
    // A terminal batch reports what its items actually did: a batch whose
    // items all succeeded stays completed even if a cancel was requested, and
    // only an actually cancelled item makes it cancelled.
    body["status"] = json!(if terminal && any_cancelled {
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
    body["updated_at"] = json!(supervision::timestamp_seconds());
}

fn batch_not_found() -> Response {
    phoenix_api_kernel::parity_helpers::not_found("Subagent batch")
}

/// The status a batch body currently derives to, without persisting it.
fn derived_batch_status(body: &Value) -> String {
    let mut derived = body.clone();
    derive_batch_state(&mut derived);
    derived
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn batch_is_finished(status: &str) -> bool {
    matches!(status, "completed" | "failed" | "cancelled")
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
            if record
                .body
                .get("thread_id")
                .and_then(Value::as_str)
                .is_some_and(|value| value == thread_id.to_string()) =>
        {
            Ok((ledger, record))
        }
        Ok(Some(_)) | Ok(None) => Err(batch_not_found()),
        Err(error) => Err(phoenix_api_kernel::parity_helpers::map_error(error)),
    }
}

async fn read_batch_for_owner(
    state: &AppState,
    owner_id: &str,
    thread_id: &ThreadId,
    id: &str,
) -> Result<LedgerRecord, Response> {
    let ledger = ledger_for_owner(state, owner_id)?;
    let expected_thread = thread_id.to_string();
    match ledger.get(BATCHES, id).await {
        Ok(Some(record))
            if record.body.get("thread_id").and_then(Value::as_str)
                == Some(expected_thread.as_str()) =>
        {
            Ok(record)
        }
        Ok(Some(_)) | Ok(None) => Err(batch_not_found()),
        Err(error) => Err(phoenix_api_kernel::parity_helpers::map_error(error)),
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
        .map_err(phoenix_api_kernel::parity_helpers::map_error)?;
    Ok(updated)
}

async fn advance_batch(
    state: &AppState,
    owner_id: &str,
    thread_id: &ThreadId,
    mut record: LedgerRecord,
) -> Result<LedgerRecord, Response> {
    let ledger = ledger_for_owner(state, owner_id)?;
    let Some(repository) = state.run_repository.as_ref() else {
        return Err(phoenix_api_kernel::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "run repository is unavailable",
        ));
    };
    let runs = repository.scoped_to(owner_id);
    let mut body = record.body.clone();
    let items = get_items(&body);
    let mut changed = false;
    let mut expired_lease_items = Vec::new();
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
                item["ended_at"] = json!(supervision::timestamp_seconds());
                set_acceptance_outcome(
                    item,
                    "not_evaluated",
                    if cancelled {
                        "The item was cancelled before a verifiable child run completed."
                    } else {
                        "The item did not complete a verifiable child run."
                    },
                );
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
                    item["ended_at"] = json!(supervision::timestamp_seconds());
                    set_acceptance_outcome(
                        item,
                        "not_evaluated",
                        "The item did not complete a verifiable child run.",
                    );
                });
                changed = true;
                continue;
            }
        };
        let run = runs
            .get_run(run_id)
            .await
            .map_err(phoenix_api_kernel::parity_helpers::map_error)?;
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
                        let output = run.output.unwrap_or_default();
                        let (stored_output, result_truncated) =
                            truncate_chars(&output, state.config.delegation.batch_max_result_chars);
                        let (result_preview, _) = truncate_chars(
                            &output,
                            state.config.delegation.batch_result_preview_chars,
                        );
                        let acceptance = evaluate_batch_item_acceptance(
                            state,
                            owner_id,
                            &run_id,
                            item.get("acceptance_criteria").and_then(Value::as_array),
                        )
                        .await
                        .map_err(phoenix_api_kernel::parity_helpers::map_error)?;
                        update_item(&mut body, &id, |item| {
                            item["status"] = json!("succeeded");
                            item["result"] = json!(stored_output);
                            item["result_preview"] = json!(result_preview);
                            item["result_truncated"] = json!(result_truncated);
                            item["ended_at"] = json!(supervision::timestamp_seconds());
                            if let Some(outcome) = acceptance {
                                item["acceptance"] = outcome;
                            } else {
                                set_acceptance_outcome(
                                    item,
                                    "unverified",
                                    "Phoenix could not collect a complete, unambiguous evidence record for the declared criteria.",
                                );
                            }
                        });
                        changed = true;
                    }
                    "failed" => {
                        update_item(&mut body, &id, |item| {
                            item["status"] = json!("failed");
                            item["error"] =
                                json!(run.error.unwrap_or_else(|| "Phoenix run failed".to_owned()));
                            item["ended_at"] = json!(supervision::timestamp_seconds());
                            set_acceptance_outcome(
                                item,
                                "not_evaluated",
                                "The child run failed before acceptance evidence could be evaluated.",
                            );
                        });
                        changed = true;
                    }
                    "cancelled" => {
                        update_item(&mut body, &id, |item| {
                            item["status"] = json!("cancelled");
                            item["ended_at"] = json!(supervision::timestamp_seconds());
                            set_acceptance_outcome(
                                item,
                                "not_evaluated",
                                "The child run was cancelled before acceptance evidence could be evaluated.",
                            );
                        });
                        changed = true;
                    }
                    _ if status == "cancelling" => {
                        runs.request_run_cancellation(run_id)
                            .await
                            .map_err(phoenix_api_kernel::parity_helpers::map_error)?;
                    }
                    _ => {}
                }
            }
            Some(_) => {
                update_item(&mut body, &id, |item| {
                    item["status"] = json!("failed");
                    item["error"] = json!("Stored batch run does not belong to its recorded child thread; retry is available.");
                    item["ended_at"] = json!(supervision::timestamp_seconds());
                    set_acceptance_outcome(
                        item,
                        "not_evaluated",
                        "The item did not complete a verifiable child run.",
                    );
                });
                changed = true;
            }
            None if matches!(status, "leased" | "cancelling") => {
                let leased_at = item.get("leased_at").and_then(Value::as_f64).unwrap_or(0.0);
                if leased_at > 0.0
                    && supervision::timestamp_seconds() - leased_at >= STALE_LEASE_SECONDS
                {
                    let now = supervision::timestamp_seconds();
                    update_item(&mut body, &id, |item| {
                        if status == "cancelling" {
                            item["status"] = json!("cancelled");
                            item["ended_at"] = json!(now);
                            set_acceptance_outcome(
                                item,
                                "not_evaluated",
                                "The item was cancelled before a verifiable child run completed.",
                            );
                            return;
                        }
                        let max_attempts = record
                            .body
                            .get("max_attempts")
                            .and_then(Value::as_u64)
                            .unwrap_or(state.config.delegation.batch_max_attempts as u64);
                        let outcome = recover_expired_lease(item, max_attempts, now);
                        expired_lease_items.push(json!({"item_id": id, "outcome": outcome}));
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
            json!({"thread_id": thread_id, "expired_lease_items": expired_lease_items}),
        )
        .await?;
    }

    let body = record.body.clone();
    if body.get("paused").and_then(Value::as_bool) == Some(true)
        || body.get("cancel_requested").and_then(Value::as_bool) == Some(true)
    {
        return Ok(record);
    }
    let items = get_items(&body);
    let max_live_items = body
        .get("max_live_items")
        .and_then(Value::as_u64)
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or(items.len().max(1))
        .clamp(1, MAX_BATCH_ITEMS);
    let live_ids = live_batch_item_ids(&items, max_live_items);
    let running = items
        .iter()
        .filter(|item| {
            let is_live = item
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| live_ids.contains(id));
            is_live
                && matches!(
                    item.get("status").and_then(Value::as_str),
                    Some("running" | "leased" | "cancelling")
                )
        })
        .count();
    let max_concurrent = body
        .get("max_concurrent")
        .and_then(Value::as_u64)
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or(MAX_CONCURRENT_ITEMS)
        .clamp(1, MAX_BATCH_ITEMS);
    let slots = max_concurrent.saturating_sub(running);
    if slots == 0 {
        return Ok(record);
    }
    let pending: Vec<Value> = items
        .into_iter()
        .filter(|item| {
            item.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| live_ids.contains(id))
                && item.get("status").and_then(Value::as_str) == Some("pending")
        })
        .take(slots)
        .collect();
    if pending.is_empty() {
        return Ok(record);
    }
    let subagent_type = body.get("subagent_type").and_then(Value::as_str);
    let assigned_agent = match batch_agent(state, owner_id, owner_id, subagent_type, true).await {
        Ok(agent) => agent,
        Err(response) if retryable_worker_error(&response) => return Err(response),
        Err(_) => {
            let mut failed = record.body.clone();
            for candidate in &pending {
                let id = candidate
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                update_item(&mut failed, &id, |item| {
                    item["status"] = json!("failed");
                    item["error"] = json!(
                        "The configured subagent profile is no longer available for execution."
                    );
                    item["ended_at"] = json!(supervision::timestamp_seconds());
                    set_acceptance_outcome(
                        item,
                        "not_evaluated",
                        "No child run started because the selected bot profile was unavailable.",
                    );
                });
            }
            return persist_batch(
                &ledger,
                &record,
                failed,
                "batch_dispatch_rejected",
                json!({"subagent_type": subagent_type}),
            )
            .await;
        }
    };
    let Some(conversations) = state.conversation_repository.as_ref() else {
        return Err(phoenix_api_kernel::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "conversation repository is unavailable",
        ));
    };
    let conversations = conversations.scoped_to(owner_id);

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
            item["leased_at"] = json!(supervision::timestamp_seconds());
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
            .create_thread(child_thread, Some(&label), None)
            .await
        {
            let mut failed = record.body.clone();
            update_item(&mut failed, &id, |item| {
                item["status"] = json!("failed");
                item["error"] = json!(error.public_message());
                item["ended_at"] = json!(supervision::timestamp_seconds());
                set_acceptance_outcome(
                    item,
                    "not_evaluated",
                    "The child thread could not be created.",
                );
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
        match assigned_agent
            .clone()
            .start_api_run(run_id, child_thread, prompt, None)
            .await
        {
            Ok(_) => {
                let mut running_body = record.body.clone();
                update_item(&mut running_body, &id, |item| {
                    item["status"] = json!("running");
                    item["started_at"] = json!(supervision::timestamp_seconds());
                });
                record = persist_batch(&ledger, &record, running_body, "batch_item_started", json!({
                    "item_id": id, "run_id": run_id.to_string(), "child_thread_id": child_thread.to_string(),
                })).await?;
            }
            Err(error) => {
                if classify_start_failure(&error) == StartFailure::Requeue {
                    // A capacity denial is transient: the admission permit is
                    // released when an active run ends. No child run was
                    // created, so drop the empty child thread and return the
                    // claim to the queue; the next worker tick retries it.
                    if let Err(cleanup) = conversations.delete_thread(child_thread).await {
                        tracing::warn!(
                            %cleanup,
                            item_id = %id,
                            child_thread_id = %child_thread,
                            "capacity-denied batch item left an empty child thread behind"
                        );
                    }
                    let mut requeued = record.body.clone();
                    update_item(&mut requeued, &id, |item| {
                        requeue_capacity_denied_item(item, supervision::timestamp_seconds());
                    });
                    record = persist_batch(
                        &ledger,
                        &record,
                        requeued,
                        "batch_item_capacity_requeued",
                        json!({"item_id": id}),
                    )
                    .await?;
                    continue;
                }
                let mut failed = record.body.clone();
                update_item(&mut failed, &id, |item| {
                    item["status"] = json!("failed");
                    item["error"] = json!(error.public_message());
                    item["ended_at"] = json!(supervision::timestamp_seconds());
                    set_acceptance_outcome(
                        item,
                        "not_evaluated",
                        "The child run could not be started.",
                    );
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

fn spawn_batch_worker(state: AppState, owner_id: String, thread_id: ThreadId, id: String) {
    let key = format!("{owner_id}\0{id}");
    {
        let mut active = ACTIVE_BATCH_WORKERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if active.contains(&key) {
            return;
        }
        if active.len() >= MAX_BATCH_WORKERS {
            tracing::warn!(batch_id = %id, limit = MAX_BATCH_WORKERS, "subagent batch worker capacity is full; durable recovery will retry admission");
            return;
        }
        if !active.insert(key.clone()) {
            return;
        }
    }
    tokio::spawn(async move {
        let mut failures = 0u8;
        let mut backoff = Duration::from_millis(250);
        loop {
            let record = match read_batch_for_owner(&state, &owner_id, &thread_id, &id).await {
                Ok(record) => record,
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
            match advance_batch(&state, &owner_id, &thread_id, record).await {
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

pub fn start_recovery(state: AppState) {
    let Some(ledger) = state.capability_ledger.clone() else {
        tracing::warn!("subagent batch recovery is unavailable because SurrealDB capability storage is not configured");
        return;
    };
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        tracing::warn!(
            "subagent batch recovery was not started because no async runtime is active"
        );
        return;
    };
    runtime.spawn(async move {
        loop {
            'recovery: for status in ["queued", "running", "cancelling", "paused"] {
                let mut offset = 0usize;
                loop {
                    let page = match ledger
                        .list_all_owners_for_recovery(
                            BATCHES,
                            status,
                            offset,
                            RECOVERY_PAGE_SIZE,
                        )
                        .await
                    {
                        Ok(page) => page,
                        Err(error) => {
                            tracing::warn!(%error, status, "subagent batch recovery scan failed; it will retry");
                            break;
                        }
                    };
                    let page_len = page.len();
                    for record in page {
                        if ACTIVE_BATCH_WORKERS
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .len()
                            >= MAX_BATCH_WORKERS
                        {
                            break 'recovery;
                        }
                        let Some(thread) = record
                            .body
                            .get("thread_id")
                            .and_then(Value::as_str)
                            .and_then(|raw| ThreadId::from_str(raw).ok())
                        else {
                            tracing::error!(batch_id = %record.record_id, "active batch has an invalid thread id; recovery skipped it");
                            continue;
                        };
                        let actual_status = record
                            .body
                            .get("status")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if actual_status != status {
                            continue;
                        }
                        spawn_batch_worker(
                            state.clone(),
                            record.owner_id,
                            thread,
                            record.record_id,
                        );
                    }
                    if page_len < RECOVERY_PAGE_SIZE {
                        break;
                    }
                    offset = offset.saturating_add(page_len);
                }
            }
            tokio::select! {
                _ = state.subagent_batch_recovery_notify.notified() => {},
                _ = tokio::time::sleep(Duration::from_secs(15)) => {},
            }
        }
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
        return phoenix_api_kernel::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "limit must be between 1 and 100",
        );
    }
    phoenix_api_kernel::require_ledger!(ledger, &state, &principal);
    let thread_key = thread_id.to_string();
    let rows = match ledger
        .list_by_thread_id(BATCHES, &thread_key, query.limit)
        .await
    {
        Ok(rows) => rows,
        Err(error) => return phoenix_api_kernel::parity_helpers::map_error(error),
    };
    let batches: Vec<Value> = rows
        .into_iter()
        .map(|row| public_batch_summary(row.body))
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
    if state.run_repository.is_none() || state.conversation_repository.is_none() {
        return phoenix_api_kernel::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "run and conversation repositories are required to execute a subagent batch",
        );
    }
    if let Some(name) = input.subagent_type.as_deref().map(str::trim) {
        if name.is_empty() || name.len() > 128 {
            return phoenix_api_kernel::api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "subagent_type must be a configured Phoenix bot name of at most 128 bytes",
            );
        }
        if let Err(response) = batch_agent(
            &state,
            &owner(&principal),
            &principal.id.to_string(),
            Some(name),
            false,
        )
        .await
        {
            return response;
        }
    }
    phoenix_api_kernel::require_ledger!(ledger, &state, &principal);
    match persist_batch_submission(
        &state.config,
        &ledger,
        &owner(&principal),
        &thread_id,
        input,
    )
    .await
    {
        Ok(record) => {
            let batch_status = record
                .body
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !matches!(
                batch_status,
                "completed" | "failed" | "cancelled" | "paused"
            ) {
                spawn_batch_worker(
                    state,
                    owner(&principal),
                    thread_id,
                    record.record_id.clone(),
                );
            }
            (StatusCode::CREATED, Json(public_batch_summary(record.body))).into_response()
        }
        Err(BatchSubmissionError::Invalid(error)) => {
            phoenix_api_kernel::api_error(StatusCode::UNPROCESSABLE_ENTITY, error)
        }
        Err(BatchSubmissionError::Conflict(error)) => {
            phoenix_api_kernel::api_error(StatusCode::CONFLICT, error)
        }
        Err(BatchSubmissionError::Storage(error)) => {
            phoenix_api_kernel::parity_helpers::map_error(error)
        }
    }
}
fn command_batch_title(role: &str, objective: &str) -> String {
    let single_line = objective
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>();
    let (preview, truncated) = truncate_chars(&single_line, 220);
    format!("{role}: {preview}{}", if truncated { "…" } else { "" })
}

pub async fn enqueue_command_subagent(
    state: AppState,
    owner_id: &str,
    raw_thread_id: &str,
    role: &str,
    objective: &str,
) -> Result<Value, Response> {
    if state.run_repository.is_none() {
        return Err(phoenix_api_kernel::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "run storage is required to execute a subagent",
        ));
    }
    let thread_id = parse_thread_id(raw_thread_id)?;
    let Some(conversations) = state.conversation_repository.as_ref() else {
        return Err(phoenix_api_kernel::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "conversation storage is required to execute a subagent",
        ));
    };
    match conversations
        .scoped_to(owner_id)
        .get_thread(thread_id)
        .await
    {
        Ok(Some(_)) => {}
        Ok(None) => return Err(phoenix_api_kernel::parity_helpers::not_found("Thread")),
        Err(error) => return Err(phoenix_api_kernel::parity_helpers::map_error(error)),
    }

    let ledger = ledger_for_owner(&state, owner_id)?;
    let input = CreateBatchRequest {
        title: command_batch_title(role, objective),
        items: vec![CreateBatchItem {
            key: None,
            label: Some(role.to_owned()),
            prompt: format!(
                "Act as the {role} specialist. Complete this objective using the available tools, and report the work performed, verification evidence, and any remaining blockers: {objective}"
            ),
            acceptance_criteria: Vec::new(),
        }],
        max_concurrent: Some(1),
        max_running_items: None,
        subagent_type: None,
        idempotency_key: None,
        max_live_items: Some(1),
    };
    let record =
        match persist_batch_submission(&state.config, &ledger, owner_id, &thread_id, input).await {
            Ok(record) => record,
            Err(BatchSubmissionError::Invalid(error)) => {
                return Err(phoenix_api_kernel::api_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    error,
                ))
            }
            Err(BatchSubmissionError::Conflict(error)) => {
                return Err(phoenix_api_kernel::api_error(StatusCode::CONFLICT, error))
            }
            Err(BatchSubmissionError::Storage(error)) => {
                return Err(phoenix_api_kernel::parity_helpers::map_error(error))
            }
        };
    let summary = public_batch_summary(record.body);
    let batch_id = summary
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "stored subagent batch has no id",
            )
        })?
        .to_owned();
    spawn_batch_worker(state, owner_id.to_owned(), thread_id, batch_id);
    Ok(summary)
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
    let (_, record) = match read_owned_batch(&state, &principal, &thread_id, &id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    Json(public_batch_summary(record.body)).into_response()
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
        return phoenix_api_kernel::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "unknown batch item status",
        );
    }
    if !valid_item_page(query.limit) {
        return phoenix_api_kernel::api_error(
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
        .map(|item| {
            public_batch_item(
                item,
                query.include_result,
                state.config.delegation.batch_result_preview_chars,
                state.config.delegation.batch_max_result_chars,
            )
        })
        .collect();
    Json(items).into_response()
}

/// What a cancel must do with the batch's active child runs before the cancel
/// is persisted. Persisting first and then discovering that the runs are
/// unreachable would report a failure for a cancel that is already durable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CancelRunPlan {
    /// No active child run needs reaching; the cancel can be stored now.
    PersistOnly,
    /// Active child runs must be cancelled before the cancel is stored.
    CancelRuns,
    /// Active child runs exist but no run repository is configured.
    RunRepositoryUnavailable,
}

fn plan_batch_cancel(body: &Value, run_repository_available: bool) -> CancelRunPlan {
    let has_active_runs = get_items(body).iter().any(|item| {
        matches!(
            item.get("status").and_then(Value::as_str),
            Some("running" | "leased" | "cancelling")
        ) && item.get("run_id").and_then(Value::as_str).is_some()
    });
    match (has_active_runs, run_repository_available) {
        (false, _) => CancelRunPlan::PersistOnly,
        (true, true) => CancelRunPlan::CancelRuns,
        (true, false) => CancelRunPlan::RunRepositoryUnavailable,
    }
}

/// Requests cancellation of the child runs a persisted cancel would cover.
///
/// Called before the cancel is stored so a run that cannot be reached fails
/// the request without leaving a durable cancel behind.
async fn cancel_active_batch_runs(
    state: &AppState,
    principal: &Principal,
    body: &Value,
) -> Result<(), Response> {
    let Some(repository) = state.run_repository.as_ref() else {
        return Err(phoenix_api_kernel::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "run repository is unavailable",
        ));
    };
    let runs = repository.scoped_to(&owner(principal));
    for item in get_items(body) {
        if item.get("status").and_then(Value::as_str) != Some("cancelling") {
            continue;
        }
        let Some(raw) = item.get("run_id").and_then(Value::as_str) else {
            continue;
        };
        let run_id = RunId::from_str(raw).map_err(|_| {
            phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "stored batch contains an invalid run id",
            )
        })?;
        if let Some(run) = runs
            .get_run(run_id)
            .await
            .map_err(phoenix_api_kernel::parity_helpers::map_error)?
        {
            let expected_thread = item
                .get("child_thread_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if run.thread_id == expected_thread {
                runs.request_run_cancellation(run_id)
                    .await
                    .map_err(phoenix_api_kernel::parity_helpers::map_error)?;
            }
        }
    }
    Ok(())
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
                return Err(phoenix_api_kernel::api_error(
                    StatusCode::CONFLICT,
                    "a cancelling batch cannot be paused",
                ));
            }
            body["paused"] = json!(true);
        }
        "resume" => {
            if body.get("cancel_requested").and_then(Value::as_bool) == Some(true) {
                return Err(phoenix_api_kernel::api_error(
                    StatusCode::CONFLICT,
                    "a cancelling batch cannot be resumed",
                ));
            }
            body["paused"] = json!(false);
        }
        "cancel" => {
            // A batch that already settled must not be relabelled: cancelling a
            // finished batch used to overwrite its real outcome and block resume.
            if batch_is_finished(&derived_batch_status(&body)) {
                return Err(phoenix_api_kernel::api_error(
                    StatusCode::CONFLICT,
                    "a finished batch cannot be cancelled",
                ));
            }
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
                            cancel_pending_item(item, supervision::timestamp_seconds())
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
            return Err(phoenix_api_kernel::api_error(
                StatusCode::BAD_REQUEST,
                "unknown batch operation",
            ))
        }
    }
    // A cancel reaches the runs (or is refused) before it is stored: a
    // cancel the API reports as failed must not already be durable.
    if action == "cancel" {
        match plan_batch_cancel(&body, state.run_repository.is_some()) {
            CancelRunPlan::PersistOnly => {}
            CancelRunPlan::RunRepositoryUnavailable => {
                return Err(phoenix_api_kernel::api_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "run repository is unavailable",
                ));
            }
            CancelRunPlan::CancelRuns => cancel_active_batch_runs(state, principal, &body).await?,
        }
    }
    persist_batch(
        &ledger,
        &record,
        body,
        &format!("batch_{action}d"),
        json!({"thread_id": thread_id}),
    )
    .await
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
        spawn_batch_worker(state, owner(&principal), thread_id, id.clone());
        Json(public_batch_summary(updated.body)).into_response()
    } else {
        Json(public_batch_summary(updated.body)).into_response()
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
    // A retry re-queues one item; it must never resurrect an operator-cancelled
    // batch (or silently unpause one). Reopening a batch is an explicit action.
    let mut body = record.body.clone();
    if let Err(refusal) = prepare_item_retry(&mut body, &task_id) {
        return match refusal {
            RetryRefusal::BatchCancelling => phoenix_api_kernel::api_error(
                StatusCode::CONFLICT,
                "a cancelling or cancelled batch cannot retry items",
            ),
            RetryRefusal::BatchTerminal(terminal) => phoenix_api_kernel::api_error(
                StatusCode::CONFLICT,
                format!("a {terminal} batch is finished and cannot retry items"),
            ),
            RetryRefusal::ItemNotFailed => phoenix_api_kernel::api_error(
                StatusCode::CONFLICT,
                "only a failed item can be retried",
            ),
        };
    }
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
    spawn_batch_worker(state, owner(&principal), thread_id, id);
    Json(public_batch_summary(updated.body)).into_response()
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
    let lines = get_items(&record.body)
        .into_iter()
        .map(|mut item| {
            if let Some(object) = item.as_object_mut() {
                object.remove("prompt");
            }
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
            return phoenix_api_kernel::api_error(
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
        batch_is_finished, batch_submission_digest, batch_submission_digest_with_profile,
        batch_submission_matches, cancel_pending_item, classify_start_failure, command_batch_title,
        configured_batch_concurrency, derive_batch_state, derived_batch_status,
        effective_live_window, effective_requested_concurrency, evaluate_auto_test_receipt,
        evaluate_batch_acceptance_records, export_filename, keyed_batch_id, live_batch_item_ids,
        plan_batch_cancel, prepare_item_retry, public_batch_item, public_batch_summary,
        recover_expired_lease, requeue_capacity_denied_item, reset_failed_item_for_retry,
        retryable_worker_error, set_acceptance_outcome, total_acceptance_bytes, truncate_chars,
        valid_acceptance_criteria, valid_batch_limit, valid_item_page, CancelRunPlan,
        CreateBatchItem, RetryRefusal, StartFailure,
    };
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use phoenix_core::PhoenixError;
    use serde_json::{json, Value};
    use std::collections::HashSet;

    #[test]
    fn batch_list_limit_matches_alpha_bounds() {
        assert!(!valid_batch_limit(0));
        assert!(valid_batch_limit(1));
        assert!(valid_batch_limit(20));
        assert!(valid_batch_limit(100));
        assert!(!valid_batch_limit(101));
    }

    #[test]
    fn command_batch_title_exposes_a_bounded_single_line_objective_preview() {
        let title = command_batch_title("researcher", "Compare sources\nand summarize evidence");
        assert_eq!(title, "researcher: Compare sources and summarize evidence");

        let long_title = command_batch_title("specialist", &"x".repeat(2_000));
        assert!(long_title.len() <= 300);
        assert!(long_title.ends_with('…'));
        assert!(!long_title.chars().any(char::is_control));
    }

    #[test]
    fn batch_item_pagination_rejects_out_of_range_values() {
        assert!(valid_item_page(1));
        assert!(valid_item_page(500));
        assert!(!valid_item_page(0));
        assert!(!valid_item_page(501));
    }

    #[test]
    fn batch_concurrency_uses_configured_ceiling_and_allows_only_lower_overrides() {
        assert_eq!(configured_batch_concurrency(4, None), Ok(4));
        assert_eq!(configured_batch_concurrency(4, Some(2)), Ok(2));
        assert_eq!(configured_batch_concurrency(4, Some(0)), Err(4));
        assert_eq!(configured_batch_concurrency(4, Some(5)), Err(4));
        assert_eq!(configured_batch_concurrency(128, None), Ok(100));
    }

    #[test]
    fn batch_live_window_is_bounded_and_advances_past_terminal_items() {
        assert_eq!(effective_live_window(None, 150), Ok(100));
        assert_eq!(effective_live_window(Some(2), 3), Ok(2));
        assert_eq!(effective_live_window(Some(4), 3), Err(3));
        assert_eq!(effective_live_window(Some(0), 3), Err(3));

        let items = vec![
            json!({"id":"one", "status":"succeeded"}),
            json!({"id":"two", "status":"pending"}),
            json!({"id":"three", "status":"running"}),
            json!({"id":"four", "status":"pending"}),
        ];
        assert_eq!(
            live_batch_item_ids(&items, 2),
            HashSet::from(["two".to_owned(), "three".to_owned()])
        );
        let after_completion = vec![
            json!({"id":"one", "status":"succeeded"}),
            json!({"id":"two", "status":"succeeded"}),
            json!({"id":"three", "status":"pending"}),
            json!({"id":"four", "status":"pending"}),
        ];
        assert_eq!(
            live_batch_item_ids(&after_completion, 2),
            HashSet::from(["three".to_owned(), "four".to_owned()])
        );
    }

    #[test]
    fn phoenix_and_alpha_concurrency_names_resolve_without_conflicts() {
        assert_eq!(effective_requested_concurrency(None, None), Ok(None));
        assert_eq!(effective_requested_concurrency(Some(2), None), Ok(Some(2)));
        assert_eq!(effective_requested_concurrency(None, Some(3)), Ok(Some(3)));
        assert_eq!(
            effective_requested_concurrency(Some(3), Some(3)),
            Ok(Some(3))
        );
        assert_eq!(effective_requested_concurrency(Some(2), Some(3)), Err(()));
    }

    #[test]
    fn acceptance_criteria_are_validated_and_reported_separately_from_execution() {
        assert!(valid_acceptance_criteria(&[]));
        assert!(valid_acceptance_criteria(&["file:report.md exists".into()]));
        assert!(!valid_acceptance_criteria(&["  ".into()]));
        assert!(!valid_acceptance_criteria(&["same".into(), "same".into()]));

        let mut item = json!({
            "acceptance_criteria": ["file:report.md exists"],
            "acceptance": {"status": "pending"}
        });
        set_acceptance_outcome(
            &mut item,
            "unverified",
            "No evidence evaluator is configured.",
        );
        assert_eq!(item["acceptance"]["status"], "unverified");
        assert_eq!(item["acceptance"]["evaluated_at"], Value::Null);
    }

    fn readback_evidence(
        read_text: &str,
        fail_read: bool,
    ) -> (
        Vec<phoenix_storage_surrealdb::MessageRow>,
        Vec<phoenix_storage_surrealdb::EventRow>,
    ) {
        use phoenix_core::{ContentPart, ToolCall};
        use phoenix_storage_surrealdb::{EventRow, MessageRow};

        let calls = vec![
            ToolCall {
                id: "write-1".into(),
                name: "fs_write".into(),
                arguments: json!({"path":"report.txt", "content":"hello"}),
            },
            ToolCall {
                id: "read-1".into(),
                name: "fs_read".into(),
                arguments: json!({"path":"report.txt"}),
            },
        ];
        let messages = vec![
            MessageRow {
                id: "assistant-1".into(),
                thread_id: "thread-1".into(),
                role: "assistant".into(),
                parts: "[]".into(),
                tool_calls: Some(serde_json::to_string(&calls).unwrap()),
                tool_call_id: None,
                name: None,
                created_at: "2026-01-01T00:00:00Z".into(),
                run_id: Some("run-1".into()),
            },
            MessageRow {
                id: "write-result".into(),
                thread_id: "thread-1".into(),
                role: "tool".into(),
                parts: serde_json::to_string(&[ContentPart::text("written")]).unwrap(),
                tool_calls: None,
                tool_call_id: Some("write-1".into()),
                name: Some("fs_write".into()),
                created_at: "2026-01-01T00:00:01Z".into(),
                run_id: Some("run-1".into()),
            },
            MessageRow {
                id: "read-result".into(),
                thread_id: "thread-1".into(),
                role: "tool".into(),
                parts: serde_json::to_string(&[ContentPart::text(read_text)]).unwrap(),
                tool_calls: None,
                tool_call_id: Some("read-1".into()),
                name: Some("fs_read".into()),
                created_at: "2026-01-01T00:00:02Z".into(),
                run_id: Some("run-1".into()),
            },
        ];
        let event = |seq, kind: &str, call_id: &str, tool_name: &str, is_error: Option<bool>| {
            EventRow {
            id: format!("event-{seq}"), run_id: "run-1".into(), seq, kind: kind.into(),
            severity: "info".into(), message: "tool event".into(),
            payload: json!({"call_id":call_id,"tool_name":tool_name,"is_error":is_error,"truncated":false}).to_string(),
            created_at: "2026-01-01T00:00:00Z".into(),
        }
        };
        let events = vec![
            event(1, "tool.requested", "write-1", "fs_write", None),
            event(2, "tool.completed", "write-1", "fs_write", Some(false)),
            event(3, "tool.requested", "read-1", "fs_read", None),
            event(
                4,
                if fail_read {
                    "tool.failed"
                } else {
                    "tool.completed"
                },
                "read-1",
                "fs_read",
                Some(fail_read),
            ),
        ];
        (messages, events)
    }

    #[test]
    fn acceptance_evaluator_requires_correlated_successful_exact_readback() {
        let (messages, events) = readback_evidence("hello", false);
        let result =
            evaluate_batch_acceptance_records(&["Read file exactly `hello`"], &messages, &events)
                .unwrap();
        assert_eq!(result["status"], "met");
        assert_eq!(
            result["criteria"][0]["evidence_kind"],
            "exact_text_readback"
        );

        for criterion in ["Read file exactly \"hello\"", "Read file exactly 'hello'"] {
            let (messages, events) = readback_evidence("hello", false);
            let result = evaluate_batch_acceptance_records(&[criterion], &messages, &events)
                .expect("supported quote delimiters should parse");
            assert_eq!(result["status"], "met", "criterion: {criterion}");
        }

        let (messages, events) = readback_evidence("different", false);
        let result =
            evaluate_batch_acceptance_records(&["Read file exactly `hello`"], &messages, &events)
                .unwrap();
        assert_eq!(result["status"], "not_met");

        let (messages, events) = readback_evidence("hello", false);
        let result = evaluate_batch_acceptance_records(
            &["File artifact at `report.txt` exists and is non-empty."],
            &messages,
            &events,
        )
        .unwrap();
        assert_eq!(result["status"], "met");
        assert_eq!(result["criteria"][0]["evidence_kind"], "artifact_digest");

        let (messages, events) = readback_evidence("", false);
        let result = evaluate_batch_acceptance_records(
            &["File artifact at `report.txt` exists and is non-empty."],
            &messages,
            &events,
        )
        .unwrap();
        assert_eq!(result["status"], "not_met");
    }

    #[test]
    fn acceptance_evaluator_never_promotes_unverified_or_failed_evidence() {
        let (messages, events) = readback_evidence("hello", true);
        assert!(evaluate_batch_acceptance_records(
            &["Read file exactly `hello`"],
            &messages,
            &events,
        )
        .is_none());

        let (messages, events) = readback_evidence("hello", false);
        assert!(evaluate_batch_acceptance_records(
            &["The implementation is production ready"],
            &messages,
            &events,
        )
        .is_none());
    }

    #[test]
    fn auto_test_acceptance_requires_latest_correlated_complete_receipt() {
        use phoenix_core::ToolCall;
        use std::collections::HashMap;

        let make_evidence = |arguments: Value, receipt: Value| {
            let calls = HashMap::from([(
                "test-1".to_owned(),
                ToolCall {
                    id: "test-1".into(),
                    name: "auto_test_and_repair".into(),
                    arguments,
                },
            )]);
            let requests =
                HashMap::from([("test-1".to_owned(), ("auto_test_and_repair".into(), 4))]);
            let completions = HashMap::from([("test-1".to_owned(), (true, false, 6))]);
            let results = HashMap::from([(
                "test-1".to_owned(),
                ("auto_test_and_repair".into(), receipt.to_string()),
            )]);
            (calls, requests, completions, results)
        };
        let passing = json!({
            "status":"passed", "execution":"argv", "ecosystem":"rust_cargo",
            "command":["cargo","test"], "exit_code":0, "failure_count":0,
            "timed_out":false, "truncated":false
        });
        let evidence = make_evidence(json!({"timeout_seconds":60}), passing.clone());
        assert!(
            evaluate_auto_test_receipt(&evidence.0, &evidence.1, &evidence.2, &evidence.3)
                .unwrap()
                .0
        );

        let custom_command = make_evidence(json!({"test_command":"cargo test"}), passing);
        assert!(evaluate_auto_test_receipt(
            &custom_command.0,
            &custom_command.1,
            &custom_command.2,
            &custom_command.3,
        )
        .is_none());

        let truncated = make_evidence(
            json!({}),
            json!({
                "status":"passed", "execution":"argv", "ecosystem":"rust_cargo",
                "command":["cargo","test"], "exit_code":0, "failure_count":0,
                "timed_out":false, "truncated":true
            }),
        );
        assert!(
            evaluate_auto_test_receipt(&truncated.0, &truncated.1, &truncated.2, &truncated.3,)
                .is_none()
        );
    }

    #[test]
    fn aggregate_acceptance_payload_size_is_bounded() {
        let items = [
            CreateBatchItem {
                key: None,
                label: None,
                prompt: "task".into(),
                acceptance_criteria: vec!["a".repeat(128 * 1024)],
            },
            CreateBatchItem {
                key: None,
                label: None,
                prompt: "task".into(),
                acceptance_criteria: vec!["b".repeat(128 * 1024)],
            },
            CreateBatchItem {
                key: None,
                label: None,
                prompt: "task".into(),
                acceptance_criteria: vec!["c".into()],
            },
        ];
        assert_eq!(total_acceptance_bytes(&items), 256 * 1024 + 1);
    }

    #[test]
    fn batch_responses_bound_results_and_keep_prompts_out_of_public_item_views() {
        assert_eq!(truncate_chars("Phoenix 🚀", 8), ("Phoenix ".into(), true));
        assert_eq!(truncate_chars("short", 10), ("short".into(), false));

        let full_batch = json!({
            "id": "batch-a",
            "items": [{"id":"item-a", "prompt":"private task", "result":"a long result", "status":"succeeded"}]
        });
        let summary = public_batch_summary(full_batch);
        assert_eq!(summary["id"], "batch-a");
        assert!(summary.get("items").is_none());
        assert_eq!(summary["total_items"], 1);
        assert_eq!(summary["counts"]["succeeded"], 1);
        assert_eq!(summary["counts"]["pending"], 0);

        let item = json!({
            "id": "item-a",
            "prompt": "private task",
            "result": "0123456789",
            "status": "succeeded"
        });
        let compact = public_batch_item(item.clone(), false, 4, 8);
        assert!(compact.get("prompt").is_none());
        assert!(compact.get("result").is_none());
        assert_eq!(compact["result_preview"], "0123");
        assert_eq!(compact["result_truncated"], true);

        let detailed = public_batch_item(item, true, 4, 8);
        assert_eq!(detailed["result"], "01234567");
        assert_eq!(detailed["result_truncated"], true);
        assert!(detailed.get("prompt").is_none());
    }

    #[test]
    fn a_cancelling_batch_summary_accounts_for_every_item() {
        let summary = public_batch_summary(json!({
            "id": "batch-a",
            "items": [
                {"id": "item-a", "status": "cancelling"},
                {"id": "item-b", "status": "succeeded"},
                {"id": "item-c", "status": "failed"}
            ]
        }));
        assert_eq!(summary["total_items"], 3);
        assert_eq!(summary["counts"]["cancelling"], 1);
        let counts = summary["counts"].as_object().expect("counts is an object");
        let counted: u64 = counts.values().filter_map(Value::as_u64).sum();
        assert_eq!(counted, 3, "counts must sum to total_items: {counts:?}");
    }

    #[test]
    fn keyed_batch_submissions_are_stable_owner_thread_scoped_and_payload_sensitive() {
        let id = keyed_batch_id("owner-a", "thread-a", "run:tool-call");
        assert_eq!(id, keyed_batch_id("owner-a", "thread-a", "run:tool-call"));
        assert_ne!(id, keyed_batch_id("owner-b", "thread-a", "run:tool-call"));
        assert_ne!(id, keyed_batch_id("owner-a", "thread-b", "run:tool-call"));

        let items = [CreateBatchItem {
            key: Some("source-review".into()),
            label: Some("read source".into()),
            prompt: "inspect this file".into(),
            acceptance_criteria: vec!["file:report.md exists".into()],
        }];
        let original = batch_submission_digest("thread-a", "review", None, None, &items).unwrap();
        assert_eq!(
            original,
            batch_submission_digest("thread-a", "review", None, None, &items).unwrap()
        );
        assert_ne!(
            original,
            batch_submission_digest("thread-a", "review", Some(1), None, &items).unwrap()
        );
        assert_ne!(
            original,
            batch_submission_digest("thread-a", "review", None, Some(1), &items).unwrap()
        );
    }

    #[test]
    fn batch_submission_fingerprint_covers_named_profile_and_preserves_legacy_retries() {
        let items = [CreateBatchItem {
            key: Some("item-1".into()),
            label: None,
            prompt: "inspect the change".into(),
            acceptance_criteria: vec![],
        }];
        let (review, legacy_review) = batch_submission_digest_with_profile(
            "thread-a",
            "review",
            None,
            None,
            Some("reviewer"),
            &items,
        )
        .unwrap();
        let (research, _) = batch_submission_digest_with_profile(
            "thread-a",
            "review",
            None,
            None,
            Some("researcher"),
            &items,
        )
        .unwrap();
        let (without_profile, legacy_without_profile) =
            batch_submission_digest_with_profile("thread-a", "review", None, None, None, &items)
                .unwrap();

        assert_ne!(review, research);
        assert_eq!(legacy_review, legacy_without_profile);
        assert_eq!(without_profile, legacy_without_profile);
    }

    #[test]
    fn batch_submission_replay_matches_legacy_fingerprint_only_for_same_profile() {
        let items = [CreateBatchItem {
            key: Some("item-1".into()),
            label: None,
            prompt: "inspect the change".into(),
            acceptance_criteria: vec![],
        }];
        let (current, legacy) = batch_submission_digest_with_profile(
            "thread-a",
            "review",
            None,
            None,
            Some("reviewer"),
            &items,
        )
        .unwrap();
        let existing = super::LedgerRecord {
            collection: "thread_subagent_batch".into(),
            record_id: "batch-a".into(),
            owner_id: "owner-a".into(),
            state: "queued".into(),
            version: 1,
            body: json!({"submission_digest":legacy,"subagent_type":"reviewer"}),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        };

        assert!(batch_submission_matches(
            &existing,
            &current,
            &legacy,
            Some("reviewer")
        ));
        assert!(!batch_submission_matches(
            &existing,
            &current,
            &legacy,
            Some("researcher")
        ));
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
    fn a_succeeded_batch_is_never_relabelled_cancelled() {
        // Cancelling a finished batch used to flip an all-succeeded batch to
        // "cancelled" and then block resume.
        let body = json!({
            "cancel_requested": true,
            "items": [
                {"id": "a", "status": "succeeded"},
                {"id": "b", "status": "succeeded"},
            ]
        });
        assert_eq!(derived_batch_status(&body), "completed");
        assert!(batch_is_finished("completed"));
        assert!(batch_is_finished("failed"));
        assert!(batch_is_finished("cancelled"));
        assert!(!batch_is_finished("cancelling"));
        assert!(!batch_is_finished("paused"));

        let mut cancelled = json!({
            "cancel_requested": true,
            "items": [
                {"id": "a", "status": "cancelled"},
                {"id": "b", "status": "succeeded"},
            ]
        });
        derive_batch_state(&mut cancelled);
        assert_eq!(cancelled["status"], "cancelled");
    }

    #[test]
    fn a_batch_with_active_items_stays_cancelling_and_an_empty_batch_is_not_terminal() {
        let mut cancelling = json!({
            "cancel_requested": true,
            "items": [
                {"id": "a", "status": "cancelling"},
                {"id": "b", "status": "pending"},
            ]
        });
        derive_batch_state(&mut cancelling);
        assert_eq!(cancelling["status"], "cancelling");

        let mut empty = json!({"items": []});
        derive_batch_state(&mut empty);
        assert_eq!(empty["status"], "queued");
    }

    #[test]
    fn retrying_a_failed_item_keeps_operator_cancellation_and_pause() {
        let mut body = json!({
            "cancel_requested": true,
            "paused": true,
            "items": [
                {"id": "a", "status": "failed", "attempt_count": 2},
                {"id": "b", "status": "pending"}
            ]
        });
        assert_eq!(
            prepare_item_retry(&mut body, "a"),
            Err(RetryRefusal::BatchCancelling)
        );
        assert_eq!(
            body["items"][0]["status"], "failed",
            "a cancelling batch is not resurrected by a retry"
        );

        body["cancel_requested"] = json!(false);
        assert_eq!(prepare_item_retry(&mut body, "a"), Ok(()));
        assert_eq!(body["items"][0]["status"], "pending");
        assert_eq!(
            body["paused"],
            json!(true),
            "a retry does not unpause the batch"
        );
        assert_eq!(body["cancel_requested"], json!(false));

        assert_eq!(
            prepare_item_retry(&mut body, "a"),
            Err(RetryRefusal::ItemNotFailed)
        );
    }

    #[test]
    fn retrying_an_item_in_a_terminal_batch_is_refused() {
        let mut failed = json!({
            "items": [
                {"id": "a", "status": "failed", "attempt_count": 2},
                {"id": "b", "status": "succeeded"}
            ]
        });
        assert_eq!(derived_batch_status(&failed), "failed");
        assert_eq!(
            prepare_item_retry(&mut failed, "a"),
            Err(RetryRefusal::BatchTerminal("failed".to_owned()))
        );
        assert_eq!(
            failed["items"][0]["status"], "failed",
            "a terminal batch is never resurrected by an item retry"
        );

        let mut completed = json!({"items": [{"id": "a", "status": "succeeded"}]});
        assert_eq!(
            prepare_item_retry(&mut completed, "a"),
            Err(RetryRefusal::BatchTerminal("completed".to_owned()))
        );

        let mut cancelled = json!({
            "cancel_requested": true,
            "items": [{"id": "a", "status": "cancelled"}]
        });
        assert_eq!(
            prepare_item_retry(&mut cancelled, "a"),
            Err(RetryRefusal::BatchCancelling)
        );
        assert_eq!(
            cancelled["items"][0]["status"], "cancelled",
            "a cancelled batch stays refused"
        );
    }

    #[test]
    fn manual_retry_resets_attempt_budget_and_retains_previous_attempt_details() {
        let mut item = json!({
            "status": "failed",
            "attempt_count": 3,
            "key": "analysis",
            "run_id": "run-old",
            "child_thread_id": "thread-old",
            "error": "provider failed",
            "result": "partial output",
            "acceptance": {"status": "not_met"},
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
        assert_eq!(item["attempts"][0]["result"], "partial output");
        assert_eq!(item["attempts"][0]["acceptance"]["status"], "not_met");
        assert_eq!(item["attempts"][0]["key"], "analysis");
    }

    #[test]
    fn expired_pre_admission_lease_is_requeued_with_attempt_history() {
        let mut item = json!({
            "status": "leased",
            "attempt_count": 1,
            "key": "analysis",
            "run_id": "run-not-created",
            "child_thread_id": "thread-orphaned",
            "leased_at": 10.0,
            "started_at": 10.0,
            "acceptance_criteria": ["report exists"],
            "acceptance": {"status": "pending"}
        });

        assert_eq!(recover_expired_lease(&mut item, 3, 20.0), "requeued");
        assert_eq!(item["status"], "pending");
        assert_eq!(item["attempt_count"], 1);
        assert_eq!(item["run_id"], Value::Null);
        assert_eq!(item["child_thread_id"], Value::Null);
        assert_eq!(item["attempts"][0]["outcome"], "lease_expired_requeued");
        assert_eq!(item["attempts"][0]["run_id"], "run-not-created");
        assert_eq!(item["acceptance"]["status"], "pending");
    }

    #[test]
    fn expired_pre_admission_lease_fails_after_configured_attempt_limit() {
        let mut item = json!({
            "status": "leased",
            "attempt_count": 2,
            "key": "analysis",
            "run_id": "run-not-created",
            "child_thread_id": "thread-orphaned",
            "leased_at": 10.0,
            "acceptance_criteria": ["report exists"],
            "acceptance": {"status": "pending"}
        });

        assert_eq!(recover_expired_lease(&mut item, 2, 20.0), "exhausted");
        assert_eq!(item["status"], "failed");
        assert_eq!(item["attempts"][0]["outcome"], "lease_expired_exhausted");
        assert_eq!(item["acceptance"]["status"], "not_evaluated");
    }

    #[test]
    fn cancelling_pending_items_closes_acceptance_as_not_evaluated() {
        let mut item = json!({
            "status": "pending",
            "acceptance_criteria": ["file:report.md exists"],
            "acceptance": {"status": "pending"}
        });
        cancel_pending_item(&mut item, 12.5);
        assert_eq!(item["status"], "cancelled");
        assert_eq!(item["ended_at"], 12.5);
        assert_eq!(item["acceptance"]["status"], "not_evaluated");
    }

    #[test]
    fn batch_worker_retries_transient_errors_but_stops_for_permanent_ones() {
        assert!(retryable_worker_error(
            &StatusCode::SERVICE_UNAVAILABLE.into_response()
        ));
        assert!(retryable_worker_error(
            &StatusCode::CONFLICT.into_response()
        ));
        assert!(!retryable_worker_error(
            &StatusCode::NOT_FOUND.into_response()
        ));
        assert!(!retryable_worker_error(
            &StatusCode::FORBIDDEN.into_response()
        ));
    }

    #[test]
    fn capacity_denied_run_start_is_requeued_while_other_start_errors_fail() {
        // The admission denial is transient: the permit is released when an
        // active run ends, so the item must go back to the queue.
        assert_eq!(
            classify_start_failure(&PhoenixError::RateLimited {
                provider: "gateway_run_capacity_exhausted".into(),
                retry_after_ms: 1_000,
            }),
            StartFailure::Requeue
        );
        assert_eq!(
            classify_start_failure(&PhoenixError::provider("openai", "boom")),
            StartFailure::Fail
        );
        assert_eq!(
            classify_start_failure(&PhoenixError::Invalid("bad thread".into())),
            StartFailure::Fail
        );
    }

    #[test]
    fn a_capacity_requeued_item_stays_pending_and_keeps_its_attempt_count() {
        let mut item = json!({
            "status": "leased",
            "attempt_count": 2,
            "key": "analysis",
            "run_id": "run-not-created",
            "child_thread_id": "thread-orphaned",
            "leased_at": 10.0,
            "started_at": 10.0,
            "acceptance_criteria": ["report exists"],
            "acceptance": {"status": "pending"}
        });

        requeue_capacity_denied_item(&mut item, 20.0);

        assert_eq!(item["status"], "pending");
        assert_eq!(item["attempt_count"], 2);
        assert_eq!(item["run_id"], Value::Null);
        assert_eq!(item["child_thread_id"], Value::Null);
        assert_eq!(item["leased_at"], Value::Null);
        assert_eq!(item["started_at"], Value::Null);
        assert_eq!(
            item["error"],
            Value::Null,
            "a transient denial is not presented as a final error"
        );
        assert_eq!(item["attempts"][0]["outcome"], "capacity_requeued");
        assert_eq!(item["attempts"][0]["run_id"], "run-not-created");
        assert_eq!(item["acceptance"]["status"], "pending");
    }

    #[test]
    fn cancel_refuses_without_a_run_repository_before_persisting() {
        let body = json!({
            "cancel_requested": true,
            "items": [
                {"id": "a", "status": "cancelling", "run_id": "run-a",
                 "child_thread_id": "thread-a"},
                {"id": "b", "status": "cancelled"},
            ]
        });
        assert_eq!(
            plan_batch_cancel(&body, false),
            CancelRunPlan::RunRepositoryUnavailable,
            "the cancel must be refused before it is stored, not after"
        );
        assert_eq!(plan_batch_cancel(&body, true), CancelRunPlan::CancelRuns);

        let idle = json!({
            "cancel_requested": true,
            "items": [{"id": "a", "status": "pending"}],
        });
        assert_eq!(
            plan_batch_cancel(&idle, false),
            CancelRunPlan::PersistOnly,
            "a batch with no active runs needs no run repository"
        );
    }
}
