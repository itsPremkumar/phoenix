//! Channel operations: providers, runtime configuration, connect and restart.
//!
//! Phoenix serves `/api/channels` (health), bindings, messages, send and the signed
//! webhook. The frontend additionally configures a channel provider at runtime, asks
//! which providers exist, disconnects one, and restarts one.
//!
//! What is durable here: the per-provider runtime configuration (`channel_runtime`) and
//! the connect/restart requests (`channel_action`). What is **not** claimed: that a live
//! adapter reconnects. Phoenix's `ChannelManager` builds adapters from configuration at
//! start, so a runtime-config change is marked `applies_on_restart: true` and a restart
//! request is recorded for the supervisor. The response never says "connected" when all
//! that happened is a recorded intent.
//!
//! Secrets are refused at the boundary: a channel config carries `credential_ref`, never
//! a token, and the webhook secret stays in the environment.

use std::collections::BTreeMap;

use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_identity::Principal;

use super::{
    bad, conflict, created, journal, ledger_for, map_error, mutate_with_state, new_id, not_found, ok,
    record_json,
};
use crate::AppState;

const RUNTIME: &str = "channel_runtime";
const ACTION: &str = "channel_action";

/// Provider kinds Phoenix can build an adapter for.
const PROVIDERS: [(&str, &str); 5] = [
    ("telegram", "Telegram Bot API"),
    ("discord", "Discord bot gateway"),
    ("slack", "Slack Events API"),
    ("webhook", "Signed inbound webhook"),
    ("email", "SMTP/IMAP transport"),
];

/// The channel routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/channels/providers", get(list_providers))
        .route(
            "/api/channels/{channel}/runtime-config",
            post(set_runtime_config).delete(clear_runtime_config),
        )
        .route("/api/channels/{channel}/connect", post(connect_channel))
        .route("/api/channels/{channel}/restart", post(restart_channel))
        .route(
            "/api/channels/connections/{connection_id}",
            delete(disconnect_channel),
        )
}

fn reject_secrets(body: &Value) -> Result<(), Response> {
    for field in ["token", "bot_token", "api_key", "secret", "password", "app_secret"] {
        if body.get(field).is_some() {
            return Err(bad(format!(
                "`{field}` must not be sent; use `credential_ref` and keep the secret in the environment or the vault"
            )));
        }
    }
    Ok(())
}

async fn list_providers(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let configured = match ledger.list(RUNTIME, None, 200).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let live: Vec<String> = {
        let manager = state.channels.read().await;
        manager.health().await.into_iter().map(|(id, _)| id).collect()
    };
    let providers: Vec<Value> = PROVIDERS
        .iter()
        .map(|(id, detail)| {
            let config = configured
                .iter()
                .find(|record| record.record_id == *id)
                .map(|record| {
                    json!({
                        "state": record.state,
                        "credential_ref": record.body.get("credential_ref").cloned().unwrap_or(Value::Null),
                        "updated_at": record.updated_at,
                    })
                });
            json!({
                "provider": id,
                "detail": detail,
                "configured": config,
                "live": live.iter().any(|channel| channel == id),
            })
        })
        .collect();
    ok(json!({
        "providers": providers,
        "count": providers.len(),
        "live": live,
        "note": "runtime configuration applies at the next start; a live entry means the manager currently holds an adapter",
    }))
}

async fn upsert_runtime(
    ledger: &std::sync::Arc<dyn phoenix_storage::capability_ledger::CapabilityLedger>,
    channel: &str,
    record: Value,
    state: &str,
) -> Result<(), Response> {
    let existing = ledger.get(RUNTIME, channel).await.map_err(map_error)?;
    let version = existing.as_ref().map(|record| record.version);
    ledger
        .put(RUNTIME, channel, state, record, version)
        .await
        .map_err(map_error)?;
    Ok(())
}

async fn set_runtime_config(
    State(state): State<AppState>,
    principal: Principal,
    Path(channel): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = reject_secrets(&body) {
        return response;
    }
    let credential_ref = match body.get("credential_ref").and_then(Value::as_str) {
        Some(reference) if !reference.trim().is_empty() => reference.to_owned(),
        _ => return bad("`credential_ref` is required; raw secrets are refused"),
    };
    let record = json!({
        "channel": channel,
        "credential_ref": credential_ref,
        "settings": body.get("settings").cloned().unwrap_or_else(|| json!({})),
        "updated_at": crate::routes::iso_now(),
    });
    match upsert_runtime(&ledger, &channel, record, "configured").await {
        Ok(()) => {
            let _ = journal(&ledger, RUNTIME, &channel, "runtime_config_set", json!({})).await;
            match ledger.get(RUNTIME, &channel).await {
                Ok(Some(record)) => created(json!({
                    "channel": channel,
                    "config": record_json(&record),
                    "applies_on_restart": true,
                })),
                Ok(None) => created(json!({"channel": channel})),
                Err(error) => map_error(error),
            }
        }
        Err(response) => response,
    }
}

async fn clear_runtime_config(
    State(state): State<AppState>,
    principal: Principal,
    Path(channel): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.delete(RUNTIME, &channel).await {
        Ok(true) => {
            let _ = journal(&ledger, RUNTIME, &channel, "runtime_config_cleared", json!({})).await;
            ok(json!({"channel": channel, "cleared": true, "applies_on_restart": true}))
        }
        Ok(false) => not_found(format!("runtime configuration for `{channel}`")),
        Err(error) => map_error(error),
    }
}

async fn record_action(
    state: AppState,
    principal: Principal,
    channel: String,
    kind: &'static str,
    body: Value,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let config = match ledger.get(RUNTIME, &channel).await {
        Ok(config) => config,
        Err(error) => return map_error(error),
    };
    if config.is_none() && kind == "connect" {
        return conflict(format!(
            "`{channel}` has no runtime configuration; set /api/channels/{channel}/runtime-config first"
        ));
    }
    let id = new_id("chanact");
    let record = json!({
        "channel": channel,
        "kind": kind,
        "state_only": true,
        "detail": "the request is recorded for the supervisor; the live adapter is rebuilt at the next start",
        "payload": body,
        "at": crate::routes::iso_now(),
    });
    match ledger.put(ACTION, &id, "requested", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, ACTION, &id, "channel_action",
                json!({"channel": channel, "kind": kind})).await;
            (
                axum::http::StatusCode::ACCEPTED,
                Json(json!({
                    "request_id": id,
                    "channel": channel,
                    "kind": kind,
                    "state_only": true,
                    "applies_on_restart": true,
                    "record": record_json(&record),
                })),
            )
                .into_response()
        }
        Err(error) => map_error(error),
    }
}

async fn connect_channel(
    State(state): State<AppState>,
    principal: Principal,
    Path(channel): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    record_action(state, principal, channel, "connect", body).await
}

async fn restart_channel(
    State(state): State<AppState>,
    principal: Principal,
    Path(channel): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    record_action(state, principal, channel, "restart", body).await
}

async fn disconnect_channel(
    State(state): State<AppState>,
    principal: Principal,
    Path(connection_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let channel = connection_id
        .split(':')
        .next()
        .unwrap_or(connection_id.as_str())
        .to_owned();
    let mut notes = BTreeMap::new();
    let record = match ledger.get(RUNTIME, &channel).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            return not_found(format!("runtime configuration for connection `{connection_id}`"))
        }
        Err(error) => return map_error(error),
    };
    notes.insert("channel".to_owned(), json!(channel));
    match mutate_with_state(&ledger, RUNTIME, &channel, Some("disabled"), |current| {
        current["disabled_at"] = json!(crate::routes::iso_now());
        current["disabled_reason"] = json!(format!("connection {connection_id} removed"));
        Ok(())
    })
    .await
    {
        Ok(_) => {
            let _ = journal(&ledger, RUNTIME, &channel, "connection_removed",
                json!({"connection_id": connection_id})).await;
            ok(json!({
                "connection_id": connection_id,
                "channel": channel,
                "disabled": true,
                "previous_state": record.state,
                "applies_on_restart": true,
                "detail": "the runtime configuration is disabled; the adapter is not rebuilt until the next start",
            }))
        }
        Err(response) => response,
    }
}
