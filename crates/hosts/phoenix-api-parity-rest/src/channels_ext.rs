use std::collections::BTreeMap;
// Canonical implementation lives in phoenix-security::credentials; the
// former copy was byte-identical and moved verbatim.
pub(crate) use phoenix_security::credentials::decrypt_channel_secret;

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
const BINDING_STATE: &str = "channel_binding_state";
const CONNECTION: &str = "channel_connection";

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

const PHOENIX_ONLY_PROVIDERS: [(&str, &str); 2] = [
    ("webhook", "Signed inbound webhook"),
    ("email", "SMTP/IMAP transport"),
];

const BINDING_TTL_SECONDS: i64 = 600;
const MAX_PENDING_CODES_PER_PROVIDER: usize = 5;

const MASKED_SECRET: &str = "********";

fn provider_fields(provider: &str) -> &'static [(&'static str, &'static str, bool, bool)] {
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

fn provider_has_transport(provider: &str) -> bool {
    matches!(
        provider,
        "telegram" | "slack" | "discord" | "feishu" | "dingtalk" | "wecom" | "webhook"
    )
}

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
    let nonce_arr = Nonce::try_from(&nonce[..12])
        .map_err(|_| "channel credential nonce has an invalid length".to_owned())?;
    let ciphertext = cipher
        .encrypt(
            &nonce_arr,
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
        .route(
            "/api/channels/{channel}/sync-commands",
            post(sync_channel_commands),
        )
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    if provider_auth_mode(&channel).is_none() {
        return record_action(state, principal, channel, "connect", body).await;
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    // Consume the one-time code before minting the connection. The write is a
    // compare-and-set on the version that was just read, so of two racing
    // redemptions exactly one wins and the other is refused instead of minting
    // a second connection from the same code.
    let mut consumed = pending.body.clone();
    consumed["consumed"] = json!(true);
    consumed["consumed_by"] = json!(connection_id);
    consumed["consumed_at"] = json!(now);
    let consumed_record = match ledger
        .put(
            BINDING_STATE,
            &pending.record_id,
            "consumed",
            consumed,
            Some(pending.version),
        )
        .await
    {
        Ok(record) => record,
        Err(phoenix_core::PhoenixError::Invalid(message))
            if message.starts_with("version_conflict") =>
        {
            return conflict("this binding code was already redeemed; connect again for a new one");
        }
        Err(error) => return map_error(error),
    };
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
        Err(error) => {
            // The connection could not be minted. Restore the code with the
            // version the consume produced so the failure does not burn the
            // only redemption; if even that fails, report it loudly because
            // the code is now lost.
            if let Err(rollback) = ledger
                .put(
                    BINDING_STATE,
                    &pending.record_id,
                    "pending",
                    pending.body,
                    Some(consumed_record.version),
                )
                .await
            {
                tracing::error!(
                    binding = %pending.record_id,
                    %rollback,
                    "a failed channel connection left its binding code consumed"
                );
            }
            map_error(error)
        }
    }
}

async fn list_connections(State(state): State<AppState>, principal: Principal) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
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

async fn activate_channel(
    State(state): State<AppState>,
    principal: Principal,
    Path(channel): Path<String>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
    if let Ok(Some(connection)) = ledger.get(CONNECTION, &connection_id).await {
        let provider = connection
            .body
            .get("provider")
            .and_then(Value::as_str)
            .map(str::to_owned);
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
                // The adapter serves the provider, not one connection: only
                // stop it when no other connected binding still needs it.
                let live_adapter_stopped = match provider.as_deref() {
                    Some(provider) => match ledger.list(CONNECTION, Some("connected"), 200).await {
                        Ok(remaining)
                            if remaining.iter().any(|row| {
                                row.body.get("provider").and_then(Value::as_str) == Some(provider)
                            }) =>
                        {
                            false
                        }
                        Ok(_) => state.channels.write().await.unregister(provider),
                        Err(error) => {
                            tracing::warn!(
                                %error,
                                provider,
                                "other channel connections could not be checked; the live adapter is kept"
                            );
                            false
                        }
                    },
                    None => false,
                };
                let _ = journal(
                    &ledger,
                    CONNECTION,
                    &connection_id,
                    "channel_connection_closed",
                    json!({
                        "provider": provider,
                    }),
                )
                .await;
                return ok(json!({
                    "connection_id": connection_id,
                    "provider": provider,
                    "status": "disconnected",
                    "live_adapter_stopped": live_adapter_stopped,
                    "detail": "the binding is revoked and the live adapter is unregistered; no delivery continues for this provider in this process",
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
            let live_adapter_stopped = state.channels.write().await.unregister(&channel);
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
                "live_adapter_stopped": live_adapter_stopped,
                "detail": "the runtime configuration is disabled and the live adapter is unregistered; it is not rebuilt until the next start",
            }))
        }
        Err(response) => response,
    }
}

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

pub fn channel_webhook_secret(channel: &str) -> Option<String> {
    let key = format!(
        "PHOENIX_WEBHOOK_SECRET_{}",
        channel.to_uppercase().replace('-', "_")
    );
    std::env::var(&key)
        .ok()
        .or_else(|| std::env::var("PHOENIX_WEBHOOK_SECRET").ok())
        .filter(|secret| !secret.trim().is_empty())
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
pub struct ChannelBotBinding {
    pub channel: String,
    #[serde(default)]
    pub bot_id: Option<String>,
    #[serde(default)]
    pub default_thread_id: Option<String>,
    #[serde(default)]
    pub admin_principals: Vec<String>,
    #[serde(default)]
    pub user_allowed_commands: Vec<String>,
    /// `None` keeps the channel's current allowlist; `Some([])` clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_users: Option<Vec<String>>,
    /// `None` keeps the channel's current allowlist; `Some([])` clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_chats: Option<Vec<String>>,
    #[serde(default)]
    pub callback_url: Option<String>,
    #[serde(default)]
    pub updated_at: String,
}

pub fn default_user_allowed_commands() -> Vec<String> {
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

pub fn command_matches_allow_list(allowed: &[String], canonical_command: &str) -> bool {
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

/// Resolve a requested allowlist against the live one. An omitted field
/// (`None`) keeps the current policy; an explicit list, even empty, replaces it.
fn resolve_allow_list(requested: Option<&[String]>, existing: &[String]) -> Vec<String> {
    match requested {
        Some(list) => list.to_vec(),
        None => existing.to_vec(),
    }
}

/// Whether a channel with these allowlists answers anyone at all.
fn channel_accepts_anyone(allowed_users: &[String], allowed_chats: &[String]) -> bool {
    !allowed_users.is_empty() || !allowed_chats.is_empty()
}

async fn bind_channel_bot(
    State(state): State<AppState>,
    principal: Principal,
    Path(channel): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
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
        None => default_user_allowed_commands(),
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

    let optional_string_list = |field: &str| -> Option<Vec<String>> {
        body.get(field).and_then(Value::as_array).map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
    };
    let allowed_users = optional_string_list("allowed_users");
    let allowed_chats = optional_string_list("allowed_chats");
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
    let live = {
        use phoenix_channels::manager::ChannelConfig;
        let mut manager = state.channels.write().await;
        let existing = manager.config(&channel).cloned().unwrap_or_default();
        let config = ChannelConfig {
            enabled: true,
            allowed_users: resolve_allow_list(allowed_users.as_deref(), &existing.allowed_users),
            allowed_chats: resolve_allow_list(allowed_chats.as_deref(), &existing.allowed_chats),
            respond_to: existing.respond_to,
            rate_per_minute: existing.rate_per_minute,
            rate_burst: existing.rate_burst,
        };
        if let Some(callback) = callback_url {
            let adapter = std::sync::Arc::new(phoenix_channels::adapters::WebhookAdapter::new(
                channel.clone(),
                channel_webhook_secret(&channel).unwrap_or_default(),
                Some(callback),
            ));
            manager.register_as(&channel, adapter, config.clone());
        }
        // `register_as` can merge an existing allowlist into an empty one, so
        // the resolved policy is set explicitly: it is what the channel answers.
        manager.set_config(&channel, config);
        manager.config(&channel).cloned().unwrap_or_default()
    };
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
                .kv_set(
                    &bot_channels_key,
                    &serde_json::to_string(&channels).unwrap_or_default(),
                )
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
    let accepts_anything = channel_accepts_anyone(&live.allowed_users, &live.allowed_chats);
    ok(json!({
        "channel": channel,
        "binding": binding,
        "channel_open": accepts_anything,
        "allowed_users": live.allowed_users,
        "allowed_chats": live.allowed_chats,
        "note": if accepts_anything {
            "the channel answers only senders and chats on its allowlists; when both are set, both must match"
        } else {
            "the channel has no allowlist, so it answers nobody; add `allowed_users` or `allowed_chats`"
        },
    }))
}

pub(crate) fn build_channel_slash_menu(allowed_filter: Option<&[String]>) -> Vec<Value> {
    let catalog = phoenix_memory::brain::CommandCatalog::builtin()
        .merge(crate::routes::command_handlers::alpha_system_catalog());
    catalog
        .commands
        .iter()
        .filter(|cmd| !cmd.review_gate)
        .filter(|cmd| {
            allowed_filter.is_none_or(|allowed| {
                allowed
                    .iter()
                    .any(|name| command_matches_allow_list(std::slice::from_ref(name), &cmd.name))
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
    let user_menu =
        build_channel_slash_menu(binding.as_ref().map(|b| b.user_allowed_commands.as_slice()));
    let admin_menu = build_channel_slash_menu(None);
    ok(json!({
        "channel": channel,
        "user_menu": user_menu,
        "admin_menu": admin_menu,
        "user_count": user_menu.len(),
        "admin_count": admin_menu.len(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding_from(value: Value) -> ChannelBotBinding {
        serde_json::from_value(value).expect("the binding parses")
    }

    #[test]
    fn an_omitted_allowlist_is_distinct_from_an_explicit_empty_one() {
        let omitted = binding_from(json!({ "channel": "telegram" }));
        let explicit = binding_from(json!({
            "channel": "telegram",
            "allowed_users": [],
            "allowed_chats": [],
        }));
        assert_ne!(
            omitted.allowed_users, explicit.allowed_users,
            "omitting `allowed_users` keeps the old policy; an explicit empty list clears it"
        );
        assert_ne!(
            omitted.allowed_chats, explicit.allowed_chats,
            "omitting `allowed_chats` keeps the old policy; an explicit empty list clears it"
        );
    }

    #[test]
    fn an_explicit_empty_allowlist_survives_a_storage_round_trip() {
        let binding = binding_from(json!({
            "channel": "telegram",
            "allowed_users": [],
        }));
        let raw = serde_json::to_string(&binding).expect("the binding serializes");
        let reloaded: ChannelBotBinding = serde_json::from_str(&raw).expect("the binding reloads");
        assert_eq!(reloaded.allowed_users, Some(Vec::new()));
        assert_eq!(reloaded.allowed_chats, None);
    }

    #[test]
    fn an_omitted_allowlist_keeps_the_live_policy() {
        let existing = vec!["u1".to_string()];
        assert_eq!(resolve_allow_list(None, &existing), existing);
    }

    #[test]
    fn an_explicit_empty_allowlist_clears_the_live_policy() {
        let existing = vec!["u1".to_string()];
        assert_eq!(
            resolve_allow_list(Some(&[]), &existing),
            Vec::<String>::new()
        );
    }

    #[test]
    fn an_explicit_allowlist_replaces_the_live_policy() {
        let existing = vec!["u1".to_string()];
        assert_eq!(
            resolve_allow_list(Some(&["u2".to_string()]), &existing),
            vec!["u2".to_string()]
        );
    }

    #[test]
    fn a_live_allowlist_is_never_reported_as_answering_nobody() {
        assert!(!channel_accepts_anyone(&[], &[]));
        assert!(channel_accepts_anyone(&["u1".to_string()], &[]));
        assert!(channel_accepts_anyone(&[], &["c1".to_string()]));
    }
}
