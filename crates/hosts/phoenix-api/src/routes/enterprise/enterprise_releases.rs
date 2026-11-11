//! Owner-scoped Enterprise release candidates.
//!
//! Candidate proposals are durable. Phoenix deliberately refuses to invent
//! benchmark results, signatures, or deployments when their trusted adapters
//! are not configured.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_security::identity::{Action, Permission, Principal, Resource, Role};
use phoenix_storage_surrealdb::capability_ledger::CapabilityLedger;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::Digest;

use crate::AppState;

const RELEASES: &str = "enterprise_release";

#[derive(Debug, Deserialize)]
struct StageReleaseRequest {
    version: String,
    #[serde(default = "default_component")]
    component: String,
    #[serde(default)]
    description: String,
    diff_content: String,
}

#[derive(Debug, Deserialize)]
struct SignReleaseRequest {
    role: String,
    bot_name: String,
}

fn require_read(state: &AppState, principal: &Principal) -> Result<(), Response> {
    crate::routes::browser::require_permission(state, principal, Resource::Workflows, Action::Read)
}

fn require_admin(state: &AppState, principal: &Principal) -> Result<(), Response> {
    if !state.auth.is_enabled() && !principal.is_authenticated() {
        return Ok(());
    }
    let permission = Permission::new(Resource::Workflows, Action::Admin);
    if principal.has_role(Role::Admin) || state.auth.allows(principal, permission) {
        Ok(())
    } else {
        Err(crate::api_error(
            StatusCode::FORBIDDEN,
            "Enterprise release mutations require an administrator",
        ))
    }
}

fn default_component() -> String {
    "enterprise-core".to_owned()
}

fn ledger_for(
    state: &AppState,
    principal: &Principal,
) -> Result<std::sync::Arc<dyn CapabilityLedger>, Response> {
    crate::routes::parity::ledger_for(state, principal)
}

async fn list_releases(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = require_read(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(RELEASES, None, 500).await {
        Ok(records) => Json(
            records
                .into_iter()
                .map(|record| record.body)
                .collect::<Vec<_>>(),
        )
        .into_response(),
        Err(error) => crate::routes::parity::map_error(error),
    }
}

async fn stage_release(
    State(state): State<AppState>,
    principal: Principal,
    Json(input): Json<StageReleaseRequest>,
) -> Response {
    if let Err(response) = require_admin(&state, &principal) {
        return response;
    }
    let version = input.version.trim();
    let component = input.component.trim();
    if version.len() < 2
        || version.len() > 128
        || component.is_empty()
        || component.len() > 200
        || input.description.len() > 8_000
        || input.diff_content.trim().is_empty()
        || input.diff_content.len() > 2 * 1024 * 1024
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "version, component, description, or diff_content is outside its allowed bounds",
        );
    }
    let digest = hex::encode(sha2::Sha256::digest(input.diff_content.as_bytes()));
    let id_material = format!("{component}\0{version}\0{digest}");
    let release_id = format!(
        "rel_{}",
        hex::encode(&sha2::Sha256::digest(id_material.as_bytes())[..12])
    );
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let now = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
    let candidate = json!({
        "release_id": release_id, "version": version, "component": component,
        "description": input.description, "diff_hash": digest,
        "holdout_benchmark_score": 0.0, "holdout_passed": false,
        "security_scan_passed": false, "architecture_approved": false,
        "signatures": [], "status": "staged", "promoted_at": Value::Null,
        "created_at": now, "evidence_kind": "unknown", "benchmark_status": "not_run",
        "deployed": false,
        "limitation": "No benchmark evidence, trusted signing authority, or deployment adapter is configured.",
    });
    match ledger
        .put_and_append_event(
            RELEASES,
            &release_id,
            "staged",
            candidate.clone(),
            Some(0),
            "release_staged",
            json!({"component": component, "version": version, "diff_hash": digest}),
        )
        .await
    {
        Ok((record, _)) => {
            let mut response = record.body;
            response["journal_warning"] = Value::Null;
            (StatusCode::CREATED, Json(response)).into_response()
        }
        Err(error) if error.to_string().contains("version_conflict") => {
            // Identical stage requests are safe to replay: the id binds the exact
            // content digest, component and version.
            match ledger.get(RELEASES, &release_id).await {
                Ok(Some(record))
                    if record.body.get("diff_hash").and_then(Value::as_str)
                        == Some(digest.as_str()) =>
                {
                    Json(record.body).into_response()
                }
                Ok(Some(_)) => crate::api_error(
                    StatusCode::CONFLICT,
                    "release identifier is already bound to different content",
                ),
                Ok(None) => crate::api_error(
                    StatusCode::CONFLICT,
                    "release staging raced with a concurrent write; retry the request",
                ),
                Err(read_error) => crate::routes::parity::map_error(read_error),
            }
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

async fn benchmark_release(
    State(state): State<AppState>,
    principal: Principal,
    Path(release_id): Path<String>,
) -> Response {
    if let Err(response) = require_admin(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.get(RELEASES, &release_id).await {
        Ok(None) => crate::routes::parity::not_found(format!("Enterprise release `{release_id}`")),
        Err(error) => crate::routes::parity::map_error(error),
        Ok(Some(_)) => crate::api_error(StatusCode::SERVICE_UNAVAILABLE, "No trusted holdout benchmark adapter is configured for release candidates; Phoenix will not record a simulated score as benchmark evidence."),
    }
}

async fn sign_release(
    State(state): State<AppState>,
    principal: Principal,
    Path(release_id): Path<String>,
    Json(input): Json<SignReleaseRequest>,
) -> Response {
    if let Err(response) = require_admin(&state, &principal) {
        return response;
    }
    if !matches!(
        input.role.as_str(),
        "CTO_ARCH" | "CISO_ASTRA" | "SWE_BENCHMARK"
    ) || input.bot_name.trim().is_empty()
        || input.bot_name.len() > 200
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "role must be CTO_ARCH, CISO_ASTRA, or SWE_BENCHMARK and bot_name must be non-empty",
        );
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.get(RELEASES, &release_id).await {
        Ok(None) => crate::routes::parity::not_found(format!("Enterprise release `{release_id}`")),
        Err(error) => crate::routes::parity::map_error(error),
        Ok(Some(_)) => crate::api_error(StatusCode::SERVICE_UNAVAILABLE, "No trusted signing key or signing authority is configured; a caller-supplied bot name cannot create a cryptographic signature."),
    }
}

async fn promote_release(
    State(state): State<AppState>,
    principal: Principal,
    Path(release_id): Path<String>,
) -> Response {
    if let Err(response) = require_admin(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.get(RELEASES, &release_id).await {
        Ok(None) => crate::routes::parity::not_found(format!("Enterprise release `{release_id}`")),
        Err(error) => crate::routes::parity::map_error(error),
        Ok(Some(_)) => crate::api_error(StatusCode::SERVICE_UNAVAILABLE, "No deployment adapter is configured; the staged candidate remains unchanged and cannot be promoted."),
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/enterprise/council/releases", get(list_releases))
        .route("/api/enterprise/council/stage", post(stage_release))
        .route(
            "/api/enterprise/council/releases/{release_id}/benchmark",
            post(benchmark_release),
        )
        .route(
            "/api/enterprise/council/releases/{release_id}/sign",
            post(sign_release),
        )
        .route(
            "/api/enterprise/council/releases/{release_id}/promote",
            post(promote_release),
        )
}
