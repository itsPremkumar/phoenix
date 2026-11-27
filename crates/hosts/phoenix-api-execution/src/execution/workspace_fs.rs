use std::path::PathBuf;

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use phoenix_security::identity::{Action, Resource};
use phoenix_security::PathJail;
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::{AppState, Principal};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/workspace/fs/list", get(list_dir))
        .route("/api/workspace/fs/read", get(read_file))
        .route("/api/workspace/fs/validate", post(validate_path))
        .route("/api/workspace/fs/write", put(write_file))
        .route(
            "/api/workspace/fs/mkdir",
            post(create_dir),
        )
}

const MAX_PATH_BYTES: usize = 4096;

fn path_too_long(path: &str) -> bool {
    path.len() > MAX_PATH_BYTES
}

fn oversized_path() -> Response {
    (
        StatusCode::PAYLOAD_TOO_LARGE,
        Json(json!({"error": format!("path exceeds {MAX_PATH_BYTES} bytes")})),
    )
        .into_response()
}

/// These routes expose arbitrary files inside the configured workspace roots.
/// The API auth layer only establishes *who* is calling; it does not grant
/// fine-grained permissions. Without this check a `viewer` (read-only role)
/// could call `PUT /api/workspace/fs/write` and modify workspace files.
fn require_fs_permission(
    state: &AppState,
    principal: &Principal,
    action: Action,
) -> Result<(), Response> {
    phoenix_api_kernel::require_permission(state, principal, Resource::Projects, action)
}

fn jail_for(state: &AppState) -> Result<PathJail, Response> {
    let roots = &state.config.security.workspace_roots;
    if roots.is_empty() {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "error": "no [security] workspace_roots are configured — add at least one folder to phoenix.toml to use the folder picker"
            })),
        )
            .into_response());
    }
    PathJail::new(roots.iter().cloned()).map_err(|error| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "error": format!("the configured workspace roots could not be opened: {error}")
            })),
        )
            .into_response()
    })
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub path: Option<String>,
    pub max: Option<usize>,
}

pub async fn list_dir(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ListQuery>,
) -> Response {
    if let Err(response) = require_fs_permission(&state, &principal, Action::Read) {
        return response;
    }
    let jail = match jail_for(&state) {
        Ok(jail) => jail,
        Err(response) => return response,
    };
    if query.path.as_deref().is_some_and(path_too_long) {
        return oversized_path();
    }
    let requested: PathBuf = query
        .path
        .as_deref()
        .filter(|p| !p.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| jail.primary_root().to_path_buf());
    let max = query.max.unwrap_or(500).clamp(1, 2000);
    match jail.list_dir_bounded(&requested, max) {
        Ok((entries, truncated)) => {
            let listed: Vec<serde_json::Value> = entries
                .iter()
                .map(|(name, kind)| {
                    json!({
                        "name": name.to_string_lossy(),
                        "kind": kind,
                        "is_dir": *kind == "dir",
                    })
                })
                .collect();
            Json(json!({
                "path": requested.display().to_string(),
                "entries": listed,
                "count": listed.len(),
                "truncated": truncated,
            }))
            .into_response()
        }
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct ValidateRequest {
    pub path: String,
}

pub async fn validate_path(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<ValidateRequest>,
) -> Response {
    if let Err(response) = require_fs_permission(&state, &principal, Action::Read) {
        return response;
    }
    if path_too_long(&body.path) {
        return oversized_path();
    }
    let jail = match jail_for(&state) {
        Ok(jail) => jail,
        Err(response) => return response,
    };
    let requested = PathBuf::from(body.path.trim());
    let exists = requested.exists();
    let (readable, canonical) = match jail.resolve_existing(&requested) {
        Ok(resolved) => (true, resolved.display().to_string()),
        Err(_) => (false, String::new()),
    };
    let writable = if state.config.security.read_only {
        false
    } else {
        jail.resolve_for_write(&requested).is_ok()
    };
    let inside_root = readable || writable;
    Json(json!({
        "path": requested.display().to_string(),
        "exists": exists,
        "readable": readable,
        "writable": writable,
        "inside_root": inside_root,
        "canonical": canonical,
        "read_only_mode": state.config.security.read_only,
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct ReadQuery {
    pub path: String,
    pub max_bytes: Option<usize>,
}

pub async fn read_file(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ReadQuery>,
) -> Response {
    if let Err(response) = require_fs_permission(&state, &principal, Action::Read) {
        return response;
    }
    if path_too_long(&query.path) {
        return oversized_path();
    }
    let jail = match jail_for(&state) {
        Ok(jail) => jail,
        Err(response) => return response,
    };
    let max_bytes = query.max_bytes.unwrap_or(256 * 1024).clamp(1, 2 * 1024 * 1024);
    match jail.read_file(&query.path, max_bytes) {
        Ok(bytes) => Json(json!({
            "path": query.path,
            "bytes": bytes.len(),
            "content": String::from_utf8_lossy(&bytes),
        }))
        .into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct WriteRequest {
    pub path: String,
    pub content: String,
}

pub async fn write_file(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<WriteRequest>,
) -> Response {
    if let Err(response) = require_fs_permission(&state, &principal, Action::Write) {
        return response;
    }
    if path_too_long(&body.path) {
        return oversized_path();
    }
    if state.config.security.read_only {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "this installation is read_only: file writes are refused"})),
        )
            .into_response();
    }
    let jail = match jail_for(&state) {
        Ok(jail) => jail,
        Err(response) => return response,
    };
    match jail.write_file(&body.path, body.content.as_bytes()) {
        Ok(created) => Json(json!({
            "path": body.path,
            "written": true,
            "created": created,
        }))
        .into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

pub async fn create_dir(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<WriteRequest>,
) -> Response {
    if let Err(response) = require_fs_permission(&state, &principal, Action::Write) {
        return response;
    }
    if path_too_long(&body.path) {
        return oversized_path();
    }
    if state.config.security.read_only {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "this installation is read_only: folder creation is refused"})),
        )
            .into_response();
    }
    let jail = match jail_for(&state) {
        Ok(jail) => jail,
        Err(response) => return response,
    };
    let resolved = match jail.resolve_for_write(&body.path) {
        Ok(resolved) => resolved,
        Err(error) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": error.to_string()})),
            )
                .into_response()
        }
    };
    match std::fs::create_dir_all(&resolved) {
        Ok(()) => Json(json!({ "created": body.path })).into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}
