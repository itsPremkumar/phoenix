//! Admin routes for runtime configuration and provider credentials.
//!
//! Runtime-config rows are configuration, never secrets: values are redacted
//! with [`redact_secrets_in_value`] before they are stored and again before
//! they are returned. Provider API keys live in the secret store
//! (`phoenix_security::secret_source`, with pooled resolution in
//! `phoenix_security::credential_pool`; both committed in 708dd1c3), so this
//! surface only ever exposes references, hints and status - never key
//! material.
//!
//! Declared from `routes/mod.rs` and mounted in `router_with_extras` behind
//! the API auth middleware. Every handler still authorizes the caller as
//! owner, admin or operator before touching configuration.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_api_kernel::RuntimeConfigReload;
use phoenix_config::runtime_config::Section;
use phoenix_core::PhoenixError;
use phoenix_security::identity::{Principal, Role};
use phoenix_security::secret_source::Secret;
use phoenix_storage_surrealdb::repositories::core::SurrealProviderKeyRepository;
use phoenix_storage_surrealdb::{
    provider_key_name, redact_secrets_in_value, redact_secrets_keeping_redacted,
    validate_provider_key_name, validate_provider_key_secret, BotPatch, BotRepository,
    ProviderKeyMetadata, ProviderKeyRepository, RuntimeConfigRepository, RuntimeConfigRow,
    SurrealCoreStore,
};

use crate::AppState;

/// Storage contract a provider-key surface would need. No such contract
/// exists in `phoenix-storage-contracts` today.
const PROVIDER_KEY_STORE: &str = "ProviderKeyRepository";

/// Source recorded on rows written by this surface.
const ADMIN_SOURCE: &str = "admin";

/// Note returned by writes: the row is durable but not live yet.
const STORED_NOTE: &str =
    "stored; the live runtime-config snapshot is applied by the reload coordinator";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/admin/config", get(list_sections))
        .route("/api/admin/config/reload", post(force_reload))
        .route("/api/admin/config/{section}", put(put_section))
        .route(
            "/api/admin/providers/{id}/keys",
            get(list_provider_keys).post(add_provider_key),
        )
        .route(
            "/api/admin/providers/{id}/keys/{key_ref}",
            delete(remove_provider_key),
        )
        .route(
            "/api/admin/bots/{bot_id}/provider-key",
            get(read_bot_provider_key)
                .put(set_bot_provider_key)
                .delete(clear_bot_provider_key),
        )
}

// ---------------------------------------------------------------------------
// Authorization
// ---------------------------------------------------------------------------

/// Owner, admin or operator may read and write runtime configuration.
fn require_config_admin(principal: &Principal) -> Result<(), Response> {
    if principal.has_role(Role::Owner)
        || principal.has_role(Role::Admin)
        || principal.has_role(Role::Operator)
    {
        Ok(())
    } else {
        Err(crate::api_error(
            StatusCode::FORBIDDEN,
            "owner, admin or operator privileges are required to manage runtime configuration",
        ))
    }
}

// ---------------------------------------------------------------------------
// Section helpers
// ---------------------------------------------------------------------------

fn parse_section(raw: &str) -> Option<Section> {
    Section::ALL
        .into_iter()
        .find(|section| section.as_str() == raw)
}

fn section_names() -> String {
    Section::ALL
        .iter()
        .map(|section| section.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// One stored section, with secret-like fields replaced before serialization.
fn section_json(row: &RuntimeConfigRow) -> Value {
    json!({
        "section": row.section,
        "version": row.version,
        "source": row.source,
        "updated_at": row.updated_at,
        // Stored values are redacted on write; redact again on read so a
        // legacy or buggy writer can never leak a secret through this API.
        "value": redact_secrets_in_value(&row.value),
    })
}

fn conflict_response(section: &str, current_version: Option<i64>, detail: &str) -> Response {
    (
        StatusCode::CONFLICT,
        Json(json!({
            "detail": detail,
            "section": section,
            "current_version": current_version,
        })),
    )
        .into_response()
}

// ---------------------------------------------------------------------------
// /api/admin/config
// ---------------------------------------------------------------------------

async fn list_sections(State(state): State<AppState>, principal: Principal) -> Response {
    list_sections_with(&state.store, &principal).await
}

async fn list_sections_with(
    repository: &dyn RuntimeConfigRepository,
    principal: &Principal,
) -> Response {
    if let Err(response) = require_config_admin(principal) {
        return response;
    }
    let scope = crate::memory_owner_for_principal(principal);
    match repository.list_runtime_config(&scope).await {
        Ok(rows) => Json(json!({
            "sections": rows.iter().map(section_json).collect::<Vec<_>>(),
            "count": rows.len(),
        }))
        .into_response(),
        Err(error) => crate::phoenix_error(error),
    }
}

/// Request body for a section write. Deliberately not `Debug`: it carries
/// configuration values that may look like secrets.
#[derive(Deserialize)]
struct PutSectionBody {
    value: Value,
    #[serde(default)]
    expected_version: Option<i64>,
}

async fn put_section(
    State(state): State<AppState>,
    principal: Principal,
    Path(section): Path<String>,
    Json(body): Json<PutSectionBody>,
) -> Response {
    put_section_with(&state.store, &principal, &section, body).await
}

async fn put_section_with(
    repository: &dyn RuntimeConfigRepository,
    principal: &Principal,
    raw_section: &str,
    body: PutSectionBody,
) -> Response {
    if let Err(response) = require_config_admin(principal) {
        return response;
    }
    let Some(section) = parse_section(raw_section) else {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            format!(
                "unknown runtime config section `{raw_section}`; expected one of: {}",
                section_names()
            ),
        );
    };
    if !body.value.is_object() {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "runtime config value must be a JSON object",
        );
    }
    let scope = crate::memory_owner_for_principal(principal);
    let current = match repository
        .get_runtime_config(&scope, section.as_str())
        .await
    {
        Ok(current) => current,
        Err(error) => return crate::phoenix_error(error),
    };
    let current_version = current.as_ref().map(|row| row.version);
    if let Some(expected) = body.expected_version {
        if expected != current_version.unwrap_or(0) {
            return conflict_response(
                section.as_str(),
                current_version,
                &format!(
                    "runtime config `{section}` changed: expected version {expected}, current version is {}",
                    current_version.unwrap_or(0)
                ),
            );
        }
    }
    // Redact, but keep a value the caller already shows as `[REDACTED]`: the
    // editor got it from this API and writing it back would destroy the real
    // stored value.
    let redacted = redact_secrets_keeping_redacted(
        &body.value,
        current
            .as_ref()
            .map(|row| &row.value)
            .unwrap_or(&Value::Null),
    );
    let actor = principal.id.to_string();
    match repository
        .put_runtime_config(
            &scope,
            section.as_str(),
            &redacted,
            body.expected_version,
            ADMIN_SOURCE,
            &actor,
        )
        .await
    {
        Ok(row) => {
            let mut payload = section_json(&row);
            if let Some(object) = payload.as_object_mut() {
                object.insert("applied".to_string(), Value::Bool(false));
                object.insert("note".to_string(), Value::String(STORED_NOTE.to_string()));
            }
            Json(payload).into_response()
        }
        Err(PhoenixError::Conflict(detail)) => {
            // The repository rejected the write atomically; re-read only to
            // report the version the caller should retry against.
            let latest = repository
                .get_runtime_config(&scope, section.as_str())
                .await
                .ok()
                .flatten()
                .map(|row| row.version);
            conflict_response(section.as_str(), latest, &detail)
        }
        Err(error) => crate::phoenix_error(error),
    }
}

// ---------------------------------------------------------------------------
// /api/admin/config/reload
// ---------------------------------------------------------------------------

/// Reason reported when the host installed no reload hook.
///
/// Pinned by a test: the no-hook response is part of the admin contract and
/// must keep its exact shape when a hook is installed.
const NO_RELOAD_HOOK: &str =
    "no runtime-config reload hook is installed in this server composition";

async fn force_reload(
    principal: Principal,
    hook: Option<Extension<std::sync::Arc<dyn RuntimeConfigReload>>>,
) -> Response {
    force_reload_with(&principal, hook.map(|Extension(hook)| hook)).await
}

async fn force_reload_with(
    principal: &Principal,
    hook: Option<std::sync::Arc<dyn RuntimeConfigReload>>,
) -> Response {
    if let Err(response) = require_config_admin(principal) {
        return response;
    }
    let Some(hook) = hook else {
        return Json(json!({"applied": false, "reason": NO_RELOAD_HOOK})).into_response();
    };
    match hook.reload().await {
        Ok(version) => Json(json!({"applied": true, "version": version})).into_response(),
        Err(errors) => Json(json!({
            "applied": false,
            "rejected": errors
                .iter()
                .map(|error| json!({
                    "section": error.section.as_str(),
                    "reason": error.reason.as_str(),
                }))
                .collect::<Vec<_>>(),
        }))
        .into_response(),
    }
}

// ---------------------------------------------------------------------------
// /api/admin/providers/{id}/keys
// ---------------------------------------------------------------------------

/// The durable key store of this server: the same SurrealDB engine the owner
/// store uses. Provider keys are secrets, so they live in their own table -
/// never in `runtime_config`, whose values are redacted on write.
fn provider_key_store(state: &AppState) -> SurrealProviderKeyRepository {
    SurrealProviderKeyRepository::new(SurrealCoreStore::new(
        state.store.repositories().engine.clone(),
    ))
}

/// JSON metadata for one stored key: no field carries the value.
fn provider_key_metadata_json(metadata: &ProviderKeyMetadata) -> Value {
    json!({
        // `ref`/`added_at` are the names the frontend reads; the rest is the
        // explicit metadata and safe hints.
        "ref": metadata.name,
        "name": metadata.name,
        "provider": metadata.provider,
        "status": metadata.status,
        "added_at": metadata.created_at,
        "created_at": metadata.created_at,
        "updated_at": metadata.updated_at,
        "last4": metadata.last4,
        "fingerprint": metadata.fingerprint,
    })
}

/// The secret store's state, reported on every provider-key response. It is
/// `available` only because `ProviderKeyRepository` is now wired.
fn secret_store_status() -> Value {
    json!({
        "available": true,
        "repository": PROVIDER_KEY_STORE,
    })
}

fn provider_not_found_response(provider: &str, configured: &[String]) -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({
            "code": "provider_not_found",
            "provider": provider,
            "configured_providers": configured,
            "detail": format!("provider `{provider}` is not configured"),
        })),
    )
        .into_response()
}

fn provider_key_not_found_response(provider: &str, key_ref: &str) -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({
            "code": "provider_key_not_found",
            "provider": provider,
            "ref": key_ref,
            "detail": format!("provider key `{key_ref}` is not stored for provider `{provider}`"),
        })),
    )
        .into_response()
}

/// Reject an empty or unconfigured provider before touching the store.
fn require_known_provider(provider: &str, configured: &[String]) -> Result<(), Response> {
    if provider.trim().is_empty() {
        return Err(crate::api_error(
            StatusCode::BAD_REQUEST,
            "provider must be non-empty",
        ));
    }
    if !configured.iter().any(|known| known == provider) {
        return Err(provider_not_found_response(provider, configured));
    }
    Ok(())
}

/// Request body for a key write.
///
/// Deliberately not `Debug`: it carries key material. `deny_unknown_fields`
/// means an inline `name`/`provider` cannot smuggle extra fields in.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddProviderKeyBody {
    key: String,
}

const ADD_PROVIDER_KEY_BODY_DETAIL: &str = "the body must be a JSON object with `key` (the provider API key); the key is write-only and is never returned";

async fn list_provider_keys(
    State(state): State<AppState>,
    principal: Principal,
    Path(provider): Path<String>,
) -> Response {
    let keys = provider_key_store(&state);
    let providers = configured_provider_ids(&state);
    list_provider_keys_with(&keys, &providers, &principal, &provider).await
}

async fn list_provider_keys_with(
    keys: &dyn ProviderKeyRepository,
    providers: &[String],
    principal: &Principal,
    provider: &str,
) -> Response {
    if let Err(response) = require_config_admin(principal) {
        return response;
    }
    if let Err(response) = require_known_provider(provider, providers) {
        return response;
    }
    let owner = crate::memory_owner_for_principal(principal);
    match keys.list_provider_keys(&owner, provider).await {
        Ok(rows) => Json(json!({
            "provider": provider,
            "keys": rows.iter().map(provider_key_metadata_json).collect::<Vec<_>>(),
            "count": rows.len(),
            "secret_store": secret_store_status(),
        }))
        .into_response(),
        Err(error) => crate::phoenix_error(error),
    }
}

async fn add_provider_key(
    State(state): State<AppState>,
    principal: Principal,
    Path(provider): Path<String>,
    payload: Result<Json<AddProviderKeyBody>, JsonRejection>,
) -> Response {
    let Json(body) = match payload {
        Ok(payload) => payload,
        Err(_) => {
            // The rejection text is replaced: nothing from the submitted body
            // (which may contain a secret) is echoed.
            return crate::api_error(StatusCode::BAD_REQUEST, ADD_PROVIDER_KEY_BODY_DETAIL);
        }
    };
    let keys = provider_key_store(&state);
    let providers = configured_provider_ids(&state);
    add_provider_key_with(&keys, &providers, &principal, &provider, &body.key).await
}

async fn add_provider_key_with(
    keys: &dyn ProviderKeyRepository,
    providers: &[String],
    principal: &Principal,
    provider: &str,
    submitted: &str,
) -> Response {
    if let Err(response) = require_config_admin(principal) {
        return response;
    }
    if let Err(response) = require_known_provider(provider, providers) {
        return response;
    }
    if let Err(error) = validate_provider_key_secret(submitted) {
        return crate::phoenix_error(error);
    }
    let owner = crate::memory_owner_for_principal(principal);
    let name = provider_key_name(submitted);
    let secret = Secret::new(submitted.to_owned());
    match keys
        .set_provider_key(&owner, provider, &name, &secret)
        .await
    {
        // The receipt is ref/status only: the key is write-only.
        Ok(metadata) => Json(json!({
            "provider": metadata.provider,
            "ref": metadata.name,
            "status": metadata.status,
            "last4": metadata.last4,
        }))
        .into_response(),
        Err(error) => crate::phoenix_error(error),
    }
}

async fn remove_provider_key(
    State(state): State<AppState>,
    principal: Principal,
    Path((provider, key_ref)): Path<(String, String)>,
) -> Response {
    let keys = provider_key_store(&state);
    let providers = configured_provider_ids(&state);
    remove_provider_key_with(&keys, &providers, &principal, &provider, &key_ref).await
}

async fn remove_provider_key_with(
    keys: &dyn ProviderKeyRepository,
    providers: &[String],
    principal: &Principal,
    provider: &str,
    key_ref: &str,
) -> Response {
    if let Err(response) = require_config_admin(principal) {
        return response;
    }
    if let Err(response) = require_known_provider(provider, providers) {
        return response;
    }
    if let Err(error) = validate_provider_key_name(key_ref) {
        return crate::phoenix_error(error);
    }
    let owner = crate::memory_owner_for_principal(principal);
    match keys.delete_provider_key(&owner, provider, key_ref).await {
        Ok(true) => Json(json!({
            "removed": true,
            "provider": provider,
            "ref": key_ref,
        }))
        .into_response(),
        Ok(false) => provider_key_not_found_response(provider, key_ref),
        Err(error) => crate::phoenix_error(error),
    }
}

// ---------------------------------------------------------------------------
// /api/admin/bots/{bot_id}/provider-key
// ---------------------------------------------------------------------------

/// The bot metadata key that holds a provider key REFERENCE.
///
/// The value is `{"provider": "<configured provider id>", "key_ref": "<name>"}`
/// — a pointer to a configured secret, never the secret. Key material belongs
/// in the secret store (`phoenix_security::secret_source`), so this surface
/// only ever stores and returns the reference.
const PROVIDER_KEY_REF_METADATA: &str = "provider_key_ref";

/// Longest accepted reference name, in bytes.
const MAX_KEY_REF_BYTES: usize = 128;

/// Request body for a reference write.
///
/// There is deliberately no `key`/`secret` field: `deny_unknown_fields` makes
/// inline key material a rejection, and the handler replaces the rejection
/// text so nothing from the submitted body is echoed.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderKeyReferenceBody {
    provider: String,
    key_ref: String,
}

/// One stored reference: a provider id plus the configured secret's name.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ProviderKeyReference {
    provider: String,
    key_ref: String,
}

/// The reference payload: the pointer plus whether the pointed-at key
/// currently resolves in the provider-key store. Never the key itself.
fn provider_key_reference_payload(
    bot_id: &str,
    reference: Option<&ProviderKeyReference>,
    resolvable: bool,
) -> Value {
    match reference {
        Some(reference) => json!({
            "bot_id": bot_id,
            "state": "configured",
            "configured": true,
            "reference": {"provider": reference.provider, "key_ref": reference.key_ref},
            "resolvable": resolvable,
            "secret_store": secret_store_status(),
        }),
        None => json!({
            "bot_id": bot_id,
            "state": "not_configured",
            "configured": false,
            "reason": "no provider key reference is configured for this bot",
            "reference": Value::Null,
            "resolvable": false,
            "secret_store": secret_store_status(),
        }),
    }
}

fn bot_not_found_response(bot_id: &str) -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({
            "code": "bot_not_found",
            "bot_id": bot_id,
            "detail": format!("bot `{bot_id}` was not found"),
        })),
    )
        .into_response()
}

fn bot_metadata_conflict(detail: &str) -> Response {
    (
        StatusCode::CONFLICT,
        Json(json!({"code": "bot_metadata_invalid", "detail": detail})),
    )
        .into_response()
}

fn unknown_provider_response(provider: &str, configured: &[String]) -> Response {
    let known = if configured.is_empty() {
        "none are configured".to_string()
    } else {
        configured.join(", ")
    };
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({
            "code": "unknown_provider",
            "provider": provider,
            "configured_providers": configured,
            "detail": format!("provider `{provider}` is not configured; configured providers: {known}"),
        })),
    )
        .into_response()
}

/// The bot's metadata as a JSON object; a non-object or invalid blob is a 409.
fn metadata_object(raw: Option<&str>) -> Result<serde_json::Map<String, Value>, Response> {
    match raw {
        None => Ok(serde_json::Map::new()),
        Some(raw) => match serde_json::from_str::<Value>(raw) {
            Ok(Value::Object(object)) => Ok(object),
            Ok(_) => Err(bot_metadata_conflict("bot metadata is not a JSON object")),
            Err(error) => Err(bot_metadata_conflict(&format!(
                "bot metadata is invalid JSON: {error}"
            ))),
        },
    }
}

/// The stored reference, typed "not configured" when absent.
///
/// A present-but-malformed value is a 409, never silently treated as unset.
fn stored_reference(
    metadata: &serde_json::Map<String, Value>,
) -> Result<Option<ProviderKeyReference>, Response> {
    let Some(value) = metadata.get(PROVIDER_KEY_REF_METADATA) else {
        return Ok(None);
    };
    let provider = value
        .get("provider")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|provider| !provider.is_empty());
    let key_ref = value
        .get("key_ref")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|key_ref| !key_ref.is_empty());
    match (provider, key_ref) {
        (Some(provider), Some(key_ref)) => Ok(Some(ProviderKeyReference {
            provider: provider.to_string(),
            key_ref: key_ref.to_string(),
        })),
        _ => Err(bot_metadata_conflict(&format!(
            "bot metadata `{PROVIDER_KEY_REF_METADATA}` must hold non-empty `provider` and `key_ref` strings"
        ))),
    }
}

fn validate_key_ref(key_ref: &str) -> Result<(), String> {
    if key_ref.is_empty() {
        return Err("key_ref must name the configured secret and must not be empty".into());
    }
    if key_ref.len() > MAX_KEY_REF_BYTES {
        return Err(format!("key_ref must be at most {MAX_KEY_REF_BYTES} bytes"));
    }
    if key_ref.chars().any(char::is_control) {
        return Err("key_ref must not contain control characters".into());
    }
    Ok(())
}

/// Provider ids the runtime configuration serves, snapshot first (which
/// includes the boot providers until the model catalog is fully migrated).
fn configured_provider_ids(state: &AppState) -> Vec<String> {
    state
        .runtime_config
        .view()
        .providers()
        .map(|providers| {
            providers
                .providers
                .iter()
                .map(|provider| provider.id.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// Whether the referenced key exists in the store. Only existence is read:
/// the secret value is never resolved on a reference surface.
async fn reference_resolves(
    keys: &dyn ProviderKeyRepository,
    owner: &str,
    reference: Option<&ProviderKeyReference>,
) -> Result<bool, Response> {
    let Some(reference) = reference else {
        return Ok(false);
    };
    keys.has_provider_key(owner, &reference.provider, &reference.key_ref)
        .await
        .map_err(crate::phoenix_error)
}

async fn read_provider_key_reference(
    bots: &dyn BotRepository,
    keys: &dyn ProviderKeyRepository,
    owner: &str,
    bot_id: &str,
) -> Response {
    let bot = match bots.get_bot(bot_id).await {
        Ok(Some(bot)) => bot,
        Ok(None) => return bot_not_found_response(bot_id),
        Err(error) => return crate::phoenix_error(error),
    };
    let reference = match metadata_object(bot.metadata.as_deref())
        .and_then(|metadata| stored_reference(&metadata))
    {
        Ok(reference) => reference,
        Err(response) => return response,
    };
    let resolvable = match reference_resolves(keys, owner, reference.as_ref()).await {
        Ok(resolvable) => resolvable,
        Err(response) => return response,
    };
    Json(provider_key_reference_payload(
        &bot.id,
        reference.as_ref(),
        resolvable,
    ))
    .into_response()
}

async fn set_provider_key_reference(
    bots: &dyn BotRepository,
    keys: &dyn ProviderKeyRepository,
    owner: &str,
    providers: &[String],
    bot_id: &str,
    body: &ProviderKeyReferenceBody,
    actor: &str,
) -> Response {
    let bot = match bots.get_bot(bot_id).await {
        Ok(Some(bot)) => bot,
        Ok(None) => return bot_not_found_response(bot_id),
        Err(error) => return crate::phoenix_error(error),
    };
    let provider = body.provider.trim();
    let key_ref = body.key_ref.trim();
    if provider.is_empty() {
        return crate::api_error(StatusCode::BAD_REQUEST, "provider must be non-empty");
    }
    if !providers.iter().any(|known| known == provider) {
        return unknown_provider_response(provider, providers);
    }
    if let Err(detail) = validate_key_ref(key_ref) {
        return crate::api_error(StatusCode::BAD_REQUEST, detail);
    }
    let mut metadata = match metadata_object(bot.metadata.as_deref()) {
        Ok(metadata) => metadata,
        Err(response) => return response,
    };
    metadata.insert(
        PROVIDER_KEY_REF_METADATA.to_string(),
        json!({"provider": provider, "key_ref": key_ref}),
    );
    let patch = BotPatch {
        metadata: Some(Value::Object(metadata)),
        ..BotPatch::default()
    };
    match bots.patch_bot(bot_id, patch, actor).await {
        Ok(updated) => {
            match metadata_object(updated.metadata.as_deref())
                .and_then(|metadata| stored_reference(&metadata))
            {
                Ok(reference) => {
                    let resolvable = match reference_resolves(keys, owner, reference.as_ref()).await
                    {
                        Ok(resolvable) => resolvable,
                        Err(response) => return response,
                    };
                    Json(provider_key_reference_payload(
                        &updated.id,
                        reference.as_ref(),
                        resolvable,
                    ))
                    .into_response()
                }
                Err(response) => response,
            }
        }
        Err(error) => crate::phoenix_error(error),
    }
}

async fn clear_provider_key_reference(
    bots: &dyn BotRepository,
    bot_id: &str,
    actor: &str,
) -> Response {
    let bot = match bots.get_bot(bot_id).await {
        Ok(Some(bot)) => bot,
        Ok(None) => return bot_not_found_response(bot_id),
        Err(error) => return crate::phoenix_error(error),
    };
    let mut metadata = match metadata_object(bot.metadata.as_deref()) {
        Ok(metadata) => metadata,
        Err(response) => return response,
    };
    let removed = metadata.remove(PROVIDER_KEY_REF_METADATA).is_some();
    let stored = if removed {
        let patch = BotPatch {
            metadata: Some(Value::Object(metadata)),
            ..BotPatch::default()
        };
        match bots.patch_bot(bot_id, patch, actor).await {
            Ok(updated) => updated,
            Err(error) => return crate::phoenix_error(error),
        }
    } else {
        bot
    };
    let reference = match metadata_object(stored.metadata.as_deref())
        .and_then(|metadata| stored_reference(&metadata))
    {
        Ok(reference) => reference,
        Err(response) => return response,
    };
    let mut payload = provider_key_reference_payload(&stored.id, reference.as_ref(), false);
    if let Some(object) = payload.as_object_mut() {
        object.insert("cleared".to_string(), Value::Bool(removed));
    }
    Json(payload).into_response()
}

async fn read_bot_provider_key(
    State(state): State<AppState>,
    principal: Principal,
    Path(bot_id): Path<String>,
) -> Response {
    if let Err(response) = require_config_admin(&principal) {
        return response;
    }
    let owner = crate::memory_owner_for_principal(&principal);
    let bots = state.bots().scoped_to(&owner);
    let keys = provider_key_store(&state);
    read_provider_key_reference(bots.as_ref(), &keys, &owner, &bot_id).await
}

async fn set_bot_provider_key(
    State(state): State<AppState>,
    principal: Principal,
    Path(bot_id): Path<String>,
    payload: Result<Json<ProviderKeyReferenceBody>, JsonRejection>,
) -> Response {
    if let Err(response) = require_config_admin(&principal) {
        return response;
    }
    let Json(body) = match payload {
        Ok(payload) => payload,
        Err(_) => {
            return crate::api_error(
                StatusCode::BAD_REQUEST,
                "the body must be a JSON object with `provider` (a configured provider id) and `key_ref` (the name of the configured secret); key material is never accepted here",
            )
        }
    };
    let owner = crate::memory_owner_for_principal(&principal);
    let bots = state.bots().scoped_to(&owner);
    let keys = provider_key_store(&state);
    let providers = configured_provider_ids(&state);
    set_provider_key_reference(
        bots.as_ref(),
        &keys,
        &owner,
        &providers,
        &bot_id,
        &body,
        &principal.id.to_string(),
    )
    .await
}

async fn clear_bot_provider_key(
    State(state): State<AppState>,
    principal: Principal,
    Path(bot_id): Path<String>,
) -> Response {
    if let Err(response) = require_config_admin(&principal) {
        return response;
    }
    let owner = crate::memory_owner_for_principal(&principal);
    let bots = state.bots().scoped_to(&owner);
    clear_provider_key_reference(bots.as_ref(), &bot_id, &principal.id.to_string()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use phoenix_config::runtime_config::SectionError;
    use phoenix_security::identity::UserId;
    use phoenix_storage_surrealdb::{
        provider_key_fingerprint, provider_key_last4, RuntimeConfigAuditRow,
        PROVIDER_KEY_MAX_BYTES, REDACTED_SECRET,
    };

    fn owner() -> Principal {
        Principal::user(UserId::new(), "owner@example.invalid", [Role::Owner].into())
    }

    fn viewer() -> Principal {
        Principal::user(
            UserId::new(),
            "viewer@example.invalid",
            [Role::Viewer].into(),
        )
    }

    fn row(scope: &str, section: &str, value: Value, version: i64) -> RuntimeConfigRow {
        RuntimeConfigRow {
            record_id: format!("{scope}:{section}"),
            owner_id: scope.to_string(),
            section: section.to_string(),
            value,
            version,
            source: "file".to_string(),
            updated_at: "2026-12-06T00:00:00Z".to_string(),
        }
    }

    /// Contract-compatible in-memory store. Tests never open a database: the
    /// repository contract is the only surface the route logic uses.
    #[derive(Default)]
    struct FakeRuntimeConfigRepository {
        rows: Mutex<BTreeMap<String, RuntimeConfigRow>>,
        writes: Mutex<Vec<String>>,
    }

    impl FakeRuntimeConfigRepository {
        fn stored(&self, scope: &str, section: &str) -> Option<RuntimeConfigRow> {
            self.rows
                .lock()
                .unwrap()
                .get(&format!("{scope}:{section}"))
                .cloned()
        }

        fn write_count(&self) -> usize {
            self.writes.lock().unwrap().len()
        }
    }

    #[async_trait]
    impl RuntimeConfigRepository for FakeRuntimeConfigRepository {
        async fn list_runtime_config(
            &self,
            scope: &str,
        ) -> phoenix_core::Result<Vec<RuntimeConfigRow>> {
            Ok(self
                .rows
                .lock()
                .unwrap()
                .values()
                .filter(|row| row.owner_id == scope)
                .cloned()
                .collect())
        }

        async fn get_runtime_config(
            &self,
            scope: &str,
            section: &str,
        ) -> phoenix_core::Result<Option<RuntimeConfigRow>> {
            Ok(self.stored(scope, section))
        }

        async fn put_runtime_config(
            &self,
            scope: &str,
            section: &str,
            value: &Value,
            expected_version: Option<i64>,
            source: &str,
            actor: &str,
        ) -> phoenix_core::Result<RuntimeConfigRow> {
            if !value.is_object() {
                return Err(PhoenixError::Invalid(
                    "runtime config values must be JSON objects".to_string(),
                ));
            }
            let mut rows = self.rows.lock().unwrap();
            let key = format!("{scope}:{section}");
            let current = rows.get(&key).map(|row| row.version).unwrap_or(0);
            if let Some(expected) = expected_version {
                if expected != current {
                    return Err(PhoenixError::Conflict(format!(
                        "runtime config `{section}` changed: expected version {expected}"
                    )));
                }
            }
            let stored = RuntimeConfigRow {
                record_id: key.clone(),
                owner_id: scope.to_string(),
                section: section.to_string(),
                value: value.clone(),
                version: current + 1,
                source: source.to_string(),
                updated_at: "2026-12-06T00:00:00Z".to_string(),
            };
            rows.insert(key, stored.clone());
            self.writes
                .lock()
                .unwrap()
                .push(format!("{section}@{} by {actor}", stored.version));
            Ok(stored)
        }

        async fn append_config_audit(
            &self,
            _entry: &RuntimeConfigAuditRow,
        ) -> phoenix_core::Result<()> {
            Ok(())
        }

        async fn list_config_audit(
            &self,
            _scope: &str,
            _limit: usize,
        ) -> phoenix_core::Result<Vec<RuntimeConfigAuditRow>> {
            Ok(Vec::new())
        }
    }

    /// Read the response body once; the JSON and raw-text helpers below share
    /// this so the size cap and read error handling cannot drift.
    async fn body_bytes(response: Response) -> (StatusCode, Vec<u8>) {
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .expect("response body");
        (status, bytes.to_vec())
    }

    async fn body_json(response: Response) -> (StatusCode, Value) {
        let (status, bytes) = body_bytes(response).await;
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[test]
    fn every_runtime_section_name_is_accepted_and_others_are_not() {
        for section in Section::ALL {
            assert_eq!(parse_section(section.as_str()), Some(section));
        }
        assert_eq!(parse_section("Models"), None);
        assert_eq!(parse_section(""), None);
    }

    #[tokio::test]
    async fn expected_version_zero_matches_a_section_that_does_not_exist_yet() {
        let repository = FakeRuntimeConfigRepository::default();
        let principal = owner();
        let created = put_section_with(
            &repository,
            &principal,
            "workspace_settings",
            PutSectionBody {
                value: json!({"theme": "dark"}),
                expected_version: Some(0),
            },
        )
        .await;
        assert_eq!(created.status(), StatusCode::OK);

        let stale = put_section_with(
            &repository,
            &principal,
            "workspace_settings",
            PutSectionBody {
                value: json!({"theme": "light"}),
                expected_version: Some(0),
            },
        )
        .await;
        assert_eq!(stale.status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn list_redacts_secret_like_values_even_for_unredacted_rows() {
        let repository = FakeRuntimeConfigRepository::default();
        let principal = owner();
        let scope = crate::memory_owner_for_principal(&principal);
        repository.rows.lock().unwrap().insert(
            format!("{scope}:providers"),
            row(
                &scope,
                "providers",
                json!({"model": "m", "api_key": "sk-live-123", "nested": {"token": "tok-456"}}),
                3,
            ),
        );

        let response = list_sections_with(&repository, &principal).await;
        let (status, body) = body_json(response).await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["count"], 1);
        assert_eq!(body["sections"][0]["section"], "providers");
        assert_eq!(body["sections"][0]["version"], 3);
        assert_eq!(body["sections"][0]["source"], "file");
        assert_eq!(body["sections"][0]["updated_at"], "2026-12-06T00:00:00Z");
        assert_eq!(body["sections"][0]["value"]["api_key"], REDACTED_SECRET);
        assert_eq!(
            body["sections"][0]["value"]["nested"]["token"],
            REDACTED_SECRET
        );
        assert_eq!(body["sections"][0]["value"]["model"], "m");
        let text = body.to_string();
        assert!(!text.contains("sk-live-123"), "{text}");
        assert!(!text.contains("tok-456"), "{text}");
    }

    #[tokio::test]
    async fn put_redacts_secrets_before_storing_and_in_the_response() {
        let repository = FakeRuntimeConfigRepository::default();
        let principal = owner();
        let response = put_section_with(
            &repository,
            &principal,
            "model_catalog",
            PutSectionBody {
                value: json!({"api_key": "sk-live-123", "enabled": true}),
                expected_version: None,
            },
        )
        .await;
        let (status, body) = body_json(response).await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["section"], "model_catalog");
        assert_eq!(body["version"], 1);
        assert_eq!(body["source"], ADMIN_SOURCE);
        assert_eq!(body["applied"], false);
        assert_eq!(body["value"]["api_key"], REDACTED_SECRET);
        assert_eq!(body["value"]["enabled"], true);
        assert!(!body.to_string().contains("sk-live-123"));

        let stored = repository
            .stored(
                &crate::memory_owner_for_principal(&principal),
                "model_catalog",
            )
            .expect("row was stored");
        assert_eq!(stored.value["api_key"], REDACTED_SECRET);
        assert!(!stored.value.to_string().contains("sk-live-123"));
    }

    #[tokio::test]
    async fn token_measurements_round_trip_unchanged() {
        let repository = FakeRuntimeConfigRepository::default();
        let principal = owner();
        let response = put_section_with(
            &repository,
            &principal,
            "model_catalog",
            PutSectionBody {
                value: json!({
                    "max_tokens": 4096,
                    "max_output_tokens": 8192,
                    "token_budget": 100_000,
                    "tokenizer": "cl100k_base",
                    "access_token": "tok-live-123",
                }),
                expected_version: None,
            },
        )
        .await;
        let (status, body) = body_json(response).await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["value"]["max_tokens"], 4096);
        assert_eq!(body["value"]["max_output_tokens"], 8192);
        assert_eq!(body["value"]["token_budget"], 100_000);
        assert_eq!(body["value"]["tokenizer"], "cl100k_base");
        // A token credential is still redacted.
        assert_eq!(body["value"]["access_token"], REDACTED_SECRET);
        assert!(!body.to_string().contains("tok-live-123"));

        let stored = repository
            .stored(
                &crate::memory_owner_for_principal(&principal),
                "model_catalog",
            )
            .expect("row was stored");
        assert_eq!(stored.value["max_tokens"], 4096);
        assert_eq!(stored.value["max_output_tokens"], 8192);
        assert_eq!(stored.value["token_budget"], 100_000);
        assert_eq!(stored.value["tokenizer"], "cl100k_base");
        assert_eq!(stored.value["access_token"], REDACTED_SECRET);
    }

    #[tokio::test]
    async fn a_redacted_placeholder_never_overwrites_the_stored_value() {
        let repository = FakeRuntimeConfigRepository::default();
        let principal = owner();
        let scope = crate::memory_owner_for_principal(&principal);
        // A row written before redaction: the real credential is still there.
        repository.rows.lock().unwrap().insert(
            format!("{scope}:model_catalog"),
            row(
                &scope,
                "model_catalog",
                json!({"api_key": "sk-legacy", "max_tokens": 10}),
                1,
            ),
        );

        let response = put_section_with(
            &repository,
            &principal,
            "model_catalog",
            PutSectionBody {
                value: json!({
                    "api_key": REDACTED_SECRET,
                    "max_tokens": 20,
                    "note": REDACTED_SECRET,
                }),
                expected_version: Some(1),
            },
        )
        .await;
        let (status, body) = body_json(response).await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["value"]["max_tokens"], 20);
        assert_eq!(body["value"]["api_key"], REDACTED_SECRET);
        // A placeholder with nothing stored behind it is dropped, not stored.
        assert!(body["value"].get("note").is_none(), "{body}");

        let stored = repository
            .stored(&scope, "model_catalog")
            .expect("row was stored");
        assert_eq!(
            stored.value["api_key"], "sk-legacy",
            "the placeholder kept the stored credential"
        );
        assert_eq!(stored.value["max_tokens"], 20);
        assert!(stored.value.get("note").is_none(), "{}", stored.value);
    }

    #[tokio::test]
    async fn stale_expected_version_is_a_409_with_no_write() {
        let repository = FakeRuntimeConfigRepository::default();
        let principal = owner();
        let first = put_section_with(
            &repository,
            &principal,
            "model_catalog",
            PutSectionBody {
                value: json!({"default": "m1"}),
                expected_version: None,
            },
        )
        .await;
        assert_eq!(first.status(), StatusCode::OK);
        assert_eq!(repository.write_count(), 1);

        let stale = put_section_with(
            &repository,
            &principal,
            "model_catalog",
            PutSectionBody {
                value: json!({"default": "m2"}),
                expected_version: Some(99),
            },
        )
        .await;
        let (status, body) = body_json(stale).await;

        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["section"], "model_catalog");
        assert_eq!(body["current_version"], 1);
        assert_eq!(repository.write_count(), 1);
        let stored = repository
            .stored(
                &crate::memory_owner_for_principal(&principal),
                "model_catalog",
            )
            .expect("row was stored");
        assert_eq!(stored.value["default"], "m1");
    }

    #[tokio::test]
    async fn unknown_section_and_non_object_value_are_400_without_writing() {
        let repository = FakeRuntimeConfigRepository::default();
        let principal = owner();

        let unknown = put_section_with(
            &repository,
            &principal,
            "not-a-section",
            PutSectionBody {
                value: json!({}),
                expected_version: None,
            },
        )
        .await;
        let (status, body) = body_json(unknown).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["detail"].as_str().unwrap().contains("model_catalog"));

        let scalar = put_section_with(
            &repository,
            &principal,
            "model_catalog",
            PutSectionBody {
                value: json!("sk-live-123"),
                expected_version: None,
            },
        )
        .await;
        let (status, body) = body_json(scalar).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(
            body["detail"]
                .as_str()
                .unwrap()
                .contains("must be a JSON object"),
            "the scalar case must reach the shape check, not the section check: {body}"
        );
        assert!(!body.to_string().contains("sk-live-123"));

        assert_eq!(repository.write_count(), 0);
    }

    #[tokio::test]
    async fn viewers_cannot_read_or_write_runtime_config() {
        let repository = FakeRuntimeConfigRepository::default();
        let principal = viewer();

        assert_eq!(
            list_sections_with(&repository, &principal).await.status(),
            StatusCode::FORBIDDEN
        );
        let write = put_section_with(
            &repository,
            &principal,
            "models",
            PutSectionBody {
                value: json!({}),
                expected_version: None,
            },
        )
        .await;
        assert_eq!(write.status(), StatusCode::FORBIDDEN);
        assert_eq!(repository.write_count(), 0);
    }

    struct StubReload {
        outcome: Result<u64, Vec<SectionError>>,
    }

    #[async_trait]
    impl RuntimeConfigReload for StubReload {
        async fn reload(&self) -> Result<u64, Vec<SectionError>> {
            self.outcome.clone()
        }
    }

    /// Raw response text, so the no-hook contract can be pinned byte-for-byte.
    async fn body_text(response: Response) -> (StatusCode, String) {
        let (status, bytes) = body_bytes(response).await;
        (
            status,
            String::from_utf8(bytes).expect("utf-8 response body"),
        )
    }

    #[tokio::test]
    async fn reload_with_a_hook_reports_the_published_version() {
        let hook: Arc<dyn RuntimeConfigReload> = Arc::new(StubReload { outcome: Ok(7) });
        let (status, body) = body_json(force_reload(owner(), Some(Extension(hook))).await).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["applied"], true);
        assert_eq!(body["version"], 7);
    }

    #[tokio::test]
    async fn reload_with_a_rejecting_hook_names_each_section_and_reason() {
        let hook: Arc<dyn RuntimeConfigReload> = Arc::new(StubReload {
            outcome: Err(vec![SectionError {
                section: Section::ModelCatalog,
                reason: "bad model".to_string(),
            }]),
        });
        let (status, body) = body_json(force_reload(owner(), Some(Extension(hook))).await).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["applied"], false);
        let rejected = body["rejected"].as_array().expect("rejected list");
        assert_eq!(rejected.len(), 1, "{body}");
        assert_eq!(rejected[0]["section"], "model_catalog");
        assert_eq!(rejected[0]["reason"], "bad model");
    }

    #[tokio::test]
    async fn reload_without_a_hook_keeps_the_not_applied_response_verbatim() {
        let (status, body) = body_text(force_reload(owner(), None).await).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body,
            r#"{"applied":false,"reason":"no runtime-config reload hook is installed in this server composition"}"#
        );
    }

    /// Contract-compatible in-memory key store for route tests. It keeps the
    /// value so a test can prove the route actually wrote it, but it stores no
    /// `Debug` and no route ever receives the value back.
    #[derive(Default)]
    struct FakeProviderKeyRepository {
        rows: Mutex<BTreeMap<(String, String, String), String>>,
    }

    impl FakeProviderKeyRepository {
        fn stored(&self, owner: &str, provider: &str, name: &str) -> Option<String> {
            self.rows
                .lock()
                .unwrap()
                .get(&(owner.to_string(), provider.to_string(), name.to_string()))
                .cloned()
        }

        fn is_empty(&self) -> bool {
            self.rows.lock().unwrap().is_empty()
        }
    }

    fn metadata(provider: &str, name: &str, secret: &str) -> ProviderKeyMetadata {
        ProviderKeyMetadata {
            provider: provider.to_string(),
            name: name.to_string(),
            status: "active".to_string(),
            last4: provider_key_last4(secret),
            fingerprint: provider_key_fingerprint(secret),
            created_at: "2026-12-20T00:00:00Z".to_string(),
            updated_at: "2026-12-20T00:00:00Z".to_string(),
        }
    }

    #[async_trait]
    impl ProviderKeyRepository for FakeProviderKeyRepository {
        async fn set_provider_key(
            &self,
            owner_id: &str,
            provider: &str,
            name: &str,
            secret: &Secret,
        ) -> phoenix_core::Result<ProviderKeyMetadata> {
            let exposed = secret.expose_secret().to_string();
            self.rows.lock().unwrap().insert(
                (owner_id.to_string(), provider.to_string(), name.to_string()),
                exposed.clone(),
            );
            Ok(metadata(provider, name, &exposed))
        }

        async fn get_provider_key(
            &self,
            owner_id: &str,
            provider: &str,
            name: &str,
        ) -> phoenix_core::Result<Option<Secret>> {
            Ok(self.stored(owner_id, provider, name).map(Secret::new))
        }

        async fn list_provider_keys(
            &self,
            owner_id: &str,
            provider: &str,
        ) -> phoenix_core::Result<Vec<ProviderKeyMetadata>> {
            let rows = self.rows.lock().unwrap();
            Ok(rows
                .iter()
                .filter(|((owner, row_provider, _), _)| {
                    owner == owner_id && row_provider == provider
                })
                .map(|((_, row_provider, name), secret)| metadata(row_provider, name, secret))
                .collect())
        }

        async fn delete_provider_key(
            &self,
            owner_id: &str,
            provider: &str,
            name: &str,
        ) -> phoenix_core::Result<bool> {
            Ok(self
                .rows
                .lock()
                .unwrap()
                .remove(&(owner_id.to_string(), provider.to_string(), name.to_string()))
                .is_some())
        }
    }

    /// Negative first: no receipt, list, delete answer or metadata hint may
    /// echo the stored secret, while the value is really written.
    #[tokio::test]
    async fn provider_key_routes_never_echo_a_stored_secret() {
        let keys = FakeProviderKeyRepository::default();
        let providers = vec!["openai".to_string()];
        let principal = owner();
        let owner_scope = crate::memory_owner_for_principal(&principal);
        let secret = "sk-live-abcdef-9876";

        let (status, body) =
            body_json(add_provider_key_with(&keys, &providers, &principal, "openai", secret).await)
                .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let reference = body["ref"].as_str().expect("receipt ref").to_string();
        assert_eq!(body["status"], "active");
        assert_eq!(body["last4"], "9876");
        assert!(
            !body.to_string().contains(secret),
            "the receipt must not echo the key: {body}"
        );
        assert!(
            keys.stored(&owner_scope, "openai", &reference)
                .is_some_and(|stored| stored == secret),
            "the submitted key must actually be stored"
        );

        let (status, body) =
            body_json(list_provider_keys_with(&keys, &providers, &principal, "openai").await).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["count"], 1);
        assert_eq!(body["keys"][0]["ref"], reference);
        assert_eq!(body["keys"][0]["last4"], "9876");
        assert_eq!(body["secret_store"]["available"], true);
        assert!(
            !body.to_string().contains(secret),
            "the list must not echo the key: {body}"
        );

        let (status, body) = body_json(
            remove_provider_key_with(&keys, &providers, &principal, "openai", &reference).await,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["removed"], true);
        assert!(!body.to_string().contains(secret));

        let (_, body) =
            body_json(list_provider_keys_with(&keys, &providers, &principal, "openai").await).await;
        assert_eq!(body["count"], 0, "the delete must remove the row");
    }

    #[tokio::test]
    async fn a_provider_key_of_one_owner_is_not_visible_to_another() {
        let keys = FakeProviderKeyRepository::default();
        let providers = vec!["openai".to_string()];
        let first = owner();
        let second = owner();
        assert_ne!(
            crate::memory_owner_for_principal(&first),
            crate::memory_owner_for_principal(&second)
        );

        let (status, body) = body_json(
            add_provider_key_with(&keys, &providers, &first, "openai", "sk-owner-a-1234").await,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let reference = body["ref"].as_str().unwrap().to_string();

        let (_, body) =
            body_json(list_provider_keys_with(&keys, &providers, &second, "openai").await).await;
        assert_eq!(
            body["count"], 0,
            "the second owner must not see the key: {body}"
        );

        let (status, body) = body_json(
            remove_provider_key_with(&keys, &providers, &second, "openai", &reference).await,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

        let (_, body) =
            body_json(list_provider_keys_with(&keys, &providers, &first, "openai").await).await;
        assert_eq!(body["count"], 1);
    }

    #[tokio::test]
    async fn unknown_provider_and_key_name_are_typed_404s() {
        let keys = FakeProviderKeyRepository::default();
        let providers = vec!["openai".to_string()];
        let principal = owner();

        let (status, body) =
            body_json(list_provider_keys_with(&keys, &providers, &principal, "unknown").await)
                .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["code"], "provider_not_found");

        let (status, body) = body_json(
            remove_provider_key_with(&keys, &providers, &principal, "openai", "missing").await,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["code"], "provider_key_not_found");
        assert_eq!(body["ref"], "missing");
    }

    #[tokio::test]
    async fn invalid_key_input_is_a_400_without_writing() {
        let keys = FakeProviderKeyRepository::default();
        let providers = vec!["openai".to_string()];
        let principal = owner();

        for submitted in ["", "   ", "sk-live-secret\n-tail"] {
            let (status, body) = body_json(
                add_provider_key_with(&keys, &providers, &principal, "openai", submitted).await,
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
            assert!(!body.to_string().contains("sk-live-secret"), "{body}");
        }
        let oversized = "x".repeat(PROVIDER_KEY_MAX_BYTES + 1);
        let (status, _) = body_json(
            add_provider_key_with(&keys, &providers, &principal, "openai", &oversized).await,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(keys.is_empty());
    }

    #[tokio::test]
    async fn viewers_cannot_manage_provider_keys() {
        let keys = FakeProviderKeyRepository::default();
        let providers = vec!["openai".to_string()];
        let principal = viewer();

        let list =
            body_json(list_provider_keys_with(&keys, &providers, &principal, "openai").await).await;
        assert_eq!(list.0, StatusCode::FORBIDDEN);
        let add = body_json(
            add_provider_key_with(&keys, &providers, &principal, "openai", "sk-x-1234").await,
        )
        .await;
        assert_eq!(add.0, StatusCode::FORBIDDEN);
        let remove = body_json(
            remove_provider_key_with(&keys, &providers, &principal, "openai", "key-1").await,
        )
        .await;
        assert_eq!(remove.0, StatusCode::FORBIDDEN);
        assert!(keys.is_empty());
    }

    // -----------------------------------------------------------------------
    // Per-bot provider key REFERENCE: DB-backed route tests.
    //
    // The reference is bot metadata (`provider_key_ref`) pointing at a
    // configured provider and secret NAME. These tests drive the real app over
    // an isolated external SurrealDB database (Run-IsolatedDbTests.ps1); there
    // is no embedded engine and no fake repository.
    // -----------------------------------------------------------------------

    struct ProviderKeyFixture {
        app: axum::Router,
        repositories: phoenix_storage_surrealdb::SurrealRepositories,
        database: String,
    }

    impl ProviderKeyFixture {
        async fn open() -> Self {
            let surreal = phoenix_storage_surrealdb::SurrealConfig::isolated_for_tests().expect(
                "an isolated external SurrealDB test store is required; \
                 run through powershell/tests/Run-IsolatedDbTests.ps1",
            );
            let database = surreal.database.clone();
            let repositories = phoenix_storage_surrealdb::SurrealRepositories::open(
                &surreal,
                phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
            )
            .await
            .expect("open the isolated external database");
            let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
            let config = phoenix_config::Config {
                providers: vec![phoenix_config::ProviderConfig {
                    id: "openai".into(),
                    enabled: true,
                    base_url: "http://127.0.0.1:1/v1".into(),
                    ..Default::default()
                }],
                ..Default::default()
            };
            let models =
                phoenix_models::build_router(&config, None, None).expect("build the model router");
            let tools =
                phoenix_tools::ToolRegistry::new(&[], true, &[]).expect("empty tool registry");
            let app = crate::router_with_extras(
                store,
                config,
                models,
                tools,
                Vec::new(),
                crate::Extras::default(),
            );
            Self {
                app,
                repositories,
                database,
            }
        }

        async fn cleanup(self) {
            self.repositories
                .engine
                .remove_database(&self.database)
                .await
                .expect("remove isolated test database");
        }

        async fn create_bot(&self, name: &str) -> String {
            let (status, body) = send(
                &self.app,
                "POST",
                "/api/bots",
                Some(json!({"name": name, "role": "general"})),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::CREATED,
                "bot {name} must be created: {body}"
            );
            body["data"]["id"]
                .as_str()
                .expect("created bot id")
                .to_string()
        }

        async fn bot_metadata(&self, bot_id: &str) -> String {
            self.repositories
                .bots
                .get_bot(bot_id)
                .await
                .expect("read the bot")
                .and_then(|bot| bot.metadata)
                .unwrap_or_default()
        }
    }

    async fn send(
        app: &axum::Router,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        use tower::ServiceExt as _;
        let mut builder = axum::http::Request::builder().method(method).uri(path);
        let body = match body {
            Some(body) => {
                builder = builder.header(axum::http::header::CONTENT_TYPE, "application/json");
                axum::body::Body::from(body.to_string())
            }
            None => axum::body::Body::empty(),
        };
        let response = app
            .clone()
            .oneshot(builder.body(body).expect("valid request"))
            .await
            .expect("router responded");
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .expect("response body");
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    fn reference_path(bot_id: &str) -> String {
        format!("/api/admin/bots/{bot_id}/provider-key")
    }

    /// Negative first: A's reference is never visible through B.
    #[tokio::test]
    async fn provider_key_reference_of_one_bot_never_resolves_for_another() {
        let fixture = ProviderKeyFixture::open().await;
        let a = fixture.create_bot("key-alpha").await;
        let b = fixture.create_bot("key-beta").await;

        let (status, body) = send(
            &fixture.app,
            "PUT",
            &reference_path(&a),
            Some(json!({"provider": "openai", "key_ref": "prod-key-1"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["configured"], true, "{body}");
        assert_eq!(
            body["reference"],
            json!({"provider": "openai", "key_ref": "prod-key-1"})
        );

        let (status, body) = send(&fixture.app, "GET", &reference_path(&b), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body["configured"], false,
            "B must not see A's reference: {body}"
        );
        assert_eq!(body["state"], "not_configured");
        assert_eq!(body["reference"], Value::Null);
        assert!(
            !fixture.bot_metadata(&b).await.contains("prod-key-1"),
            "B's stored metadata must not carry A's reference"
        );

        let (status, body) = send(&fixture.app, "GET", &reference_path(&a), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body["configured"], true,
            "A's own reference must resolve on a fresh read: {body}"
        );
        assert_eq!(body["reference"]["key_ref"], "prod-key-1");

        fixture.cleanup().await;
    }

    /// Unknown provider -> typed 422 naming it, and nothing is persisted.
    #[tokio::test]
    async fn an_unknown_provider_is_refused_with_a_typed_422_naming_it() {
        let fixture = ProviderKeyFixture::open().await;
        let a = fixture.create_bot("key-unknown-provider").await;

        let (status, body) = send(
            &fixture.app,
            "PUT",
            &reference_path(&a),
            Some(json!({"provider": "not-a-provider", "key_ref": "prod"})),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["code"], "unknown_provider");
        assert_eq!(body["provider"], "not-a-provider");
        assert!(
            body["detail"].as_str().unwrap().contains("not-a-provider"),
            "the refusal must name the provider: {body}"
        );

        let (status, body) = send(&fixture.app, "GET", &reference_path(&a), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body["configured"], false,
            "a refused provider must not be persisted: {body}"
        );

        fixture.cleanup().await;
    }

    /// Clear is durable: a fresh read after DELETE sees no reference.
    #[tokio::test]
    async fn clearing_the_reference_persists_through_a_fresh_read() {
        let fixture = ProviderKeyFixture::open().await;
        let a = fixture.create_bot("key-clear").await;
        let path = reference_path(&a);
        let (status, _) = send(
            &fixture.app,
            "PUT",
            &path,
            Some(json!({"provider": "openai", "key_ref": "prod"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, body) = send(&fixture.app, "DELETE", &path, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["configured"], false, "{body}");
        assert_eq!(body["cleared"], true);

        let (status, body) = send(&fixture.app, "GET", &path, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body["configured"], false,
            "the clear must be persisted: {body}"
        );
        assert!(
            !fixture.bot_metadata(&a).await.contains("provider_key_ref"),
            "the bot row must no longer carry a reference"
        );

        // Clearing an unset reference is idempotent, not an error.
        let (status, body) = send(&fixture.app, "DELETE", &path, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["cleared"], false);

        fixture.cleanup().await;
    }

    /// Unset is a typed state, never an empty string; an unknown bot is 404.
    #[tokio::test]
    async fn an_unset_reference_is_typed_not_configured_and_never_an_empty_string() {
        let fixture = ProviderKeyFixture::open().await;
        let a = fixture.create_bot("key-unset").await;

        let (status, body) = send(&fixture.app, "GET", &reference_path(&a), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["configured"], false);
        assert_eq!(body["state"], "not_configured");
        assert_eq!(body["reference"], Value::Null);
        assert_ne!(body["reference"], json!(""));
        assert!(
            body["reason"]
                .as_str()
                .is_some_and(|reason| !reason.trim().is_empty()),
            "the not-configured state must carry its reason: {body}"
        );

        let (status, body) = send(&fixture.app, "GET", &reference_path("bot_missing"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        assert_eq!(body["code"], "bot_not_found");

        fixture.cleanup().await;
    }

    /// The store is now wired, so the reference surface reports it available
    /// and only claims resolvability when the pointed-at key actually exists.
    #[tokio::test]
    async fn the_provider_key_store_is_reported_available_once_wired() {
        let fixture = ProviderKeyFixture::open().await;
        let bot = fixture.create_bot("key-store-status").await;

        let (status, body) = send(&fixture.app, "GET", &reference_path(&bot), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_ne!(status, StatusCode::NOT_IMPLEMENTED);
        assert_eq!(body["secret_store"]["available"], true, "{body}");
        assert!(body["secret_store"].get("missing").is_none(), "{body}");

        // A reference to a key that is not stored is configured but does not
        // claim to resolve.
        let (status, body) = send(
            &fixture.app,
            "PUT",
            &reference_path(&bot),
            Some(json!({"provider": "openai", "key_ref": "not-stored"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["configured"], true);
        assert_eq!(body["resolvable"], false, "{body}");

        // Once the key exists, the same reference resolves - and the response
        // still carries the reference only, never the key.
        let key = "sk-live-resolve-1234";
        let (status, receipt) = send(
            &fixture.app,
            "POST",
            "/api/admin/providers/openai/keys",
            Some(json!({"key": key})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{receipt}");
        let reference = receipt["ref"].as_str().unwrap().to_string();
        let (status, body) = send(
            &fixture.app,
            "PUT",
            &reference_path(&bot),
            Some(json!({"provider": "openai", "key_ref": reference})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["resolvable"], true, "{body}");
        assert!(!body.to_string().contains(key));

        fixture.cleanup().await;
    }

    /// Inline key material is refused and never stored, echoed or returned.
    #[tokio::test]
    async fn an_inline_secret_is_refused_and_never_stored_or_returned() {
        let fixture = ProviderKeyFixture::open().await;
        let a = fixture.create_bot("key-inline-secret").await;
        let secret = "sk-live-do-not-store-123";

        let (status, body) = send(
            &fixture.app,
            "PUT",
            &reference_path(&a),
            Some(json!({"provider": "openai", "key_ref": "prod", "key": secret})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(
            !body.to_string().contains(secret),
            "the refused secret must not be echoed: {body}"
        );
        assert!(
            !fixture.bot_metadata(&a).await.contains(secret),
            "the refused secret must never be stored"
        );

        let (status, body) = send(&fixture.app, "GET", &reference_path(&a), None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(!body.to_string().contains(secret));
        assert_eq!(body["configured"], false);

        fixture.cleanup().await;
    }

    /// Writing the reference preserves the bot's other metadata keys.
    #[tokio::test]
    async fn the_reference_merges_with_other_bot_metadata() {
        let fixture = ProviderKeyFixture::open().await;
        let (status, body) = send(
            &fixture.app,
            "POST",
            "/api/bots",
            Some(json!({"name": "key-merge", "role": "general", "metadata": {"avatar": "alpha"}})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let bot = body["data"]["id"].as_str().unwrap().to_string();

        let (status, _) = send(
            &fixture.app,
            "PUT",
            &reference_path(&bot),
            Some(json!({"provider": "openai", "key_ref": "prod"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let stored = fixture.bot_metadata(&bot).await;
        assert!(stored.contains("\"avatar\":\"alpha\""), "{stored}");
        assert!(stored.contains("\"provider_key_ref\""), "{stored}");

        fixture.cleanup().await;
    }

    // -----------------------------------------------------------------------
    // Provider API keys (CTR6-9): DB-backed route tests against the durable
    // ProviderKeyRepository. No embedded engine and no fake repository.
    // -----------------------------------------------------------------------

    /// Round trip through the real store: the POST receipt and every later
    /// list/delete answer carry metadata only, never the submitted secret.
    #[tokio::test]
    async fn provider_keys_round_trip_through_the_isolated_store_without_echoing_the_secret() {
        let fixture = ProviderKeyFixture::open().await;
        let secret = "sk-live-ctr6-9-abcdef-9876";
        let path = "/api/admin/providers/openai/keys";

        let (status, body) = send(&fixture.app, "POST", path, Some(json!({"key": secret}))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let reference = body["ref"]
            .as_str()
            .expect("the receipt names the stored key")
            .to_string();
        assert!(
            !body.to_string().contains(secret),
            "receipt echoed the secret: {body}"
        );

        let (status, body) = send(&fixture.app, "GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["count"], 1, "{body}");
        assert_eq!(body["keys"][0]["ref"], reference);
        assert_eq!(body["keys"][0]["last4"], "9876");
        assert!(
            !body.to_string().contains(secret),
            "list echoed the secret: {body}"
        );

        let (status, body) =
            send(&fixture.app, "DELETE", &format!("{path}/{reference}"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["removed"], true);
        assert!(!body.to_string().contains(secret));

        let (status, body) = send(&fixture.app, "GET", path, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["count"], 0, "the delete must be durable: {body}");

        fixture.cleanup().await;
    }
}
