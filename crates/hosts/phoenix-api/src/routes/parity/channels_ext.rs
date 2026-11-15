//! Channel operations: providers, runtime configuration, connect and restart.
//!
//! Phoenix serves `/api/channels` (health), bindings, messages, send and the signed
//! webhook. The frontend additionally configures a channel provider at runtime, asks
//! which providers exist, disconnects one, and restarts one.
//!
//! Alpha's full IM provider table lives here now — Telegram, Slack, Discord,
//! Feishu, DingTalk, WeChat, WeCom and Buzz, with each provider's credential
//! fields and auth mode. `POST /{provider}/connect` mints a binding code with
//! Alpha's 600-second TTL and five-pending-codes cap; `POST
//! /{provider}/redeem` is the adapter-side seam that redeems a code into a
//! durable `channel_connection` record; `POST /{provider}/activate` builds and
//! registers the live adapter from the stored credentials without a restart.
//! Feishu, DingTalk (custom-robot webhook) and WeCom have real outbound
//! delivery through `phoenix_channels::relay`; WeChat and Buzz register and
//! report health but refuse delivery until a transport exists, and say so.
//!
//! What is durable here: owner-scoped runtime configuration (`channel_runtime`),
//! binding states (`channel_binding_state`), connections (`channel_connection`),
//! and connect/restart intents (`channel_action`), with secret fields encrypted
//! before entering SurrealDB.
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
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_security::identity::Principal;

use super::{
    bad, conflict, created, journal, ledger_for, map_error, mutate_with_state, new_id, not_found,
    ok, record_json, unprocessable,
};
use crate::AppState;

const RUNTIME: &str = "channel_runtime";
const ACTION: &str = "channel_action";
/// The pending binding codes a `connect` mints, and the connections a code
/// redeems into.
const BINDING_STATE: &str = "channel_binding_state";
const CONNECTION: &str = "channel_connection";

/// Alpha's provider table, carried over verbatim: display names and the auth
/// mode each provider binds with. `telegram` deep-links; every other IM
/// provider binds through a code the user sends to the bot.
const PROVIDERS: [(&str, &str, &str); 8] = [
    ("telegram", "Telegram", "deep_link"),
    ("slack", "Slack", "binding_code"),
    ("discord", "Discord", "binding_code"),
    ("feishu", "Feishu", "binding_code"),
    ("dingtalk", "DingTalk", "binding_code"),
    ("wechat", "WeChat", "binding_code"),
    ("wecom", "WeCom", "binding_code"),
    ("buzz", "Buzz", "binding_code"),
];

/// Phoenix's additional first-party channels. They are catalogued for the
/// existing frontend surface but have no Alpha credential forms.
const PHOENIX_ONLY_PROVIDERS: [(&str, &str); 2] = [
    ("webhook", "Signed inbound webhook"),
    ("email", "SMTP/IMAP transport"),
];

/// Alpha's binding-code TTL and per-provider pending cap.
const BINDING_TTL_SECONDS: i64 = 600;
const MAX_PENDING_CODES_PER_PROVIDER: usize = 5;

const MASKED_SECRET: &str = "********";

fn provider_fields(provider: &str) -> &'static [(&'static str, &'static str, bool, bool)] {
    // (name, label, secret, required) — Alpha's `_CREDENTIAL_FIELDS` table.
    match provider {
        "telegram" => &[
            ("bot_token", "Bot token", true, true),
            ("bot_username", "Bot username", false, false),
        ],
        "slack" => &[
            ("bot_token", "Bot token", true, true),
            ("app_token", "App token", true, true),
        ],
        "discord" => &[("bot_token", "Bot token", true, true)],
        "feishu" => &[
            ("app_id", "App ID", false, true),
            ("app_secret", "App secret", true, true),
        ],
        "dingtalk" => &[
            ("client_id", "Client ID", false, true),
            ("client_secret", "Client secret", true, true),
        ],
        "wechat" => &[("bot_token", "Bot token", true, true)],
        "wecom" => &[
            ("bot_id", "Bot ID", false, true),
            ("bot_secret", "Bot secret", true, true),
        ],
        "buzz" => &[
            ("relay_url", "Relay URL", false, true),
            ("private_key", "Private key (hex or nsec)", true, true),
        ],
        _ => &[],
    }
}

fn provider_display(provider: &str) -> &str {
    PROVIDERS
        .iter()
        .map(|(id, display, auth_mode)| (*id, *display, *auth_mode))
        .chain(
            PHOENIX_ONLY_PROVIDERS
                .iter()
                .map(|(id, display)| (*id, *display, "credential")),
        )
        .find(|(id, _, _)| *id == provider)
        .map(|(_, display, _)| display)
        .unwrap_or(provider)
}

fn provider_auth_mode(provider: &str) -> Option<&'static str> {
    PROVIDERS
        .iter()
        .find(|(id, _, _)| *id == provider)
        .map(|(_, _, mode)| *mode)
}

/// Whether a decrypted credential set can drive a live adapter for `provider`.
/// WeChat and Buzz have no Phoenix transport, so configuration alone never
/// makes them connectable.
fn provider_has_transport(provider: &str) -> bool {
    matches!(
        provider,
        "telegram" | "slack" | "discord" | "feishu" | "dingtalk" | "wecom" | "webhook"
    )
}

/// Encrypt a provider secret with AES-256-GCM. The key is deliberately external to
/// SurrealDB so a database backup alone cannot reveal credentials. Operators must set
/// PHOENIX_CREDENTIAL_KEY to base64-encoded 32-byte key material and back it up separately.
pub(crate) fn encrypt_channel_secret(
    secret: &str,
    owner_id: &str,
    provider: &str,
    field: &str,
) -> Result<Value, String> {
    let key = std::env::var("PHOENIX_CREDENTIAL_KEY")
        .map_err(|_| "PHOENIX_CREDENTIAL_KEY is required to save channel credentials".to_owned())?;
    let key = base64::engine::general_purpose::STANDARD
        .decode(key.trim())
        .map_err(|_| {
            "PHOENIX_CREDENTIAL_KEY must be base64-encoded 32-byte key material".to_owned()
        })?;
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
            Payload {
                msg: secret.as_bytes(),
                aad: aad.as_bytes(),
            },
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
        .map_err(|_| {
            "PHOENIX_CREDENTIAL_KEY must be base64-encoded 32-byte key material".to_owned()
        })?;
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
            Payload {
                msg: &ciphertext,
                aad: aad.as_bytes(),
            },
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

fn masked_provider_values(
    provider: &str,
    record: Option<&phoenix_storage_surrealdb::capability_ledger::LedgerRecord>,
) -> Value {
    let mut values = serde_json::Map::new();
    let body = record.map(|row| &row.body);
    for (name, _, secret, _) in provider_fields(provider) {
        if *secret {
            if body
                .and_then(|body| body.get("encrypted_values"))
                .and_then(|values| values.get(*name))
                .is_some()
            {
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
        .route("/api/channels/{channel}/redeem", post(redeem_binding))
        .route("/api/channels/{channel}/activate", post(activate_channel))
        .route("/api/channels/{channel}/restart", post(restart_channel))
        .route(
            "/api/channels/{channel}/bind-bot",
            get(get_channel_bot_binding).post(bind_channel_bot),
        )
        .route("/api/channels/{channel}/sync-commands", post(sync_channel_commands))
        .route("/api/channels/connections", get(list_connections))
        .route(
            "/api/channels/connections/{connection_id}",
            delete(disconnect_channel),
        )
}

fn reject_secrets(body: &Value) -> Result<(), Response> {
    for field in [
        "token",
        "bot_token",
        "api_key",
        "secret",
        "password",
        "app_secret",
    ] {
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
    let connections = match ledger.list(CONNECTION, None, 200).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let live: Vec<String> = {
        let manager = state.channels.read().await;
        manager
            .health()
            .await
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    };
    let providers: Vec<Value> = PROVIDERS
        .iter()
        .map(|(id, display, auth_mode)| (*id, *display, *auth_mode))
        .chain(PHOENIX_ONLY_PROVIDERS.iter().map(|(id, name)| (*id, *name, "credential")))
        .map(|(id, display, auth_mode)| {
            let record = configured.iter().find(|record| record.record_id == *id);
            let enabled = record
                .as_ref()
                .is_some_and(|record| record.state != "disabled");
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
            let configured = enabled && required_ready;
            // Alpha's wording for a provider that cannot be connected yet. A
            // provider with no credential form is never "missing credentials".
            let unavailable_reason = if configured {
                Value::Null
            } else if fields.is_empty() {
                json!(format!(
                    "{display} has no credential form; configure it through its own surface."
                ))
            } else if provider_has_transport(id) {
                json!(format!(
                    "Enter the required {display} credentials to connect this channel."
                ))
            } else {
                json!(format!(
                    "{display} has no Phoenix delivery transport; credentials and health are recorded, delivery is refused."
                ))
            };
            // The newest connection per provider carries the status; a stale
            // connected row is not reported connected when the provider itself
            // is not configured.
            let connection = connections
                .iter()
                .filter(|row| row.body.get("provider").and_then(Value::as_str) == Some(id))
                .max_by(|left, right| left.created_at.cmp(&right.created_at));
            let connection_status = match connection {
                Some(row) if configured || row.state != "connected" => row.state.clone(),
                Some(_) => "not_connected".to_string(),
                None => "not_connected".to_string(),
            };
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
                // Alpha's provider row.
                "provider": id,
                "display_name": display,
                "enabled": enabled,
                "configured": configured,
                "connectable": configured && provider_has_transport(id),
                "unavailable_reason": unavailable_reason,
                "auth_mode": auth_mode,
                "connection_status": connection_status,
                "credential_fields": credential_fields,
                "credential_values": masked_provider_values(id, record),
                // Phoenix's additive fields, preserved for the existing frontend.
                "id": id,
                "name": display,
                "description": display,
                "live": live.iter().any(|channel| channel == id),
            })
        })
        .collect();
    ok(json!({
        "enabled": true,
        "providers": providers,
        "count": providers.len(),
        "live": live,
        "note": "configured means required credentials are stored; connectable means Phoenix can admit the binding; connection_status follows the newest redeemed connection; live means an adapter is currently registered. Saving credentials does not connect an account.",
    }))
}

async fn upsert_runtime(
    ledger: &std::sync::Arc<dyn phoenix_storage_surrealdb::capability_ledger::CapabilityLedger>,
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
            return bad(format!(
                "Phoenix does not have a credential configuration for `{channel}`"
            ));
        }
        if values.values().any(|value| !value.is_string()) {
            return bad("every configured channel credential value must be a string");
        }
        if let Some(unknown) = values
            .keys()
            .find(|key| !fields.iter().any(|(name, _, _, _)| *name == key.as_str()))
        {
            return bad(format!(
                "`{unknown}` is not a configurable field for `{channel}`"
            ));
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
                let _ = journal(
                    &ledger,
                    RUNTIME,
                    &channel,
                    "runtime_config_set",
                    json!({"credential_values_encrypted": true}),
                )
                .await;
                let required_configured = fields
                    .iter()
                    .filter(|(_, _, _, required)| *required)
                    .all(|(name, _, secret, _)| {
                        if *secret {
                            encrypted_values.contains_key(*name)
                        } else {
                            settings
                                .get(*name)
                                .and_then(Value::as_str)
                                .is_some_and(|value| !value.trim().is_empty())
                        }
                    });
                return created(json!({
                    "provider": channel,
                    "configured": required_configured,
                    "connected": false,
                    "applies_on_restart": true,
                    "detail": "credentials are encrypted and stored in the owner-scoped SurrealDB ledger; saving them does not connect the provider or start an adapter",
                }));
            }
            Err(response) => return response,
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
            let _ = journal(
                &ledger,
                RUNTIME,
                &channel,
                "runtime_config_cleared",
                json!({}),
            )
            .await;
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
            let _ = journal(
                &ledger,
                ACTION,
                &id,
                "channel_action",
                json!({"channel": channel, "kind": kind}),
            )
            .await;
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
    // Only Alpha's IM providers bind through a code; Phoenix's first-party
    // channels keep the state-only intent record they always had.
    if provider_auth_mode(&channel).is_none() {
        return record_action(state, principal, channel, "connect", body).await;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let owner = super::owner(&principal);
    let config = match ledger.get(RUNTIME, &channel).await {
        Ok(config) => config,
        Err(error) => return map_error(error),
    };
    let Some(config) = config.filter(|record| record.state != "disabled") else {
        return conflict(format!(
            "`{channel}` has no runtime configuration; set /api/channels/{channel}/runtime-config first"
        ));
    };
    // A provider that is not configured cannot be connected, matching Alpha's
    // enabled+configured gate before a code is minted.
    let fields = provider_fields(&channel);
    let required_ready =
        fields
            .iter()
            .filter(|(_, _, _, required)| *required)
            .all(|(name, _, secret, _)| {
                if *secret {
                    config
                        .body
                        .get("encrypted_values")
                        .and_then(|values| values.get(*name))
                        .is_some()
                } else {
                    config
                        .body
                        .get("settings")
                        .and_then(|settings| settings.get(*name))
                        .and_then(Value::as_str)
                        .is_some_and(|value| !value.trim().is_empty())
                }
            });
    if !required_ready {
        let display = provider_display(&channel);
        return conflict(format!(
            "Enter the required {display} credentials to connect this channel."
        ));
    }

    // Alpha caps pending codes per owner+provider with an atomic
    // delete-expired + count + insert, so concurrent connects cannot all slip
    // past the cap. Phoenix's ledger list is not atomic, but the cap check
    // counts only unexpired, unconsumed states and the mint below is a single
    // put, so the worst race leaves one extra short-lived code.
    let states = match ledger.list(BINDING_STATE, None, 200).await {
        Ok(states) => states,
        Err(error) => return map_error(error),
    };
    let now = chrono::Utc::now().timestamp();
    let pending = states
        .iter()
        .filter(|row| {
            row.body.get("provider").and_then(Value::as_str) == Some(channel.as_str())
                && row.body.get("owner").and_then(Value::as_str) == Some(owner.as_str())
                && row.body.get("consumed").and_then(Value::as_bool) != Some(true)
                && row
                    .body
                    .get("expires_at")
                    .and_then(Value::as_i64)
                    .is_some_and(|expires| expires > now)
        })
        .count();
    if pending >= MAX_PENDING_CODES_PER_PROVIDER {
        return crate::api_error(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many pending channel connection codes. Wait for existing codes to expire or use one of them.",
        );
    }

    // Alpha mints `secrets.token_urlsafe(16)`: 128 random bits over the
    // base64url alphabet. `Uuid::new_v4()` is the same 128 uniformly random
    // bits (the v4 layout is random except the version/variant nibbles).
    use base64::Engine as _;
    let code =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(uuid::Uuid::new_v4().as_bytes());
    let expires_at = now + BINDING_TTL_SECONDS;
    let state_id = new_id("chanstate");
    let state_record = json!({
        "provider": channel,
        "owner": owner,
        "code": code,
        "consumed": false,
        "created_at": now,
        "expires_at": expires_at,
    });
    if let Err(error) = ledger
        .put(BINDING_STATE, &state_id, "pending", state_record, Some(0))
        .await
    {
        return map_error(error);
    }
    let _ = journal(
        &ledger,
        BINDING_STATE,
        &state_id,
        "binding_code_minted",
        json!({
            "provider": channel,
        }),
    )
    .await;

    // Telegram is the one deep-link provider: the URL carries the bot username
    // the runtime config stores.
    let mode = provider_auth_mode(&channel).unwrap_or("binding_code");
    let url = if channel == "telegram" {
        config
            .body
            .get("settings")
            .and_then(|settings| settings.get("bot_username"))
            .and_then(Value::as_str)
            .filter(|username| !username.trim().is_empty())
            .map(|username| format!("https://t.me/{username}?start={code}"))
    } else {
        None
    };
    let display = provider_display(&channel);
    let instruction = if channel == "telegram" {
        format!("Send /start {code} to the Phoenix Telegram bot.")
    } else {
        format!("Send /connect {code} to the Phoenix {display} bot.")
    };
    created(json!({
        "provider": channel,
        "mode": mode,
        "url": url,
        "code": code,
        "instruction": instruction,
        "expires_in": BINDING_TTL_SECONDS,
        "note": "the code is redeemed by the adapter's /connect handler; Phoenix exposes POST /api/channels/{provider}/redeem as that seam",
    }))
}

/// The body of `POST /api/channels/{provider}/redeem` — the adapter-side
/// completion of a binding code.
#[derive(Debug, Deserialize)]
struct RedeemBindingBody {
    code: String,
    #[serde(default)]
    external_account_id: Option<String>,
    #[serde(default)]
    external_account_name: Option<String>,
    #[serde(default)]
    workspace_id: Option<String>,
    #[serde(default)]
    workspace_name: Option<String>,
    #[serde(default)]
    scopes: Vec<String>,
}

/// Redeem a binding code into a durable channel connection. This is the seam
/// Alpha's bot adapters call internally when a user sends `/connect <code>` to
/// the bot; Phoenix exposes it so the runtime — and only a caller that already
/// holds the minted code — can complete the binding.
async fn redeem_binding(
    State(state): State<AppState>,
    principal: Principal,
    Path(channel): Path<String>,
    Json(body): Json<RedeemBindingBody>,
) -> Response {
    if provider_auth_mode(&channel).is_none() {
        return bad(format!("`{channel}` does not bind through codes"));
    }
    let code = body.code.trim().to_owned();
    if code.is_empty() || code.len() > 128 || code.chars().any(char::is_control) {
        return unprocessable("code must be 1-128 bytes without control characters");
    }
    let external_account_id = body
        .external_account_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let Some(external_account_id) = external_account_id else {
        return unprocessable("external_account_id is required to bind an account");
    };
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let owner = super::owner(&principal);
    let now = chrono::Utc::now().timestamp();
    let states = match ledger.list(BINDING_STATE, None, 200).await {
        Ok(states) => states,
        Err(error) => return map_error(error),
    };
    let Some(pending) = states.into_iter().find(|row| {
        row.body.get("code").and_then(Value::as_str) == Some(code.as_str())
            && row.body.get("provider").and_then(Value::as_str) == Some(channel.as_str())
            && row.body.get("consumed").and_then(Value::as_bool) != Some(true)
    }) else {
        return not_found("a pending binding code matching this request");
    };
    if pending
        .body
        .get("expires_at")
        .and_then(Value::as_i64)
        .is_none_or(|expires| expires <= now)
    {
        return conflict("this binding code has expired; connect again for a new one");
    }
    if pending.body.get("owner").and_then(Value::as_str) != Some(owner.as_str()) {
        // A code belongs to the account that minted it; redeeming across
        // owners would let one account bind another's bot silently.
        return crate::api_error(
            StatusCode::FORBIDDEN,
            "this binding code belongs to a different account",
        );
    }
    let connection_id = new_id("chanconn");
    let connection = json!({
        "connection_id": connection_id,
        "provider": channel,
        "owner": owner,
        "status": "connected",
        "external_account_id": external_account_id,
        "external_account_name": body.external_account_name.clone().filter(|value| !value.trim().is_empty()),
        "workspace_id": body.workspace_id.clone().filter(|value| !value.trim().is_empty()),
        "workspace_name": body.workspace_name.clone().filter(|value| !value.trim().is_empty()),
        "scopes": body.scopes,
        "metadata": {"redeemed_code": code},
        "created_at": now,
        "updated_at": now,
    });
    match ledger
        .put_and_append_event(
            CONNECTION,
            &connection_id,
            "connected",
            connection,
            Some(0),
            "channel_connection_opened",
            json!({"provider": channel, "external_account_id": external_account_id}),
        )
        .await
    {
        Ok((record, _)) => {
            // Consume the code so it cannot bind a second account.
            let mut consumed = pending.body.clone();
            consumed["consumed"] = json!(true);
            consumed["consumed_by"] = json!(connection_id);
            consumed["consumed_at"] = json!(now);
            let _ = ledger
                .put(
                    BINDING_STATE,
                    &pending.record_id,
                    "consumed",
                    consumed,
                    Some(pending.version),
                )
                .await;
            let _ = journal(
                &ledger,
                CONNECTION,
                &connection_id,
                "channel_connection_opened",
                json!({
                    "provider": channel,
                }),
            )
            .await;
            created(json!({
                "connection": record.body,
                "note": "the binding is durable; a live adapter picks it up on its next reconcile or through /activate",
            }))
        }
        Err(error) => map_error(error),
    }
}

/// The owner's durable channel connections, in Alpha's response shape.
async fn list_connections(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let rows = match ledger.list(CONNECTION, None, 200).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let connections: Vec<Value> = rows
        .iter()
        .map(|row| {
            json!({
                "id": row.body.get("connection_id").cloned().unwrap_or(json!(row.record_id)),
                "provider": row.body.get("provider").cloned().unwrap_or(Value::Null),
                "status": row.state,
                "external_account_id": row.body.get("external_account_id").cloned().unwrap_or(Value::Null),
                "external_account_name": row.body.get("external_account_name").cloned().unwrap_or(Value::Null),
                "workspace_id": row.body.get("workspace_id").cloned().unwrap_or(Value::Null),
                "workspace_name": row.body.get("workspace_name").cloned().unwrap_or(Value::Null),
                "scopes": row.body.get("scopes").cloned().unwrap_or(json!([])),
                "metadata": row.body.get("metadata").cloned().unwrap_or(json!({})),
            })
        })
        .collect();
    ok(json!({"connections": connections, "count": connections.len()}))
}

/// `POST /api/channels/{channel}/activate` — build and register the live
/// adapter from the owner's stored runtime configuration, without a restart.
///
/// This is the owner-scoped adapter supervisor arriving: the credential
/// decryption primitive finally gains its runtime consumer. The adapter is
/// built only when every required credential decrypts for this exact
/// owner/provider/field context; anything else fails closed.
async fn activate_channel(
    State(state): State<AppState>,
    principal: Principal,
    Path(channel): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let owner = super::owner(&principal);
    let record = match ledger.get(RUNTIME, &channel).await {
        Ok(Some(record)) => record,
        Ok(None) => return not_found(format!("runtime configuration for `{channel}`")),
        Err(error) => return map_error(error),
    };
    if record.state == "disabled" {
        return conflict(format!(
            "`{channel}` runtime configuration is disabled; set it again to activate"
        ));
    }
    let decrypted = |name: &str| -> Result<String, Response> {
        let envelope = record
            .body
            .get("encrypted_values")
            .and_then(|values| values.get(name))
            .cloned()
            .ok_or_else(|| {
                bad(format!(
                    "`{name}` is not stored for `{channel}`; set the runtime configuration first"
                ))
            })?;
        decrypt_channel_secret(&envelope, &owner, &channel, name)
            .map_err(|error| credential_encryption_unavailable(error))
    };
    let setting = |name: &str| -> Option<String> {
        record
            .body
            .get("settings")
            .and_then(|settings| settings.get(name))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    use phoenix_channels::manager::ChannelConfig;
    let adapter: std::sync::Arc<dyn phoenix_channels::manager::ChannelAdapter> =
        match channel.as_str() {
            "feishu" => {
                let app_id = setting("app_id").unwrap_or_default();
                let app_secret = match decrypted("app_secret") {
                    Ok(value) => value,
                    Err(response) => return response,
                };
                std::sync::Arc::new(phoenix_channels::relay::FeishuAdapter::new(
                    app_id, app_secret,
                ))
            }
            "dingtalk" => {
                // Phoenix's DingTalk transport is the custom-robot webhook: the
                // stored client_id carries the robot's access token and the
                // client_secret its optional signing secret. That mapping is a
                // recorded difference from Alpha's enterprise-app credentials.
                let access_token = setting("client_id").unwrap_or_default();
                let secret = decrypted("client_secret").ok();
                std::sync::Arc::new(phoenix_channels::relay::DingTalkAdapter::new(
                    access_token,
                    secret,
                ))
            }
            "wecom" => {
                let key = match decrypted("bot_secret") {
                    Ok(value) => value,
                    Err(response) => return response,
                };
                std::sync::Arc::new(phoenix_channels::relay::WeComAdapter::new(key))
            }
            "wechat" => std::sync::Arc::new(phoenix_channels::relay::WeChatAdapter::new(true)),
            "buzz" => std::sync::Arc::new(phoenix_channels::relay::BuzzAdapter::new(true)),
            "telegram" => {
                let token = match decrypted("bot_token") {
                    Ok(value) => value,
                    Err(response) => return response,
                };
                std::sync::Arc::new(phoenix_channels::telegram::TelegramAdapter::new(token))
            }
            "discord" => {
                let token = match decrypted("bot_token") {
                    Ok(value) => value,
                    Err(response) => return response,
                };
                std::sync::Arc::new(phoenix_channels::discord_slack::DiscordAdapter::new(
                    token,
                    Vec::new(),
                ))
            }
            "slack" => {
                let token = match decrypted("bot_token") {
                    Ok(value) => value,
                    Err(response) => return response,
                };
                std::sync::Arc::new(phoenix_channels::discord_slack::SlackAdapter::new(
                    token,
                    Vec::new(),
                ))
            }
            other => {
                return bad(format!("`{other}` has no activatable adapter"));
            }
        };
    let health = adapter.health().await;
    let mut manager = state.channels.write().await;
    manager.register(
        adapter,
        ChannelConfig {
            enabled: true,
            ..ChannelConfig::default()
        },
    );
    let health_word = health.as_str();
    let _ = journal(
        &ledger,
        RUNTIME,
        &channel,
        "adapter_activated",
        json!({
            "health": health_word,
        }),
    )
    .await;
    ok(json!({
        "channel": channel,
        "live": true,
        "health": health_word,
        "note": "the adapter is registered in this process and delivers immediately; WeChat and Buzz deliver nothing until a transport exists",
    }))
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
    // A redeemed connection record disconnects by its own id first: the
    // binding is revoked, not just disabled.
    if let Ok(Some(connection)) = ledger.get(CONNECTION, &connection_id).await {
        match mutate_with_state(
            &ledger,
            CONNECTION,
            &connection_id,
            Some("disconnected"),
            |current| {
                current["status"] = json!("disconnected");
                current["disconnected_at"] = json!(crate::routes::iso_now());
                Ok(())
            },
        )
        .await
        {
            Ok(_) => {
                let _ = journal(
                    &ledger,
                    CONNECTION,
                    &connection_id,
                    "channel_connection_closed",
                    json!({
                        "provider": connection.body.get("provider"),
                    }),
                )
                .await;
                return ok(json!({
                    "connection_id": connection_id,
                    "provider": connection.body.get("provider"),
                    "status": "disconnected",
                    "detail": "the binding is revoked; the runtime adapter is not rebuilt until its next reconcile or /activate",
                }));
            }
            Err(response) => return response,
        }
    }
    let channel = connection_id
        .split(':')
        .next()
        .unwrap_or(connection_id.as_str())
        .to_owned();
    let mut notes = BTreeMap::new();
    let record = match ledger.get(RUNTIME, &channel).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            return not_found(format!(
                "runtime configuration for connection `{connection_id}`"
            ))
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
            let _ = journal(
                &ledger,
                RUNTIME,
                &channel,
                "connection_removed",
                json!({"connection_id": connection_id}),
            )
            .await;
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

/// The bot a binding names, by id or by name.
///
/// An operator reads a bot's name off its profile and types it; requiring the
/// internal row id made the binding route unusable from the surface it is
/// meant for.
pub(crate) async fn resolve_bot_by_id_or_name(
    state: &AppState,
    bot_id: &str,
) -> Option<phoenix_storage_surrealdb::BotRow> {
    if let Ok(Some(bot)) = state.bots().get_bot(bot_id).await {
        return Some(bot);
    }
    state
        .store
        .list_bots(None, None, 500)
        .await
        .unwrap_or_default()
        .into_iter()
        .find(|bot| bot.name == bot_id)
}

/// The signing secret a channel's webhook adapter uses.
///
/// The secret is operator-provided per channel through the environment:
/// `PHOENIX_WEBHOOK_SECRET_<CHANNEL>` when set, otherwise the shared
/// `PHOENIX_WEBHOOK_SECRET`. The inbound route and the adapter that posts
/// replies must agree on it, so both read it here.
pub(crate) fn channel_webhook_secret(channel: &str) -> Option<String> {
    let key = format!(
        "PHOENIX_WEBHOOK_SECRET_{}",
        channel.to_uppercase().replace('-', "_")
    );
    std::env::var(&key)
        .ok()
        .or_else(|| std::env::var("PHOENIX_WEBHOOK_SECRET").ok())
        .filter(|secret| !secret.trim().is_empty())
}

/// Canonical per-channel bot binding + IM slash-command permission policy.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
pub(crate) struct ChannelBotBinding {
    pub channel: String,
    #[serde(default)]
    pub bot_id: Option<String>,
    #[serde(default)]
    pub default_thread_id: Option<String>,
    #[serde(default)]
    pub admin_principals: Vec<String>,
    #[serde(default)]
    pub user_allowed_commands: Vec<String>,
    /// The identities the channel answers at all.
    ///
    /// The channel manager treats an empty allowlist as "nobody": a channel
    /// with no allowlist is silent, not open. So a binding that did not carry
    /// one left the channel unable to receive anything.
    #[serde(default)]
    pub allowed_users: Vec<String>,
    /// The chats the channel answers.
    #[serde(default)]
    pub allowed_chats: Vec<String>,
    /// Where the channel's replies are posted back to.
    #[serde(default)]
    pub callback_url: Option<String>,
    #[serde(default)]
    pub updated_at: String,
}

/// The commands a regular (non-admin) channel participant may run.
///
/// The kanban family is in here on purpose: a bot bound to a channel is a
/// kanban bot, and "ask the bot to raise a card" is the primary thing a
/// channel is for. Leaving `card:*` out meant every kanban command was
/// refused with "not permitted for your channel role" before the command was
/// ever looked at, so Bot Mode's kanban path could not run at all.
///
/// A family entry (`card`) covers every command in that family; an exact entry
/// (`card:create`) covers only that one.
pub(crate) fn default_user_allowed_commands() -> Vec<String> {
    vec![
        "help".into(),
        "bots".into(),
        "status".into(),
        "say".into(),
        "board".into(),
        "rooms".into(),
        "card".into(),
    ]
}

/// Whether one command is covered by an allow-list entry.
///
/// An entry matches the canonical command name exactly (`card:create`), its
/// family (`card` covers every `card:*`), or the platform spelling with the
/// separator swapped (`card_create`, which is how an IM platform names the
/// menu entry).
pub(crate) fn command_matches_allow_list(allowed: &[String], canonical_command: &str) -> bool {
    let canonical = canonical_command.trim().to_ascii_lowercase();
    let family = canonical
        .split(':')
        .next()
        .unwrap_or(canonical.as_str())
        .to_string();
    let platform = canonical.replace(':', "_");
    allowed.iter().any(|entry| {
        let entry = entry.trim().to_ascii_lowercase();
        if entry.is_empty() {
            return false;
        }
        entry == canonical || entry == family || entry.replace(':', "_") == platform
    })
}

async fn get_channel_bot_binding(
    State(state): State<AppState>,
    principal: Principal,
    Path(channel): Path<String>,
) -> Response {
    if let Err(response) = ledger_for(&state, &principal) {
        return response;
    }
    let key = format!("channel.bot_binding.v1:{channel}");
    let binding: Option<ChannelBotBinding> = state
        .store
        .kv_get(&key)
        .await
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok());
    ok(json!({
        "channel": channel,
        "binding": binding,
    }))
}

async fn bind_channel_bot(
    State(state): State<AppState>,
    principal: Principal,
    Path(channel): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    // The binding stores the bot's own id, not the spelling the operator
    // typed: the inbound route resolves the bound bot by id, so a name would
    // leave the channel talking to nobody.
    let mut bot_id = body
        .get("bot_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(ref bid) = bot_id {
        match resolve_bot_by_id_or_name(&state, bid).await {
            Some(bot) => bot_id = Some(bot.id),
            None => return not_found(format!("bot `{bid}`")),
        }
    }
    let default_thread_id = body
        .get("default_thread_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let admin_principals: Vec<String> = body
        .get("admin_principals")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let user_allowed_commands: Vec<String> = match body.get("user_allowed_commands") {
        // Absent: the default set.
        None => default_user_allowed_commands(),
        // Present but empty: the default set too. "Allow nothing" is a state
        // the authoriser cannot express (it reads an empty list as "the
        // defaults"), so the binding stores the defaults rather than a list
        // the authoriser would silently override.
        Some(Value::Array(arr)) => {
            let parsed: Vec<String> = arr
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            if parsed.is_empty() {
                default_user_allowed_commands()
            } else {
                parsed
            }
        }
        Some(_) => default_user_allowed_commands(),
    };

    let string_list = |field: &str| -> Vec<String> {
        body.get(field)
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let allowed_users = string_list("allowed_users");
    let allowed_chats = string_list("allowed_chats");
    let callback_url = body
        .get("callback_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(str::to_string);

    let binding = ChannelBotBinding {
        channel: channel.clone(),
        bot_id: bot_id.clone(),
        default_thread_id,
        admin_principals,
        user_allowed_commands,
        allowed_users: allowed_users.clone(),
        allowed_chats: allowed_chats.clone(),
        callback_url: callback_url.clone(),
        updated_at: crate::routes::iso_now(),
    };
    let key = format!("channel.bot_binding.v1:{channel}");
    if let Err(error) = state
        .store
        .kv_set(&key, &serde_json::to_string(&binding).unwrap_or_default())
        .await
    {
        return map_error(error);
    }
    // Apply the binding to the live channel policy.
    //
    // The channel manager answers nobody until the channel carries an
    // allowlist, so a binding that only wrote a durable record left the
    // channel silent: the message never reached the bot at all. The allowlist
    // belongs to the binding, and it is applied here so a bound channel can
    // actually receive.
    {
        use phoenix_channels::manager::ChannelConfig;
        let config = ChannelConfig {
            enabled: true,
            allowed_users,
            allowed_chats,
            ..ChannelConfig::default()
        };
        let mut manager = state.channels.write().await;
        match callback_url {
            Some(callback) => {
                // A callback URL is how the channel's replies get back to the
                // platform. Without one the reply is queued but cannot be
                // delivered, so the generic webhook adapter is registered here
                // with the channel's own signing secret.
                let adapter = std::sync::Arc::new(
                    phoenix_channels::adapters::WebhookAdapter::new(
                        channel.clone(),
                        channel_webhook_secret(&channel).unwrap_or_default(),
                        Some(callback),
                    ),
                );
                manager.register_as(&channel, adapter, config);
            }
            None => manager.set_config(&channel, config),
        }
    }
    if let Some(ref bid) = bot_id {
        let bot_channels_key = format!("bot.channels.v1:{bid}");
        let mut channels: Vec<String> = state
            .store
            .kv_get(&bot_channels_key)
            .await
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        if !channels.iter().any(|c| c == &channel) {
            channels.push(channel.clone());
            let _ = state
                .store
                .kv_set(&bot_channels_key, &serde_json::to_string(&channels).unwrap_or_default())
                .await;
        }
    }
    let _ = journal(
        &ledger,
        CONNECTION,
        &channel,
        "channel_bot_bound",
        json!({ "channel": channel, "bot_id": bot_id }),
    )
    .await;
    // The channel answers nobody until it carries an allowlist, so the
    // effective policy is reported back: a binding with no allowlist is a
    // closed channel, and the operator must be able to see that.
    let accepts_anything = !binding.allowed_users.is_empty() || !binding.allowed_chats.is_empty();
    ok(json!({
        "channel": channel,
        "binding": binding,
        "channel_open": accepts_anything,
        "note": if accepts_anything {
            "the channel answers the listed users and chats"
        } else {
            "the channel has no allowlist, so it answers nobody; add `allowed_users` or `allowed_chats`"
        },
    }))
}

/// Build platform-ready native slash-command menu entries from Phoenix's
/// canonical server catalog (`CommandCatalog`).
pub(crate) fn build_channel_slash_menu(
    allowed_filter: Option<&[String]>,
) -> Vec<Value> {
    let catalog = phoenix_memory::brain::CommandCatalog::builtin()
        .merge(crate::routes::command_handlers::alpha_system_catalog());
    catalog
        .commands
        .iter()
        .filter(|cmd| !cmd.review_gate)
        .filter(|cmd| {
            allowed_filter.is_none_or(|allowed| {
                allowed.iter().any(|name| {
                    command_matches_allow_list(std::slice::from_ref(name), &cmd.name)
                })
            })
        })
        .take(100)
        .map(|cmd| {
            let im_command = cmd.name.replace([':', '-'], "_").to_ascii_lowercase();
            let desc: String = cmd.description.chars().take(256).collect();
            json!({
                "command": im_command,
                "canonical_name": cmd.name,
                "description": if desc.is_empty() { "Phoenix command".to_string() } else { desc },
            })
        })
        .collect()
}

async fn sync_channel_commands(
    State(state): State<AppState>,
    principal: Principal,
    Path(channel): Path<String>,
) -> Response {
    if let Err(response) = ledger_for(&state, &principal) {
        return response;
    }
    let key = format!("channel.bot_binding.v1:{channel}");
    let binding: Option<ChannelBotBinding> = state
        .store
        .kv_get(&key)
        .await
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok());
    let user_menu = build_channel_slash_menu(
        binding
            .as_ref()
            .map(|b| b.user_allowed_commands.as_slice()),
    );
    let admin_menu = build_channel_slash_menu(None);
    ok(json!({
        "channel": channel,
        "user_menu": user_menu,
        "admin_menu": admin_menu,
        "user_count": user_menu.len(),
        "admin_count": admin_menu.len(),
    }))
}
