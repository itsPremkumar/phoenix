//! Per-bot settings HTTP surface.
//!
//! Each specialized bot owns one durable record per settings section. The
//! routes never invent a default: a section that was never written is simply
//! absent from the GET-all map, and a single-section GET answers 404 instead
//! of fabricating an empty object. Writes are validated by section-specific
//! serde structs with `deny_unknown_fields`, and provider settings are stored
//! as references only: secret-looking keys are redacted before they reach the
//! database and again whenever they are read back.

use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::{BotConfigRepository, BotRow, BotSettingsRow};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::sync::Arc;

use crate::{api_error, memory_owner_for_principal, phoenix_error, AppState};

/// Every section the settings contract names, in contract order.
pub const BOT_SETTING_SECTIONS: [&str; 9] = [
    "general",
    "instructions",
    "chat",
    "memory",
    "voice",
    "tools",
    "plugins",
    "providers",
    "safety",
];

const REDACTED: &str = "[REDACTED]";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/bots/{bot_id}/settings", get(list_bot_settings))
        .route(
            "/api/bots/{bot_id}/settings/{section}",
            get(get_bot_setting).put(put_bot_setting),
        )
}

// ── Section schemas ───────────────────────────────────────────────────────
//
// Every field is optional: a section may carry any subset of its contract,
// and absence is preserved rather than defaulted. `deny_unknown_fields`
// keeps typos and future-client fields from being silently stored where no
// reader knows their meaning.

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GeneralSettings {
    #[serde(rename = "display_name")]
    _display_name: Option<String>,
    #[serde(rename = "role")]
    _role: Option<String>,
    #[serde(rename = "department")]
    _department: Option<String>,
    #[serde(rename = "reports_to")]
    _reports_to: Option<String>,
    #[serde(rename = "heartbeat")]
    _heartbeat: Option<String>,
    #[serde(rename = "succession_fallback")]
    _succession_fallback: Option<String>,
    #[serde(rename = "avatar")]
    _avatar: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct InstructionsSettings {
    #[serde(rename = "soul")]
    _soul: Option<String>,
    /// The settings shell historically sends `instructions`; the Gateway
    /// contract names the same field `instructions_md`. Both are accepted and
    /// stored verbatim under the key the caller used.
    #[serde(rename = "instructions_md", alias = "instructions")]
    _instructions_md: Option<String>,
    /// Alias for the shell's `personality` key, same reasoning.
    #[serde(rename = "personality_preset", alias = "personality")]
    _personality_preset: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChatSettings {
    #[serde(rename = "reasoning_effort")]
    _reasoning_effort: Option<String>,
    #[serde(rename = "streaming")]
    _streaming: Option<bool>,
    #[serde(rename = "tool_call_display")]
    _tool_call_display: Option<String>,
    #[serde(rename = "temperature")]
    _temperature: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MemorySettings {
    #[serde(rename = "provider")]
    _provider: Option<String>,
    #[serde(rename = "context_files")]
    _context_files: Option<Vec<String>>,
    #[serde(rename = "enabled")]
    _enabled: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct VoiceSettings {
    #[serde(rename = "enabled")]
    _enabled: Option<bool>,
    #[serde(rename = "tts_provider")]
    _tts_provider: Option<String>,
    #[serde(rename = "wake_word")]
    _wake_word: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolsSettings {
    #[serde(rename = "enabled_toolsets")]
    _enabled_toolsets: Option<Vec<String>>,
    #[serde(rename = "enabled_tools")]
    _enabled_tools: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PluginsSettings {
    #[serde(rename = "enabled")]
    _enabled: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProvidersSettings {
    #[serde(rename = "routing")]
    _routing: Option<Vec<Map<String, Value>>>,
    #[serde(rename = "fallbacks")]
    _fallbacks: Option<Vec<String>>,
    #[serde(rename = "pools")]
    _pools: Option<Vec<Map<String, Value>>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SafetySettings {
    #[serde(rename = "approval_mode")]
    _approval_mode: Option<ApprovalMode>,
    #[serde(rename = "guardrails")]
    _guardrails: Option<Map<String, Value>>,
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum ApprovalMode {
    Smart,
    Manual,
    Off,
}

fn parse_section<T: serde::de::DeserializeOwned>(
    section: &str,
    value: &Value,
) -> Result<T, String> {
    serde_json::from_value(value.clone())
        .map_err(|error| format!("invalid `{section}` settings: {error}"))
}

/// Validate one section value and return the canonical value to store.
///
/// Non-provider sections store exactly what the caller sent after validation;
/// provider sections are sanitized so raw credentials never reach the store.
fn validate_section(section: &str, value: &Value) -> Result<Value, String> {
    match section {
        "general" => {
            parse_section::<GeneralSettings>(section, value)?;
        }
        "instructions" => {
            parse_section::<InstructionsSettings>(section, value)?;
        }
        "chat" => {
            parse_section::<ChatSettings>(section, value)?;
        }
        "memory" => {
            parse_section::<MemorySettings>(section, value)?;
        }
        "voice" => {
            parse_section::<VoiceSettings>(section, value)?;
        }
        "tools" => {
            parse_section::<ToolsSettings>(section, value)?;
        }
        "plugins" => {
            parse_section::<PluginsSettings>(section, value)?;
        }
        "providers" => {
            parse_section::<ProvidersSettings>(section, value)?;
            let mut sanitized = value.clone();
            redact_secrets(&mut sanitized);
            return Ok(sanitized);
        }
        "safety" => {
            parse_section::<SafetySettings>(section, value)?;
        }
        _ => return Err(format!("unknown bot settings section `{section}`")),
    }
    Ok(value.clone())
}

fn known_section(section: &str) -> Option<&'static str> {
    BOT_SETTING_SECTIONS
        .iter()
        .copied()
        .find(|known| *known == section)
}

/// Redact secret-looking keys anywhere in a settings value.
///
/// Providers settings are references (provider ids, pool names), never raw
/// credentials. This runs on write so a key can never be persisted, and on
/// read so a row written by an older build cannot leak one either.
fn redact_secrets(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, item) in map.iter_mut() {
                if is_secret_key(key) {
                    *item = Value::String(REDACTED.to_string());
                } else {
                    redact_secrets(item);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                redact_secrets(item);
            }
        }
        _ => {}
    }
}

fn is_secret_key(key: &str) -> bool {
    let key = key.trim().to_ascii_lowercase();
    matches!(
        key.as_str(),
        "key"
            | "api_key"
            | "apikey"
            | "token"
            | "access_token"
            | "refresh_token"
            | "secret"
            | "client_secret"
            | "password"
            | "authorization"
            | "auth"
            | "credential"
            | "credentials"
    ) || key.ends_with("_key")
        || key.ends_with("_token")
        || key.ends_with("_secret")
        || key.ends_with("_password")
}

fn visible_value(section: &str, mut value: Value) -> Value {
    if section == "providers" {
        redact_secrets(&mut value);
    }
    value
}

// ── Helpers ──────────────────────────────────────────────────────────────

async fn resolve_bot(
    state: &AppState,
    principal: &Principal,
    reference: &str,
) -> Result<BotRow, Response> {
    let owner = memory_owner_for_principal(principal);
    let bots = state.bots().scoped_to(&owner);
    if let Some(bot) = bots.get_bot(reference).await.map_err(phoenix_error)? {
        return Ok(bot);
    }
    bots.get_bot_by_name(reference)
        .await
        .map_err(phoenix_error)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "bot not found"))
}

fn settings_repository(state: &AppState, principal: &Principal) -> Arc<dyn BotConfigRepository> {
    state
        .bot_config()
        .scoped_to(&memory_owner_for_principal(principal))
}

fn setting_json(row: BotSettingsRow) -> Value {
    let BotSettingsRow {
        section,
        value,
        version,
        updated_at,
        ..
    } = row;
    let value = visible_value(&section, value);
    json!({
        "section": section,
        "value": value,
        "version": version,
        "updated_at": updated_at,
    })
}

// ── Handlers ────────────────────────────────────────────────────────────

async fn list_bot_settings(
    State(state): State<AppState>,
    principal: Principal,
    Path(reference): Path<String>,
) -> Response {
    let bot = match resolve_bot(&state, &principal, &reference).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let rows = match settings_repository(&state, &principal)
        .list_bot_settings(&bot.name)
        .await
    {
        Ok(rows) => rows,
        Err(error) => return phoenix_error(error),
    };
    let mut sections = Map::new();
    for row in rows {
        sections.insert(row.section.clone(), visible_value(&row.section, row.value));
    }
    Json(json!({ "sections": sections })).into_response()
}

async fn get_bot_setting(
    State(state): State<AppState>,
    principal: Principal,
    Path((reference, section)): Path<(String, String)>,
) -> Response {
    let bot = match resolve_bot(&state, &principal, &reference).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let Some(section) = known_section(&section) else {
        return api_error(
            StatusCode::NOT_FOUND,
            format!("unknown bot settings section `{section}`"),
        );
    };
    match settings_repository(&state, &principal)
        .get_bot_setting(&bot.name, section)
        .await
    {
        Ok(Some(row)) => Json(setting_json(row)).into_response(),
        Ok(None) => api_error(
            StatusCode::NOT_FOUND,
            format!("bot `{}` has no `{section}` settings", bot.name),
        ),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PutBotSettingRequest {
    value: Value,
    #[serde(default)]
    expected_version: Option<i64>,
}

async fn put_bot_setting(
    State(state): State<AppState>,
    principal: Principal,
    Path((reference, section)): Path<(String, String)>,
    Json(input): Json<PutBotSettingRequest>,
) -> Response {
    let bot = match resolve_bot(&state, &principal, &reference).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let canonical = match validate_section(&section, &input.value) {
        Ok(value) => value,
        Err(error) => return api_error(StatusCode::BAD_REQUEST, error),
    };
    if input.expected_version.is_some_and(|version| version < 0) {
        return api_error(
            StatusCode::BAD_REQUEST,
            "expected_version must be zero or greater",
        );
    }
    match settings_repository(&state, &principal)
        .put_bot_setting(
            &bot.name,
            &bot.id,
            &section,
            &canonical,
            input.expected_version,
        )
        .await
    {
        Ok(row) => Json(setting_json(row)).into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bot_settings_section_list_is_the_contract() {
        assert_eq!(BOT_SETTING_SECTIONS.len(), 9);
        for section in BOT_SETTING_SECTIONS {
            assert_eq!(known_section(section), Some(section));
        }
        assert_eq!(known_section("nope"), None);
    }

    #[test]
    fn bot_settings_general_accepts_contract_fields_and_rejects_unknown_ones() {
        let valid = json!({
            "display_name": "Ops",
            "role": "engineer",
            "department": "platform",
            "reports_to": "lead",
            "heartbeat": "30s",
            "succession_fallback": "backup",
            "avatar": "https://example.invalid/avatar.png"
        });
        assert_eq!(validate_section("general", &valid).unwrap(), valid);
        assert!(validate_section("general", &json!({"bogus": true})).is_err());
        assert!(validate_section("general", &json!({"heartbeat": 30})).is_err());
    }

    #[test]
    fn bot_settings_instructions_accepts_contract_fields_and_rejects_unknown_ones() {
        let valid = json!({
            "soul": "Be precise.",
            "instructions_md": "# Rules",
            "personality_preset": "concise"
        });
        assert_eq!(validate_section("instructions", &valid).unwrap(), valid);
        let shell = json!({
            "soul": "Be precise.",
            "instructions": "# Rules",
            "personality": "concise"
        });
        assert_eq!(validate_section("instructions", &shell).unwrap(), shell);
        assert!(validate_section("instructions", &json!({"instruction": "typo"})).is_err());
        assert!(validate_section("instructions", &json!({"soul": 1})).is_err());
    }

    #[test]
    fn bot_settings_chat_accepts_contract_fields_and_rejects_unknown_ones() {
        let valid = json!({
            "reasoning_effort": "high",
            "streaming": false,
            "tool_call_display": "collapsed",
            "temperature": 0.2
        });
        assert_eq!(validate_section("chat", &valid).unwrap(), valid);
        assert!(validate_section("chat", &json!({"streaming": "yes"})).is_err());
        assert!(validate_section("chat", &json!({"temperature": "hot"})).is_err());
        assert!(validate_section("chat", &json!({"unknown_field": 1})).is_err());
    }

    #[test]
    fn bot_settings_memory_accepts_contract_fields_and_rejects_unknown_ones() {
        let valid = json!({
            "provider": "letta",
            "context_files": ["a.md", "b.md"],
            "enabled": true
        });
        assert_eq!(validate_section("memory", &valid).unwrap(), valid);
        assert!(validate_section("memory", &json!({"context_files": "a.md"})).is_err());
        assert!(validate_section("memory", &json!({"enabled": "yes"})).is_err());
        assert!(validate_section("memory", &json!({"nope": []})).is_err());
    }

    #[test]
    fn bot_settings_voice_accepts_contract_fields_and_rejects_unknown_ones() {
        let valid = json!({
            "enabled": false,
            "tts_provider": "piper",
            "wake_word": "hey phoenix"
        });
        assert_eq!(validate_section("voice", &valid).unwrap(), valid);
        assert!(validate_section("voice", &json!({"enabled": "no"})).is_err());
        assert!(validate_section("voice", &json!({"wake_word": 7})).is_err());
        assert!(validate_section("voice", &json!({"voice_id": "x"})).is_err());
    }

    #[test]
    fn bot_settings_tools_accepts_contract_fields_and_rejects_unknown_ones() {
        let valid = json!({
            "enabled_toolsets": ["shell"],
            "enabled_tools": ["read_file"]
        });
        assert_eq!(validate_section("tools", &valid).unwrap(), valid);
        assert!(validate_section("tools", &json!({"enabled_tools": [1]})).is_err());
        assert!(validate_section("tools", &json!({"toolsets": []})).is_err());
    }

    #[test]
    fn bot_settings_plugins_accepts_contract_fields_and_rejects_unknown_ones() {
        let valid = json!({"enabled": ["phoenix.bot.core"]});
        assert_eq!(validate_section("plugins", &valid).unwrap(), valid);
        assert!(validate_section("plugins", &json!({"enabled": "all"})).is_err());
        assert!(validate_section("plugins", &json!({"disabled": []})).is_err());
    }

    #[test]
    fn bot_settings_providers_accepts_contract_fields_and_rejects_unknown_ones() {
        let valid = json!({
            "routing": [{"provider": "openai", "model": "gpt-4o"}],
            "fallbacks": ["anthropic"],
            "pools": [{"name": "primary", "providers": ["openai"]}]
        });
        assert_eq!(validate_section("providers", &valid).unwrap(), valid);
        assert!(validate_section("providers", &json!({"routing": ["openai"]})).is_err());
        assert!(validate_section("providers", &json!({"fallbacks": [1]})).is_err());
        assert!(validate_section("providers", &json!({"pools": "primary"})).is_err());
        assert!(validate_section("providers", &json!({"routes": []})).is_err());
    }

    #[test]
    fn bot_settings_providers_redacts_secrets_before_they_can_be_stored() {
        let stored = validate_section(
            "providers",
            &json!({
                "routing": [{
                    "provider": "openai",
                    "api_key": "sk-live-secret",
                    "nested": {"access_token": "tok-live-secret"}
                }],
                "fallbacks": ["anthropic"],
                "pools": [{
                    "name": "primary",
                    "credentials": {"password": "hunter2"}
                }]
            }),
        )
        .unwrap();
        let rendered = stored.to_string();
        for secret in ["sk-live-secret", "tok-live-secret", "hunter2"] {
            assert!(
                !rendered.contains(secret),
                "secret `{secret}` leaked: {rendered}"
            );
        }
        assert_eq!(stored["routing"][0]["api_key"], REDACTED);
        assert_eq!(stored["routing"][0]["nested"]["access_token"], REDACTED);
        assert_eq!(stored["pools"][0]["credentials"]["password"], REDACTED);
        assert_eq!(stored["routing"][0]["provider"], "openai");
        assert_eq!(stored["fallbacks"][0], "anthropic");
    }

    #[test]
    fn bot_settings_providers_are_redacted_again_on_read() {
        let shown = visible_value(
            "providers",
            json!({"pools": [{"name": "primary", "token": "stored-secret"}]}),
        );
        assert!(!shown.to_string().contains("stored-secret"));
        assert_eq!(shown["pools"][0]["token"], REDACTED);
        assert_eq!(shown["pools"][0]["name"], "primary");
    }

    #[test]
    fn bot_settings_safety_accepts_only_the_contract_approval_modes() {
        for mode in ["smart", "manual", "off"] {
            assert_eq!(
                validate_section("safety", &json!({"approval_mode": mode})).unwrap(),
                json!({"approval_mode": mode})
            );
        }
        assert!(validate_section("safety", &json!({"approval_mode": "auto"})).is_err());
        assert!(validate_section("safety", &json!({"guardrails": "strict"})).is_err());
        assert_eq!(
            validate_section("safety", &json!({"guardrails": {"block": ["rm"]}})).unwrap(),
            json!({"guardrails": {"block": ["rm"]}})
        );
    }

    #[test]
    fn bot_settings_reject_unknown_sections_and_non_object_values() {
        assert!(validate_section("nope", &json!({})).is_err());
        for section in BOT_SETTING_SECTIONS {
            assert!(
                validate_section(section, &json!(null)).is_err(),
                "{section} must reject null"
            );
            assert!(
                validate_section(section, &json!([])).is_err(),
                "{section} must reject arrays"
            );
        }
    }
}
