//! Channel operations: providers, runtime configuration, connect and restart.
//!
//! Phoenix serves `/api/channels` (health), bindings, messages, send and the signed
//! webhook. The frontend additionally configures a channel provider at runtime, asks
//! which providers exist, disconnects one, and restarts one.
//!
//! What is durable here: owner-scoped runtime configuration (`channel_runtime`), with
//! Telegram/Discord/Slack secret fields encrypted before entering SurrealDB, plus
//! connect/restart intents (`channel_action`). This does **not** activate an adapter or
//! create a provider account binding. Phoenix's `ChannelManager` is currently built at
//! process start and no per-user adapter supervisor consumes these records. The API keeps
//! saved-credential status separate from live adapter health.
//!
//! AES-256-GCM encryption requires `PHOENIX_CREDENTIAL_KEY`, a base64-encoded 32-byte key
//! held outside the database. Legacy `credential_ref` writes remain accepted for older
//! clients; new frontend writes use `{ values }` and never receive plaintext on reads.

use std::collections::BTreeMap;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::Engine as _;
use serde_json::{json, Value};

use phoenix_identity::Principal;

use super::{
    bad, conflict, created, journal, ledger_for, map_error, mutate_with_state, new_id, not_found, ok,
    record_json,
};
use crate::AppState;

const RUNTIME: &str = "channel_runtime";
const ACTION: &str = "channel_action";

/// Providers with Phoenix adapters or an existing first-party channel route.
/// Alpha-only providers stay out of this catalog until Phoenix has a real adapter.
const PROVIDERS: [(&str, &str); 5] = [
    ("telegram", "Telegram Bot API"),
    ("discord", "Discord bot gateway"),
    ("slack", "Slack Events API"),
    ("webhook", "Signed inbound webhook"),
    ("email", "SMTP/IMAP transport"),
];

const MASKED_SECRET: &str = "********";

fn provider_fields(provider: &str) -> &'static [(&'static str, &'static str, bool, bool)] {
    // (name, label, secret, required)
    match provider {
        "telegram" => &[("bot_token", "Bot token", true, true), ("bot_username", "Bot username", false, false)],
        "discord" => &[("bot_token", "Bot token", true, true)],
        "slack" => &[("bot_token", "Bot token", true, true), ("app_token", "App token", true, true)],
        _ => &[],
    }
}

/// Encrypt a provider secret with AES-256-GCM. The key is deliberately external to
/// SurrealDB so a database backup alone cannot reveal credentials. Operators must set
/// PHOENIX_CREDENTIAL_KEY to base64-encoded 32-byte key material and back it up separately.
pub(crate) fn encrypt_channel_secret(secret: &str, owner_id: &str, provider: &str, field: &str) -> Result<Value, String> {
    let key = std::env::var("PHOENIX_CREDENTIAL_KEY")
        .map_err(|_| "PHOENIX_CREDENTIAL_KEY is required to save channel credentials".to_owned())?;
    let key = base64::engine::general_purpose::STANDARD
        .decode(key.trim())
        .map_err(|_| "PHOENIX_CREDENTIAL_KEY must be base64-encoded 32-byte key material".to_owned())?;
    let key: [u8; 32] = key
        .try_into()
        .map_err(|_| "PHOENIX_CREDENTIAL_KEY must decode to exactly 32 bytes".to_owned())?;
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|_| "could not initialize the credential encryption key".to_owned())?;
    let nonce = *uuid::Uuid::new_v4().as_bytes();
    let aad = format!("phoenix-channel-credential:v1:{owner_id}:{provider}:{field}");
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce[..12]),
            Payload { msg: secret.as_bytes(), aad: aad.as_bytes() },
        )
        .map_err(|_| "channel credential encryption failed".to_owned())?;
    Ok(json!({
        "algorithm": "aes-256-gcm",
        "aad_version": 1,
        "nonce": base64::engine::general_purpose::STANDARD.encode(&nonce[..12]),
        "ciphertext": base64::engine::general_purpose::STANDARD.encode(ciphertext),
    }))
}

/// Decrypt one stored channel secret for the matching owner/provider/field context.
///
/// This is intentionally not used by the HTTP read routes. It is the runtime-side
/// primitive for a future owner-scoped adapter supervisor; authentication failure or
/// mismatched AAD fails closed instead of returning a possibly substituted credential.
pub(crate) fn decrypt_channel_secret(
    envelope: &Value,
    owner_id: &str,
    provider: &str,
    field: &str,
) -> Result<String, String> {
    if envelope.get("algorithm").and_then(Value::as_str) != Some("aes-256-gcm")
        || envelope.get("aad_version").and_then(Value::as_u64) != Some(1)
    {
        return Err("unsupported encrypted channel credential envelope".to_owned());
    }
    let key = std::env::var("PHOENIX_CREDENTIAL_KEY")
        .map_err(|_| "PHOENIX_CREDENTIAL_KEY is required to use channel credentials".to_owned())?;
    let key = base64::engine::general_purpose::STANDARD
        .decode(key.trim())
        .map_err(|_| "PHOENIX_CREDENTIAL_KEY must be base64-encoded 32-byte key material".to_owned())?;
    let key: [u8; 32] = key
        .try_into()
        .map_err(|_| "PHOENIX_CREDENTIAL_KEY must decode to exactly 32 bytes".to_owned())?;
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|_| "could not initialize the credential encryption key".to_owned())?;
    let nonce = envelope
        .get("nonce")
        .and_then(Value::as_str)
        .ok_or_else(|| "encrypted channel credential is missing its nonce".to_owned())?;
    let nonce = base64::engine::general_purpose::STANDARD
        .decode(nonce)
        .map_err(|_| "encrypted channel credential has an invalid nonce".to_owned())?;
    let nonce: [u8; 12] = nonce
        .try_into()
        .map_err(|_| "encrypted channel credential nonce has an invalid length".to_owned())?;
    let ciphertext = envelope
        .get("ciphertext")
        .and_then(Value::as_str)
        .ok_or_else(|| "encrypted channel credential is missing its ciphertext".to_owned())?;
    let ciphertext = base64::engine::general_purpose::STANDARD
        .decode(ciphertext)
        .map_err(|_| "encrypted channel credential has invalid ciphertext encoding".to_owned())?;
    let aad = format!("phoenix-channel-credential:v1:{owner_id}:{provider}:{field}");
    let plaintext = cipher
        .decrypt(
            Nonce::from_slice(&nonce),
            Payload { msg: &ciphertext, aad: aad.as_bytes() },
        )
        .map_err(|_| "channel credential authentication failed".to_owned())?;
    String::from_utf8(plaintext)
        .map_err(|_| "decrypted channel credential is not valid UTF-8".to_owned())
}

fn credential_encryption_unavailable(message: impl AsRef<str>) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "error": message.as_ref(),
            "requirement": "PHOENIX_CREDENTIAL_KEY",
            "category": "credential_encryption_unavailable",
        })),
    )
        .into_response()
}

fn masked_provider_values(provider: &str, record: Option<&phoenix_storage::capability_ledger::LedgerRecord>) -> Value {
    let mut values = serde_json::Map::new();
    let body = record.map(|row| &row.body);
    for (name, _, secret, _) in provider_fields(provider) {
        if *secret {
            if body.and_then(|body| body.get("encrypted_values")).and_then(|values| values.get(*name)).is_some() {
                values.insert((*name).to_owned(), json!(MASKED_SECRET));
            }
        } else if let Some(value) = body
            .and_then(|body| body.get("settings"))
            .and_then(|settings| settings.get(*name))
            .and_then(Value::as_str)
        {
            values.insert((*name).to_owned(), json!(value));
        }
    }
    Value::Object(values)
}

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
                "`{field}` must not be sent at the top level; use the supported provider field under `values` so Phoenix can encrypt it before storage"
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
            let record = configured.iter().find(|record| record.record_id == *id);
            let state_configured = record.is_some_and(|record| record.state == "configured");
            let fields = provider_fields(id);
            let required_ready = fields
                .iter()
                .filter(|(_, _, _, required)| *required)
                .all(|(name, _, secret, _)| {
                    record.is_some_and(|record| {
                        if *secret {
                            record.body.get("encrypted_values").and_then(|values| values.get(*name)).is_some()
                        } else {
                            record.body.get("settings").and_then(|settings| settings.get(*name)).and_then(Value::as_str).is_some_and(|value| !value.trim().is_empty())
                        }
                    })
                });
            let credential_fields: Vec<Value> = fields
                .iter()
                .map(|(name, label, secret, required)| json!({
                    "name": name,
                    "label": label,
                    "type": if *secret { "password" } else { "text" },
                    "required": required,
                }))
                .collect();
            json!({
                "id": id,
                "name": detail,
                "description": detail,
                "configured": state_configured && required_ready,
                "credential_fields": credential_fields,
                "credential_values": masked_provider_values(id, record),
                "live": live.iter().any(|channel| channel == id),
            })
        })
        .collect();
    ok(json!({
        "enabled": true,
        "providers": providers,
        "count": providers.len(),
        "live": live,
        "note": "configured means required credentials are stored; live means a Phoenix adapter is currently registered and healthy. Saving credentials does not connect an account.",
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
    if let Some(values) = body.get("values").and_then(Value::as_object) {
        let fields = provider_fields(&channel);
        if fields.is_empty() {
            return bad(format!("Phoenix does not have a credential configuration for `{channel}`"));
        }
        if values.values().any(|value| !value.is_string()) {
            return bad("every configured channel credential value must be a string");
        }
        if let Some(unknown) = values.keys().find(|key| !fields.iter().any(|(name, _, _, _)| *name == key.as_str())) {
            return bad(format!("`{unknown}` is not a configurable field for `{channel}`"));
        }
        let existing = match ledger.get(RUNTIME, &channel).await {
            Ok(existing) => existing,
            Err(error) => return map_error(error),
        };
        let mut encrypted_values = existing
            .as_ref()
            .and_then(|record| record.body.get("encrypted_values"))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut settings = existing
            .as_ref()
            .and_then(|record| record.body.get("settings"))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();

        for (name, _, secret, required) in fields {
            let submitted = values.get(*name).and_then(Value::as_str);
            if *secret {
                match submitted {
                    Some(MASKED_SECRET) => {
                        if !encrypted_values.contains_key(*name) && *required {
                            return bad(format!("`{name}` cannot be reused because no saved credential exists"));
                        }
                    }
                    Some(value) if !value.trim().is_empty() => match encrypt_channel_secret(value, &super::owner(&principal), &channel, name) {
                        Ok(ciphertext) => {
                            encrypted_values.insert((*name).to_owned(), ciphertext);
                        }
                        Err(error) => return credential_encryption_unavailable(error),
                    },
                    Some(_) if *required => return bad(format!("`{name}` is required for `{channel}`; remove the complete provider configuration to clear it")),
                    Some(_) => {
                        encrypted_values.remove(*name);
                    }
                    _ if *required && !encrypted_values.contains_key(*name) => {
                        return bad(format!("`{name}` is required for `{channel}`"));
                    }
                    _ => {}
                }
            } else if let Some(value) = submitted {
                if !value.trim().is_empty() {
                    settings.insert((*name).to_owned(), json!(value.trim()));
                } else if *required {
                    return bad(format!("`{name}` is required for `{channel}`"));
                } else {
                    settings.remove(*name);
                }
            } else if *required && !settings.contains_key(*name) {
                return bad(format!("`{name}` is required for `{channel}`"));
            }
        }

        let record = json!({
            "channel": channel,
            "encrypted_values": Value::Object(encrypted_values.clone()),
            "settings": Value::Object(settings.clone()),
            "credential_ref": existing.as_ref().and_then(|record| record.body.get("credential_ref")).cloned().unwrap_or(Value::Null),
            "updated_at": crate::routes::iso_now(),
            "credential_storage": "aes-256-gcm",
        });
        match upsert_runtime(&ledger, &channel, record, "configured").await {
            Ok(()) => {
                let _ = journal(&ledger, RUNTIME, &channel, "runtime_config_set", json!({"credential_values_encrypted": true})).await;
                let required_configured = fields
                    .iter()
                    .filter(|(_, _, _, required)| *required)
                    .all(|(name, _, secret, _)| {
                        if *secret {
                            encrypted_values.contains_key(*name)
                        } else {
                            settings.get(*name).and_then(Value::as_str).is_some_and(|value| !value.trim().is_empty())
                        }
                    });
                created(json!({
                    "provider": channel,
                    "configured": required_configured,
                    "connected": false,
                    "applies_on_restart": true,
                    "detail": "credentials are encrypted and stored in the owner-scoped SurrealDB ledger; saving them does not connect the provider or start an adapter",
                }))
            }
            Err(response) => response,
        }
    } else if body.get("values").is_some() {
        return bad("`values` must be an object containing provider credential fields");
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
