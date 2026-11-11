//! The per-user tool permission routes.
//!
//! The gate matrix says what a capability requires at each origin. These routes are how
//! *one user* narrows it for themselves: "I want to be asked before this tool runs",
//! or "do not run this tool for me at all".
//!
//! An override can only ever **narrow**. The operator's matrix is the ceiling, and a
//! user cannot permit something the operator forbids. That is enforced where the
//! decision is made rather than where the override is written, because the operator's
//! policy can change under an override that was written earlier.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use phoenix_storage_surrealdb::ToolPermissionRow;

use crate::AppState;

/// The tool permission routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/tools/permissions", get(list).post(set))
        .route(
            "/api/tools/permissions/{capability}",
            axum::routing::delete(remove),
        )
}

/// Body of `POST /api/tools/permissions`.
#[derive(Debug, Deserialize)]
pub struct SetRequest {
    /// The capability the override covers.
    pub capability: String,
    /// The requirement to install: `ungated`, `gated_unless_granted`, `forbidden`,
    /// `ask` or `allow`.
    pub requirement: String,
    /// The exact call the override covers, when it covers one.
    #[serde(default)]
    pub fingerprint: Option<String>,
}

/// The requirements a user may install.
///
/// The list is closed. An unrecognised word is a configuration error rather than a
/// silent fallback: a typo that became "ask" would hide a permission the user meant
/// to forbid.
fn parse_requirement(value: &str) -> Option<phoenix_security::trust::GateRequirement> {
    Some(match value.trim().to_ascii_lowercase().as_str() {
        "ungated" => phoenix_security::trust::GateRequirement::Ungated,
        "gated_unless_granted" => phoenix_security::trust::GateRequirement::GatedUnlessGranted,
        "forbidden" => phoenix_security::trust::GateRequirement::Forbidden,
        "ask" => phoenix_security::trust::GateRequirement::Ask,
        "allow" => phoenix_security::trust::GateRequirement::Allow,
        _ => return None,
    })
}

async fn list(State(state): State<AppState>, principal: crate::Principal) -> Response {
    let Some(owner) = crate::resolve_owner(&state, &principal).await else {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "this request has no owner, so there are no permissions to list",
        );
    };
    match state.store.list_tool_permissions(&owner).await {
        Ok(rows) => {
            let data: Vec<serde_json::Value> = rows.iter().map(permission_json).collect();
            (StatusCode::OK, Json(json!({"data": data}))).into_response()
        }
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn set(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(body): Json<SetRequest>,
) -> Response {
    let Some(owner) = crate::resolve_owner(&state, &principal).await else {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "this request has no owner, so a permission cannot be recorded",
        );
    };
    if body.capability.trim().is_empty() {
        return crate::api_error(StatusCode::BAD_REQUEST, "the capability must not be empty");
    }
    let Some(requirement) = parse_requirement(&body.requirement) else {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "the requirement must be ungated, gated_unless_granted, forbidden, ask or allow",
        );
    };
    let now = chrono::Utc::now().to_rfc3339();
    let row = ToolPermissionRow {
        id: format!("tpo_{}", uuid::Uuid::now_v7().simple()),
        owner_id: owner,
        capability: body.capability.trim().to_string(),
        requirement: requirement.as_str().to_string(),
        fingerprint: body.fingerprint.clone(),
        created_at: now.clone(),
        updated_at: now,
    };
    if let Err(error) = state.store.set_tool_permission(&row).await {
        return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(permission_json(&row))).into_response()
}

async fn remove(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(capability): Path<String>,
) -> Response {
    let Some(owner) = crate::resolve_owner(&state, &principal).await else {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "this request has no owner, so a permission cannot be removed",
        );
    };
    match state
        .store
        .remove_tool_permission(&owner, &capability)
        .await
    {
        Ok(true) => (StatusCode::NO_CONTENT, Json(json!({}))).into_response(),
        Ok(false) => crate::api_error(
            StatusCode::NOT_FOUND,
            format!("there is no override for `{capability}`"),
        ),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

fn permission_json(row: &ToolPermissionRow) -> serde_json::Value {
    json!({
        "id": row.id,
        "owner_id": row.owner_id,
        "capability": row.capability,
        "requirement": row.requirement,
        "fingerprint": row.fingerprint,
        "created_at": row.created_at,
        "updated_at": row.updated_at,
    })
}
