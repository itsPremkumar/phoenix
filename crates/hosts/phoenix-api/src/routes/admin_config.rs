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

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_config::runtime_config::Section;
use phoenix_core::PhoenixError;
use phoenix_security::identity::{Principal, Role};
use phoenix_storage_surrealdb::{
    redact_secrets_in_value, redact_secrets_keeping_redacted, RuntimeConfigRepository,
    RuntimeConfigRow,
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

/// A host-installed hook that forces a runtime-config reload.
///
/// The serve wiring layers `Extension` with an `Arc<dyn RuntimeConfigReload>`
/// once the runtime-config coordinator exists. Without that hook the reload
/// route reports that nothing was applied instead of pretending it reloaded.
pub trait RuntimeConfigReload: Send + Sync {
    /// Re-read every configured target and publish the result.
    fn reload(&self) -> ReloadReport;
}

/// Outcome of a forced reload, serialized verbatim to the admin caller.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ReloadReport {
    pub applied: bool,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<u64>,
}

impl ReloadReport {
    pub fn not_applied(reason: impl Into<String>) -> Self {
        Self {
            applied: false,
            reason: reason.into(),
            version: None,
        }
    }

    pub fn reloaded(version: u64) -> Self {
        Self {
            applied: true,
            reason: "runtime configuration reloaded".to_string(),
            version: Some(version),
        }
    }
}

async fn force_reload(
    principal: Principal,
    hook: Option<Extension<std::sync::Arc<dyn RuntimeConfigReload>>>,
) -> Response {
    force_reload_with(&principal, hook.map(|Extension(hook)| hook))
}

fn force_reload_with(
    principal: &Principal,
    hook: Option<std::sync::Arc<dyn RuntimeConfigReload>>,
) -> Response {
    if let Err(response) = require_config_admin(principal) {
        return response;
    }
    let report = match hook {
        Some(hook) => hook.reload(),
        None => ReloadReport::not_applied(
            "no runtime-config reload hook is installed in this server composition",
        ),
    };
    Json(report).into_response()
}

// ---------------------------------------------------------------------------
// /api/admin/providers/{id}/keys
// ---------------------------------------------------------------------------

/// No provider-key storage contract exists in the repository yet. Rather
/// than inventing a store (or writing key material into `runtime_config`),
/// every key route reports the missing contract and where keys belong.
fn provider_keys_unavailable(provider: &str, operation: &str, key_ref: Option<&str>) -> Response {
    let mut payload = serde_json::Map::new();
    payload.insert("available".to_string(), Value::Bool(false));
    payload.insert("provider".to_string(), json!(provider));
    payload.insert("operation".to_string(), json!(operation));
    payload.insert("key_ref".to_string(), json!(key_ref));
    if operation == "GET" {
        // A list request gets an empty list, never key material.
        payload.insert("keys".to_string(), json!([]));
    }
    payload.insert("missing".to_string(), json!(PROVIDER_KEY_STORE));
    payload.insert(
        "detail".to_string(),
        json!(format!(
            "provider key storage is not available: `{PROVIDER_KEY_STORE}` is not defined in phoenix-storage-contracts"
        )),
    );
    payload.insert(
        "hint".to_string(),
        json!(
            "provider keys belong in the secret store (`phoenix_security::secret_source`), not in runtime_config"
        ),
    );
    (StatusCode::NOT_IMPLEMENTED, Json(Value::Object(payload))).into_response()
}

fn list_keys_response(provider: &str) -> Response {
    provider_keys_unavailable(provider, "GET", None)
}

fn add_key_response(provider: &str, body: &Value) -> Response {
    // Write-only: the submitted secret is never read back out of the request,
    // logged, persisted in runtime_config, or echoed in the response.
    let _ = body;
    provider_keys_unavailable(provider, "POST", None)
}

fn remove_key_response(provider: &str, key_ref: &str) -> Response {
    provider_keys_unavailable(provider, "DELETE", Some(key_ref))
}

async fn list_provider_keys(principal: Principal, Path(provider): Path<String>) -> Response {
    if let Err(response) = require_config_admin(&principal) {
        return response;
    }
    list_keys_response(&provider)
}

async fn add_provider_key(
    principal: Principal,
    Path(provider): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_config_admin(&principal) {
        return response;
    }
    add_key_response(&provider, &body)
}

async fn remove_provider_key(
    principal: Principal,
    Path((provider, key_ref)): Path<(String, String)>,
) -> Response {
    if let Err(response) = require_config_admin(&principal) {
        return response;
    }
    remove_key_response(&provider, &key_ref)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use phoenix_security::identity::UserId;
    use phoenix_storage_surrealdb::{RuntimeConfigAuditRow, REDACTED_SECRET};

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

    async fn body_json(response: Response) -> (StatusCode, Value) {
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .expect("response body");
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

        let stored = repository.stored(&scope, "model_catalog").expect("row was stored");
        assert_eq!(stored.value["api_key"], "sk-legacy", "the placeholder kept the stored credential");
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

    #[tokio::test]
    async fn reload_is_honest_without_a_hook_and_forwards_when_installed() {
        struct RecordingHook {
            version: u64,
        }
        impl RuntimeConfigReload for RecordingHook {
            fn reload(&self) -> ReloadReport {
                ReloadReport::reloaded(self.version)
            }
        }

        let principal = owner();
        let (status, body) = body_json(force_reload_with(&principal, None)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["applied"], false);
        assert!(body["reason"]
            .as_str()
            .unwrap()
            .contains("no runtime-config reload hook"));

        let hook: Arc<dyn RuntimeConfigReload> = Arc::new(RecordingHook { version: 7 });
        let (status, body) = body_json(force_reload_with(&principal, Some(hook))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["applied"], true);
        assert_eq!(body["version"], 7);
    }

    #[tokio::test]
    async fn provider_key_routes_name_the_missing_store_and_never_echo_a_secret() {
        let (status, body) = body_json(list_keys_response("openai")).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
        assert_eq!(body["available"], false);
        assert_eq!(body["keys"], json!([]));
        assert_eq!(body["missing"], PROVIDER_KEY_STORE);
        assert!(body["detail"]
            .as_str()
            .unwrap()
            .contains("phoenix-storage-contracts"));
        assert!(body["hint"].as_str().unwrap().contains("secret_source"));

        let submitted = json!({"key": "sk-live-123", "label": "prod"});
        let (status, body) = body_json(add_key_response("openai", &submitted)).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
        assert!(!body.to_string().contains("sk-live-123"), "{body}");

        let (status, body) = body_json(remove_key_response("openai", "prod-key-1")).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
        assert_eq!(body["key_ref"], "prod-key-1");
        assert_eq!(body["operation"], "DELETE");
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
            let store =
                repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
            let mut config = phoenix_config::Config::default();
            config.providers = vec![phoenix_config::ProviderConfig {
                id: "openai".into(),
                enabled: true,
                ..Default::default()
            }];
            let models = phoenix_models::build_router(&config, None, None)
                .expect("build the model router");
            let tools = phoenix_tools::ToolRegistry::new(&[], true, &[])
                .expect("empty tool registry");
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
            assert_eq!(status, StatusCode::CREATED, "bot {name} must be created: {body}");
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
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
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
        assert_eq!(body["configured"], false, "B must not see A's reference: {body}");
        assert_eq!(body["state"], "not_configured");
        assert_eq!(body["reference"], Value::Null);
        assert!(
            !fixture.bot_metadata(&b).await.contains("prod-key-1"),
            "B's stored metadata must not carry A's reference"
        );

        let (status, body) = send(&fixture.app, "GET", &reference_path(&a), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["configured"], true, "A's own reference must resolve on a fresh read: {body}");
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
            body["detail"]
                .as_str()
                .unwrap()
                .contains("not-a-provider"),
            "the refusal must name the provider: {body}"
        );

        let (status, body) = send(&fixture.app, "GET", &reference_path(&a), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["configured"], false, "a refused provider must not be persisted: {body}");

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
        assert_eq!(body["configured"], false, "the clear must be persisted: {body}");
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

    /// The absent secret store is reported with its reason, never a bare 501
    /// and never a silent success.
    #[tokio::test]
    async fn the_missing_provider_key_store_is_reported_with_its_reason() {
        let fixture = ProviderKeyFixture::open().await;
        let a = fixture.create_bot("key-store-status").await;

        let (status, body) = send(&fixture.app, "GET", &reference_path(&a), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_ne!(status, StatusCode::NOT_IMPLEMENTED);
        assert_eq!(body["secret_store"]["available"], false);
        assert_eq!(body["secret_store"]["missing"], PROVIDER_KEY_STORE);
        assert!(
            body["secret_store"]["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("phoenix-storage-contracts")),
            "the unavailable state must carry its reason: {body}"
        );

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
}
