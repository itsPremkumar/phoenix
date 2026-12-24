use std::collections::BTreeMap;
use std::str::FromStr;

use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_core::{GoalId, GoalState, ThreadId};
use phoenix_security::identity::{Action, Principal, Resource};
use phoenix_storage_surrealdb::{OwnedResource, Ownership, SwarmRepository, TaskRepository};
use phoenix_tools::{ApprovalState, Origin, ToolInvocation};

use super::{
    bad, conflict, created, journal, ledger_for, map_error, mutate_and_journal, new_id, not_found,
    ok, record_json, required_str, unavailable,
};
use crate::AppState;

const BOT_CLAIM: &str = "bot_claim";
const DISTILL: &str = "skill_distill_request";
const QUARANTINE: &str = "skill_quarantine";
const REGENERATE: &str = "thread_regenerate_request";
const BROWSER: &str = "thread_browser_request";
const RUN_REQUEST: &str = "threadless_run_request";
const OAUTH: &str = "oauth_flow";
const SWARM_RUN: &str = "swarm_async_run";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/bots/{bot_name}/claim", post(claim_bot))
        .route("/api/skills/workshop/distill", post(distill_skill))
        .route("/api/skills/tiers/quarantine", post(quarantine_skill))
        .route(
            "/api/threads/{thread_id}/runs/regenerate/prepare",
            post(prepare_regenerate),
        )
        .route(
            "/api/threads/{thread_id}/runs/edit-regenerate/prepare",
            post(prepare_edit_regenerate),
        )
        .route(
            "/api/threads/{thread_id}/browser/navigate",
            post(browser_navigate),
        )
        .route("/api/runs/stream", post(threadless_stream))
        .route("/api/runs/wait", post(threadless_wait))
        .route("/api/v1/auth/oauth/{provider}", get(oauth_start))
        .route("/api/v1/auth/callback/{provider}", get(oauth_callback))
        .route("/api/models/free/catalog", get(free_catalog))
        .route("/api/side-effects/{tool_call_id}", get(side_effect_detail))
        .route("/api/compat/openai/chat/completions", post(openai_compat))
        .route("/api/swarms/{swarm_id}/run-async", post(run_swarm_async))
        .route(
            "/api/swarms/{swarm_id}/tasks/{task_id}",
            get(swarm_task_detail),
        )
}

async fn claim_bot(
    State(state): State<AppState>,
    principal: Principal,
    Path(bot_name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let ttl = body
        .get("lease_seconds")
        .and_then(Value::as_i64)
        .unwrap_or(300)
        .clamp(30, 86_400);
    let id = bot_name.clone();
    let existing = match ledger.get(BOT_CLAIM, &id).await {
        Ok(existing) => existing,
        Err(error) => return map_error(error),
    };
    if let Some(record) = &existing {
        if record.state == "claimed" {
            let expires = record
                .body
                .get("expires_at")
                .and_then(Value::as_str)
                .unwrap_or("");
            if expires > crate::routes::iso_now().as_str() {
                return conflict(format!("`{bot_name}` is already claimed until {expires}"));
            }
        }
    }
    let holder = body
        .get("holder")
        .and_then(Value::as_str)
        .unwrap_or("operator")
        .to_owned();
    let expires_at = (chrono::Utc::now() + chrono::Duration::seconds(ttl))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let record = json!({
        "bot": bot_name,
        "holder": holder,
        "lease_seconds": ttl,
        "expires_at": expires_at,
        "task": body.get("task").cloned().unwrap_or(Value::Null),
    });
    let version = existing.as_ref().map(|record| record.version);
    match ledger.put(BOT_CLAIM, &id, "claimed", record, version).await {
        Ok(record) => {
            let _ = journal(
                &ledger,
                BOT_CLAIM,
                &id,
                "bot_claimed",
                json!({"holder": holder, "expires_at": expires_at}),
            )
            .await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn distill_skill(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let source = match required_str(&body, "source") {
        Ok(source) => source,
        Err(response) => return response,
    };
    let id = new_id("distill");
    let record = json!({
        "source": source,
        "objective": body.get("objective").cloned().unwrap_or(Value::Null),
        "state_only": true,
        "detail": "the distillation request is durable; compiling a skill from it is the skill workshop's job",
        "requested_at": crate::routes::iso_now(),
    });
    match ledger.put(DISTILL, &id, "requested", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(
                &ledger,
                DISTILL,
                &id,
                "distill_requested",
                json!({"source": source}),
            )
            .await;
            (
                axum::http::StatusCode::ACCEPTED,
                Json(json!({
                    "request_id": id,
                    "state": "requested",
                    "state_only": true,
                    "record": record_json(&record),
                })),
            )
                .into_response()
        }
        Err(error) => map_error(error),
    }
}

async fn quarantine_skill(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let skill = match required_str(&body, "skill") {
        Ok(skill) => skill,
        Err(response) => return response,
    };
    let reason = body
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or("operator quarantine")
        .to_owned();
    if let Err(error) = state
        .skills()
        .set_skill_tier(
            &skill,
            phoenix_storage_surrealdb::SkillTier::Quarantined,
            Some(&reason),
        )
        .await
    {
        return map_error(error);
    }
    let record = json!({
        "skill": skill,
        "reason": reason,
        "tier_change": "applied",
        "detail": "the skill's tier is quarantined in the skill repository",
        "at": crate::routes::iso_now(),
    });
    let existing = match ledger.get(QUARANTINE, &skill).await {
        Ok(existing) => existing,
        Err(error) => return map_error(error),
    };
    let version = existing.as_ref().map(|record| record.version);
    match ledger
        .put(QUARANTINE, &skill, "quarantined", record, version)
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                QUARANTINE,
                &skill,
                "skill_quarantined",
                json!({"reason": reason}),
            )
            .await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn prepare_regenerate(
    State(state): State<AppState>,
    principal: Principal,
    Path(thread_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let id = new_id("regen");
    let record = json!({
        "thread_id": thread_id,
        "kind": "regenerate",
        "run_id": body.get("run_id").cloned().unwrap_or(Value::Null),
        "message_id": body.get("message_id").cloned().unwrap_or(Value::Null),
        "requested_at": crate::routes::iso_now(),
    });
    match ledger
        .put(REGENERATE, &id, "prepared", record, Some(0))
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                REGENERATE,
                &id,
                "regenerate_prepared",
                json!({"thread_id": record.body["thread_id"]}),
            )
            .await;
            created(json!({
                "prepared": record_json(&record),
                "next": format!("/api/threads/{thread_id}/runs/stream"),
                "detail": "the preparation is recorded; the stream route performs the regeneration",
            }))
        }
        Err(error) => map_error(error),
    }
}

async fn prepare_edit_regenerate(
    State(state): State<AppState>,
    principal: Principal,
    Path(thread_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let edited = match body.get("content").and_then(Value::as_str) {
        Some(content) if !content.trim().is_empty() => content.to_owned(),
        _ => return bad("`content` is required: an edit-regenerate needs the edited message"),
    };
    let id = new_id("editregen");
    let record = json!({
        "thread_id": thread_id,
        "kind": "edit_regenerate",
        "message_id": body.get("message_id").cloned().unwrap_or(Value::Null),
        "edited_content": edited,
        "requested_at": crate::routes::iso_now(),
    });
    match ledger
        .put(REGENERATE, &id, "prepared", record, Some(0))
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                REGENERATE,
                &id,
                "edit_regenerate_prepared",
                json!({"thread_id": record.body["thread_id"]}),
            )
            .await;
            created(json!({
                "prepared": record_json(&record),
                "next": format!("/api/threads/{thread_id}/runs/stream"),
            }))
        }
        Err(error) => map_error(error),
    }
}

async fn browser_navigate(
    State(state): State<AppState>,
    principal: Principal,
    Path(thread_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        Resource::Runs,
        Action::Execute,
    ) {
        return response;
    }
    let thread = match ThreadId::from_str(&thread_id) {
        Ok(thread) => thread,
        Err(_) => {
            return crate::api_error(axum::http::StatusCode::BAD_REQUEST, "invalid thread id")
        }
    };
    match state
        .ownership_repository
        .check_ownership(OwnedResource::Threads, &thread_id, &principal)
        .await
    {
        Ok(Ownership::Owned) => {}
        Ok(Ownership::Foreign) => {
            return crate::api_error(
                axum::http::StatusCode::FORBIDDEN,
                "this thread belongs to another account",
            );
        }
        Ok(Ownership::Missing) => return not_found(format!("thread `{thread_id}`")),
        Err(error) => return crate::phoenix_error(error),
    }
    if !state
        .tools
        .specs()
        .iter()
        .any(|spec| spec.name == phoenix_tools::browser::NAVIGATE_TOOL)
    {
        return crate::api_error(
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            "browser navigation is disabled; enable the Phoenix browser toolset",
        );
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    let url = match required_str(&body, "url") {
        Ok(url) => url,
        Err(response) => return response,
    };
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return bad("`url` must be an absolute http(s) URL");
    }
    let persisted_url = match url::Url::parse(&url) {
        Ok(mut parsed) => {
            parsed.set_query(None);
            parsed.set_fragment(None);
            parsed.to_string()
        }
        Err(_) => return bad("`url` must be a valid absolute http(s) URL"),
    };
    let id = new_id("nav");
    let owner_id = crate::memory_owner_for_principal(&principal);
    let record = json!({
        "thread_id": thread_id,
        "url": persisted_url,
        "state_only": false,
        "detail": "navigation is executed by the owner/thread-scoped Phoenix browser session",
        "requested_at": crate::routes::iso_now(),
    });
    if let Err(error) = ledger
        .put_and_append_event(
            BROWSER,
            &id,
            "running",
            record,
            Some(0),
            "browser_navigation_started",
            json!({"thread_id": thread_id, "url": persisted_url}),
        )
        .await
    {
        return map_error(error);
    }

    let output = state
        .tools
        .invoke(
            ToolInvocation::new(
                format!("browser-navigation:{id}"),
                phoenix_tools::browser::NAVIGATE_TOOL,
                json!({"url": url}),
            )
            .with_context(Some(thread), None)
            .with_owner_id(Some(owner_id))
            .with_origin(Origin::Product)
            .with_approval(ApprovalState::ApprovedOnce),
        )
        .await
        .output();

    if output.is_error {
        if let Err(response) = mutate_and_journal(
            &ledger,
            BROWSER,
            &id,
            Some("failed"),
            Some(&["running"]),
            "browser_navigation_failed",
            |_| json!({"thread_id": thread_id}),
            |body| {
                body["failure"] = json!("browser_tool_failed");
                body["completed_at"] = json!(crate::routes::iso_now());
                Ok(())
            },
        )
        .await
        {
            return response;
        }
        tracing::warn!(request_id = %id, "browser navigation failed");
        return crate::api_error(
            axum::http::StatusCode::BAD_GATEWAY,
            "the configured browser could not complete navigation",
        );
    }

    let result = output
        .structured
        .unwrap_or_else(|| json!({"text": output.content}));
    let actual_url = result
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or(url.as_str())
        .to_owned();
    let title = result
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if let Err(response) = mutate_and_journal(
        &ledger,
        BROWSER,
        &id,
        Some("succeeded"),
        Some(&["running"]),
        "browser_navigation_succeeded",
        |_| json!({"thread_id": thread_id, "title": title, "url": persisted_url}),
        |body| {
            body["result"] = json!({
                "url": actual_url,
                "title": title,
                "text_characters": result.get("text").and_then(Value::as_str).map(|text| text.chars().count()).unwrap_or(0),
            });
            body["completed_at"] = json!(crate::routes::iso_now());
            Ok(())
        },
    )
    .await
    {
        return response;
    }
    (
        axum::http::StatusCode::ACCEPTED,
        Json(json!({
            "request_id": id,
            "thread_id": thread_id,
            "url": actual_url,
            "title": title,
            "result": result,
            "state": "succeeded",
            "state_only": false,
        })),
    )
        .into_response()
}

/// Resolve the thread a threadless run request names.
///
/// A client-supplied id used to be persisted verbatim, so
/// `{"thread_id": "anything"}` produced a request row pointing at a thread
/// that could never exist. The id must now parse as a [`ThreadId`]; omitting it
/// mints a fresh valid one, matching `/api/runs/wait`.
fn requested_thread_id(body: &Value) -> Result<ThreadId, Response> {
    match body.get("thread_id") {
        None | Some(Value::Null) => Ok(ThreadId::new()),
        Some(Value::String(raw)) => {
            ThreadId::from_str(raw).map_err(|_| bad("`thread_id` must be a valid thread id"))
        }
        Some(_) => Err(bad("`thread_id` must be a string")),
    }
}

async fn threadless_stream(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let input = match required_str(&body, "input") {
        Ok(input) => input,
        Err(response) => return response,
    };
    let supplied_thread = body.get("thread_id").and_then(Value::as_str).is_some();
    let thread_id = match requested_thread_id(&body) {
        Ok(thread_id) => thread_id,
        Err(response) => return response,
    };
    if supplied_thread {
        match state
            .ownership_repository
            .check_ownership(OwnedResource::Threads, &thread_id.to_string(), &principal)
            .await
        {
            Ok(Ownership::Owned) => {}
            Ok(Ownership::Foreign) => {
                return crate::api_error(
                    axum::http::StatusCode::FORBIDDEN,
                    "this thread belongs to another account",
                );
            }
            Ok(Ownership::Missing) => return not_found(format!("thread `{thread_id}`")),
            Err(error) => return crate::phoenix_error(error),
        }
    }
    let thread_id = thread_id.to_string();
    let id = new_id("runreq");
    let record = json!({
        "thread_id": thread_id,
        "input": input,
        "mode": "stream",
        "created_at": crate::routes::iso_now(),
    });
    match ledger.put(RUN_REQUEST, &id, "prepared", record, Some(0)).await {
        Ok(record) => (
            axum::http::StatusCode::ACCEPTED,
            Json(json!({
                "request_id": id,
                "thread_id": record.body["thread_id"],
                "stream_url": format!("/api/threads/{}/runs/stream", record.body["thread_id"].as_str().unwrap_or("")),
                "detail": "threadless runs are prepared here and streamed by the thread-scoped route, which owns the run lifecycle",
            })),
        )
            .into_response(),
        Err(error) => map_error(error),
    }
}

async fn threadless_wait(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let input = match required_str(&body, "input") {
        Ok(input) => input,
        Err(response) => return response,
    };
    let thread_id = new_id("thread");
    let id = new_id("runreq");
    let record = json!({
        "thread_id": thread_id,
        "input": input,
        "mode": "wait",
        "created_at": crate::routes::iso_now(),
    });
    match ledger.put(RUN_REQUEST, &id, "prepared", record, Some(0)).await {
        Ok(record) => (
            axum::http::StatusCode::ACCEPTED,
            Json(json!({
                "request_id": id,
                "thread_id": record.body["thread_id"],
                "detail": "a wait-style run needs the agent loop; dispatch it through the thread-scoped run route",
            })),
        )
            .into_response(),
        Err(error) => map_error(error),
    }
}

async fn oauth_start(
    State(state): State<AppState>,
    principal: Principal,
    Path(provider): Path<String>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let id = new_id("oauth");
    let state_token = new_id("state");
    let record = json!({
        "provider": provider,
        "state_token": state_token,
        "started_at": crate::routes::iso_now(),
    });
    match ledger.put(OAUTH, &id, "started", record, Some(0)).await {
        Ok(record) => ok(json!({
            "provider": provider,
            "state": state_token,
            "authorization_url": Value::Null,
            "configured": false,
            "detail": "no OAuth client is configured for this provider, so there is no redirect URL to return; the flow state is recorded",
            "record": record_json(&record),
        })),
        Err(error) => map_error(error),
    }
}

async fn oauth_callback(
    State(state): State<AppState>,
    principal: Principal,
    Path(provider): Path<String>,
    axum::extract::Query(params): axum::extract::Query<BTreeMap<String, String>>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let flows = match ledger.list(OAUTH, Some("started"), 200).await {
        Ok(flows) => flows,
        Err(error) => return map_error(error),
    };
    let state_token = params.get("state");
    let flow = flows.into_iter().find(|record| {
        record.body.get("provider").and_then(Value::as_str) == Some(provider.as_str())
            && match state_token {
                Some(token) => {
                    record.body.get("state_token").and_then(Value::as_str) == Some(token.as_str())
                }
                None => true,
            }
    });
    let Some(flow) = flow else {
        return bad("no matching OAuth flow; start one through /api/v1/auth/oauth/{provider}");
    };
    let code_present = params.contains_key("code");
    let mut value = flow.body.clone();
    value["callback_received"] = json!(true);
    value["code_present"] = json!(code_present);
    value["received_at"] = json!(crate::routes::iso_now());
    match ledger
        .put(
            OAUTH,
            &flow.record_id,
            "callback_received",
            value,
            Some(flow.version),
        )
        .await
    {
        Ok(record) => ok(json!({
            "provider": provider,
            "linked": false,
            "detail": "the callback is recorded; exchanging the code for a token needs a configured OAuth client",
            "record": record_json(&record),
        })),
        Err(error) => map_error(error),
    }
}

#[derive(Debug, Default, Deserialize)]
struct FreeCatalogQuery {
    refresh: Option<bool>,
    probe: Option<bool>,
}

async fn free_catalog(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<FreeCatalogQuery>,
) -> Response {
    if query.refresh.unwrap_or(false) || query.probe.unwrap_or(false) {
        return super::surfaces::free_probe(State(state), principal, None).await;
    }
    if !state.auth.allows(
        &principal,
        phoenix_security::identity::Permission::new(Resource::Models, Action::Read),
    ) {
        return crate::api_error(
            axum::http::StatusCode::FORBIDDEN,
            "model read permission is required",
        );
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    let mut configured = match state.config.resolve_providers() {
        Ok(providers) => providers
            .into_iter()
            .filter(|provider| provider.enabled && provider.api_key.is_empty())
            .collect::<Vec<_>>(),
        Err(error) => return crate::api_error(axum::http::StatusCode::SERVICE_UNAVAILABLE, error),
    };
    // Keyless authority providers (`auth_type: none` in
    // config/providers.toml) are configuration facts whether or not any
    // legacy provider block declared them; union them in so the catalog
    // is not empty on an authority-only deployment. A keyed provider whose
    // env var is merely unset must never be reported keyless — that is
    // why this keys on the authority auth declaration, not key emptiness.
    let authority_keyless = state.config.keyless_authority_providers();
    for kp in &authority_keyless {
        if !configured.iter().any(|provider| provider.id == kp.id) {
            configured.push(phoenix_config::ProviderConfig {
                id: kp.id.clone(),
                enabled: true,
                base_url: kp.base_url.clone(),
                ..Default::default()
            });
        }
    }
    let mut providers = std::collections::BTreeMap::<String, Value>::new();
    for provider in &configured {
        let authority = authority_keyless.iter().find(|kp| kp.id == provider.id);
        let (models_json, model_count, models_truncated) = match authority {
            Some(kp) => (
                kp.canonical_ids
                    .iter()
                    .take(25)
                    .map(|id| json!({ "id": id }))
                    .collect::<Vec<_>>(),
                json!(kp.canonical_ids.len()),
                kp.canonical_ids.len() > 25,
            ),
            None => (Vec::new(), Value::Null, false),
        };
        providers.insert(
            provider.id.clone(),
            json!({
                "name": provider.id,
                "healthy": Value::Null,
                "eligible": false,
                "discovery_ok": Value::Null,
                "discovery_error": Value::Null,
                "last_checked": Value::Null,
                "last_success": Value::Null,
                "last_error": Value::Null,
                "consecutive_failures": Value::Null,
                "cooldown_until": Value::Null,
                "latency_ms": Value::Null,
                "model_count": model_count,
                "models": models_json,
                "models_truncated": models_truncated,
                "source_labels": [],
            }),
        );
    }

    let probe_rows = match ledger.list("model_free_probe", None, 200).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let legacy_rows = match ledger.list("model_free_catalog", None, 200).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let configured_ids = configured
        .iter()
        .map(|provider| provider.id.as_str())
        .collect::<std::collections::HashSet<_>>();
    let mut latest = std::collections::HashMap::<String, (String, Value)>::new();
    let mut updated_at: Option<String> = None;
    for row in probe_rows.iter().chain(legacy_rows.iter()) {
        let timestamp = row
            .body
            .get("at")
            .and_then(Value::as_str)
            .unwrap_or(&row.created_at)
            .to_owned();
        if updated_at
            .as_ref()
            .is_none_or(|current| timestamp > *current)
        {
            updated_at = Some(timestamp.clone());
        }
        let snapshot = row.body.get("catalog").unwrap_or(&row.body);
        let Some(entries) = snapshot.get("providers").and_then(Value::as_array) else {
            continue;
        };
        for entry in entries {
            let Some(name) = entry.get("name").and_then(Value::as_str) else {
                continue;
            };
            if !configured_ids.contains(name) {
                continue;
            }
            let replace = latest
                .get(name)
                .is_none_or(|(seen_at, _)| timestamp > *seen_at);
            if replace {
                latest.insert(name.to_owned(), (timestamp.clone(), entry.clone()));
            }
        }
    }
    for (name, (_, entry)) in latest {
        providers.insert(name, entry);
    }
    let projection = super::free_router::router_projection(&state, &ledger)
        .await
        .ok();
    if let Some(projection) = &projection {
        if let Some(router_providers) = projection.get("router_providers").and_then(Value::as_array)
        {
            for router_provider in router_providers {
                let Some(name) = router_provider.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let Some(measured_at) = router_provider.get("last_checked").and_then(Value::as_str)
                else {
                    continue;
                };
                let entry = providers
                    .entry(name.to_string())
                    .or_insert_with(|| json!({"name": name}));
                let probe_older = entry
                    .get("last_checked")
                    .and_then(Value::as_str)
                    .is_none_or(|seen| seen < measured_at);
                if probe_older {
                    for field in [
                        "healthy",
                        "eligible",
                        "discovery_ok",
                        "discovery_error",
                        "last_checked",
                        "last_success",
                        "last_error",
                        "consecutive_failures",
                        "cooldown_until",
                        "latency_ms",
                        "model_count",
                        "models",
                        "source_labels",
                    ] {
                        if let Some(value) = router_provider.get(field) {
                            entry[field] = value.clone();
                        }
                    }
                }
            }
        }
    }
    let providers = providers.into_values().collect::<Vec<_>>();
    let empty = json!([]);
    let eligible = projection
        .as_ref()
        .and_then(|view| view.get("eligible_candidates"))
        .unwrap_or(&empty);
    ok(json!({
        "source": "phoenix-configured-keyless-providers",
        "updated_at": updated_at,
        "refreshed_at": updated_at,
        "ttl_seconds": 300,
        "selection_method": "eligible_candidates come from the durable free chat router: ranked by targeted provider, tri-state chat health and configured order, skipping cooldowns. Discovery alone never marks a provider healthy.",
        "health_values": "true=observed chat success, false=observed chat failure, null=not measured",
        "providers": providers,
        "eligible_candidates": eligible,
        "unavailable_reason": projection.as_ref().and_then(|view| view.get("unavailable_reason").cloned()).unwrap_or(Value::Null),
        "retry_after_ms": projection.as_ref().and_then(|view| view.get("retry_after_ms").cloned()).unwrap_or(Value::Null),
        "last_sync_at": projection.as_ref().and_then(|view| view.get("last_sync_at").cloned()).unwrap_or(Value::Null),
        "due_for_sync": projection.as_ref().and_then(|view| view.get("due_for_sync").cloned()).unwrap_or(json!(true)),
        "sync_endpoint": "/api/models/free/sync",
        "chat_endpoint": "/api/models/free/chat",
        "disclaimer": "Keyless provider discovery is not a promise of free pricing or availability. Do not send secrets to anonymous endpoints.",
    }))
}

async fn side_effect_detail(
    State(state): State<AppState>,
    principal: Principal,
    Path(tool_call_id): Path<String>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let mut found = Vec::new();
    for collection in ["tool_effect", "side_effect_reconciliation"] {
        if let Ok(Some(record)) = ledger.get(collection, &tool_call_id).await {
            found.push(json!({"collection": collection, "record": record_json(&record)}));
        }
    }
    if found.is_empty() {
        return not_found(format!("side effect `{tool_call_id}`"));
    }
    ok(json!({"tool_call_id": tool_call_id, "sources": found}))
}

async fn openai_compat(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = ledger_for(&state, &principal) {
        return response;
    }
    if body.get("messages").and_then(Value::as_array).is_none() {
        return bad("`messages` must be an array (OpenAI chat-completions shape)");
    }
    unavailable(
        "the OpenAI-compatible chat mount is not enabled for this installation; use /api/threads/{id}/runs/stream or the /v1/* assistants surface",
    )
}

async fn run_swarm_async(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
    body: Option<Json<Value>>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    if !state.task_worker_available {
        return unavailable(
            "the durable agent task worker is not running; enable orchestrator.enable_subagents before starting a swarm",
        );
    }
    let body = body.map(|Json(body)| body).unwrap_or(Value::Null);
    let mut policy_verdict: Option<String> = None;
    let owner_id = crate::memory_owner_for_principal(&principal);
    let swarms = state.swarms().scoped_to(&owner_id);
    let current = match swarms.get_swarm(&swarm_id).await {
        Ok(Some(swarm)) => swarm,
        Ok(None) => return not_found(format!("swarm `{swarm_id}`")),
        Err(error) => return crate::phoenix_error(error),
    };
    if current.state == "running" {
        return (
            axum::http::StatusCode::ACCEPTED,
            Json(json!({
                "status": "started_async",
                "swarm_id": current.id,
                "request_id": Value::Null,
                "already_running": true,
                "state_only": false,
                "swarm": current,
            })),
        )
            .into_response();
    }
    let goal_id = match current.goal_id.parse::<GoalId>() {
        Ok(id) => id,
        Err(_) => {
            return crate::api_error(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "swarm has an invalid goal identifier",
            )
        }
    };
    {
        let verdict = match crate::routes::policy::admission_verdict(
            &state,
            &owner_id,
            "swarm.run",
            "operator",
            &goal_id.to_string(),
        )
        .await
        {
            Ok(verdict) => verdict,
            Err(error) => {
                return crate::api_error(axum::http::StatusCode::INTERNAL_SERVER_ERROR, error);
            }
        };
        let word = verdict
            .get("verdict")
            .and_then(Value::as_str)
            .unwrap_or("approval")
            .to_string();
        if word == "deny" {
            let reason = verdict
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("operator policy");
            return crate::api_error(
                axum::http::StatusCode::FORBIDDEN,
                format!("the operator policy engine denied this swarm start: {reason}"),
            );
        }
        policy_verdict = Some(word);
    }
    let tasks_before_gate = state
        .tasks()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&owner_id);
    if let Ok(Some(goal_for_gate)) = tasks_before_gate.get_goal(goal_id).await {
        let plan_doc: Value = goal_for_gate
            .plan
            .as_deref()
            .and_then(|raw| serde_json::from_str(raw).ok())
            .unwrap_or(Value::Null);
        let requires_consensus = plan_doc
            .get("requires_consensus")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if requires_consensus {
            let consensus =
                crate::routes::workforce::newest_swarm_consensus_body(&state, &owner_id, &swarm_id)
                    .await;
            let approved = consensus
                .as_ref()
                .and_then(|body| body.get("result"))
                .and_then(|result| result.get("approved"))
                .and_then(Value::as_bool);
            if approved != Some(true) {
                let status = consensus
                    .as_ref()
                    .and_then(|body| body.get("result"))
                    .and_then(|result| result.get("status"))
                    .and_then(Value::as_str)
                    .unwrap_or("unresolved");
                return conflict(format!(
                    "swarm {swarm_id} requires consensus; the recorded result is {status} and execution stays gated"
                ));
            }
        }
    }
    let tasks = state
        .tasks()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&owner_id);
    let goal = match tasks.get_goal(goal_id).await {
        Ok(Some(goal)) => goal,
        Ok(None) => return not_found(format!("goal `{goal_id}`")),
        Err(error) => return crate::phoenix_error(error),
    };
    match GoalState::parse(&goal.state) {
        Some(GoalState::Planning) => {
            if let Err(error) = tasks.update_goal_state(goal_id, GoalState::Active).await {
                match tasks.get_goal(goal_id).await {
                    Ok(Some(current)) if current.state == GoalState::Active.as_str() => {}
                    _ => return crate::phoenix_error(error),
                }
            }
        }
        Some(GoalState::Active) => {}
        Some(state) => {
            return conflict(format!(
                "swarm goal is `{}` and cannot be started",
                state.as_str()
            ));
        }
        None => {
            return crate::api_error(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "swarm goal has an invalid state",
            )
        }
    }
    let id = new_id("swarmrun");
    let record = json!({
        "swarm_id": swarm_id,
        "objective": body.get("objective").cloned().unwrap_or(Value::Null),
        "execution": "phoenix_durable_task_worker",
        "policy_verdict": policy_verdict,
        "requested_at": crate::routes::iso_now(),
    });
    let record = match ledger
        .put_and_append_event(
            SWARM_RUN,
            &id,
            "launching",
            record,
            Some(0),
            "swarm_run_requested",
            json!({"swarm_id": swarm_id}),
        )
        .await
    {
        Ok((record, _)) => record,
        Err(error) => return map_error(error),
    };
    let (swarm, assigned_tasks) = match swarms.start_swarm(&swarm_id, "operator").await {
        Ok(started) => started,
        Err(error) => {
            if let Ok(Some(swarm)) = swarms.get_swarm(&swarm_id).await {
                if swarm.state == "running" {
                    let already_running = json!({
                        "swarm_id": swarm_id,
                        "execution": "phoenix_durable_task_worker",
                        "requested_at": record.body.get("requested_at").cloned().unwrap_or(Value::Null),
                        "started_at": crate::routes::iso_now(),
                    });
                    let receipt = ledger
                        .put_and_append_event(
                            SWARM_RUN,
                            &id,
                            "already_running",
                            already_running,
                            Some(record.version),
                            "swarm_run_already_running",
                            json!({"swarm_id": swarm_id}),
                        )
                        .await;
                    let mut response = json!({
                        "status": "started_async",
                        "request_id": id,
                        "swarm_id": swarm.id,
                        "already_running": true,
                        "state_only": false,
                        "swarm": swarm,
                    });
                    if receipt.is_err() {
                        response["journal_error"] = json!("swarm is running, but this duplicate launch receipt could not be persisted");
                    }
                    return (axum::http::StatusCode::ACCEPTED, Json(response)).into_response();
                }
            }
            let failure = json!({
                "swarm_id": swarm_id,
                "execution": "phoenix_durable_task_worker",
                "error": error.public_message(),
                "requested_at": record.body.get("requested_at").cloned().unwrap_or(Value::Null),
                "failed_at": crate::routes::iso_now(),
            });
            if let Err(persist_error) = ledger
                .put_and_append_event(
                    SWARM_RUN,
                    &id,
                    "launch_failed",
                    failure,
                    Some(record.version),
                    "swarm_run_launch_failed",
                    json!({"swarm_id": swarm_id}),
                )
                .await
            {
                tracing::error!(request_id = id, %persist_error, "failed to journal rejected swarm launch");
            }
            return crate::phoenix_error(error);
        }
    };
    let started = json!({
        "swarm_id": swarm_id,
        "execution": "phoenix_durable_task_worker",
        "assigned_tasks": assigned_tasks,
        "requested_at": record.body.get("requested_at").cloned().unwrap_or(Value::Null),
        "started_at": crate::routes::iso_now(),
    });
    match ledger
        .put_and_append_event(
            SWARM_RUN,
            &id,
            "started",
            started,
            Some(record.version),
            "swarm_run_started",
            json!({"swarm_id": swarm_id, "assigned_tasks": assigned_tasks}),
        )
        .await
    {
        Ok((record, _)) => (
            axum::http::StatusCode::ACCEPTED,
            Json(json!({
                "status": "started_async",
                "request_id": id,
                "swarm_id": swarm.id,
                "already_running": false,
                "state_only": false,
                "assigned_tasks": assigned_tasks,
                "swarm": swarm,
                "record": record_json(&record),
            })),
        )
            .into_response(),
        Err(error) => {
            tracing::error!(request_id = id, %error, "swarm started but launch journal update failed");
            (
                axum::http::StatusCode::ACCEPTED,
                Json(json!({
                    "status": "started_async",
                    "request_id": id,
                    "swarm_id": swarm.id,
                    "already_running": false,
                    "state_only": false,
                    "assigned_tasks": assigned_tasks,
                    "swarm": swarm,
                    "journal_error": "swarm started, but its final launch receipt could not be persisted",
                })),
            )
                .into_response()
        }
    }
}

async fn swarm_task_detail(
    State(state): State<AppState>,
    principal: Principal,
    Path((swarm_id, task_id)): Path<(String, String)>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    for collection in ["swarm_task_view", "task_swarm"] {
        if let Ok(Some(record)) = ledger.get(collection, &task_id).await {
            if record.body.get("swarm_id").and_then(Value::as_str) == Some(swarm_id.as_str()) {
                return ok(json!({"swarm_id": swarm_id, "task": record_json(&record)}));
            }
        }
    }
    not_found(format!("task `{task_id}` in swarm `{swarm_id}`"))
}

#[cfg(test)]
mod threadless_contract_tests {
    use super::requested_thread_id;
    use axum::http::StatusCode;
    use phoenix_core::ThreadId;
    use serde_json::json;

    #[test]
    fn threadless_stream_refuses_thread_ids_that_cannot_exist() {
        for bogus in [
            json!("not-a-thread"),
            json!("thread_whatever"),
            json!(""),
            json!(7),
            json!({"id": "thr_00000000-0000-0000-0000-000000000000"}),
        ] {
            let response = requested_thread_id(&json!({"thread_id": bogus.clone()}))
                .expect_err("a thread id that cannot exist must be refused");
            assert_eq!(
                response.status(),
                StatusCode::BAD_REQUEST,
                "thread_id {bogus} must be refused before a request row is persisted"
            );
        }
    }

    #[test]
    fn threadless_stream_accepts_real_thread_ids_and_mints_when_absent() {
        let supplied = ThreadId::new();
        let resolved = requested_thread_id(&json!({"thread_id": supplied.to_string()}))
            .expect("a real thread id is accepted");
        assert_eq!(resolved, supplied);
        for absent in [json!({}), json!({"thread_id": null})] {
            let minted = requested_thread_id(&absent).expect("an absent id mints a fresh one");
            assert_eq!(
                minted
                    .to_string()
                    .parse::<ThreadId>()
                    .expect("the minted id is a ThreadId"),
                minted,
                "a minted id must itself be a valid thread id"
            );
        }
    }
}
