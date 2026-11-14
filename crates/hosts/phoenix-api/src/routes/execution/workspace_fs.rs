//! Local-workspace folder routes: the operator's folder picker and file reads.
//!
//! Every path is resolved through a [`PathJail`] built from the configured
//! `[security] workspace_roots` — the same policy the agent's fs tools obey.
//! A route here can never reach outside an allowed root, and writes are
//! refused outright when the installation is `read_only`. These routes serve
//! the UI's folder picker and project Files tab; the agent's own file work
//! goes through the jailed `project_files_manage` tool.

use std::path::PathBuf;

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use phoenix_security::PathJail;
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The folder routes.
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

/// The jail for this request, built from the configured workspace roots.
///
/// An empty `workspace_roots` is a configuration state, not a crash: the
/// routes answer a 503 that tells the operator exactly what to set.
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

/// `GET /api/workspace/fs/list` — one level of a directory, jailed.
pub async fn list_dir(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Response {
    let jail = match jail_for(&state) {
        Ok(jail) => jail,
        Err(response) => return response,
    };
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

/// `POST /api/workspace/fs/validate` — what the picker asks before saving a
/// project folder: does it exist, is it inside an allowed root, is it
/// writable? Every answer is a fact; none is a failure.
pub async fn validate_path(
    State(state): State<AppState>,
    Json(body): Json<ValidateRequest>,
) -> Response {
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

/// `GET /api/workspace/fs/read` — one bounded text read, jailed.
pub async fn read_file(
    State(state): State<AppState>,
    Query(query): Query<ReadQuery>,
) -> Response {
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

/// `PUT /api/workspace/fs/write` — one jailed write from the operator's UI.
/// Refused outright in `read_only` installations.
pub async fn write_file(
    State(state): State<AppState>,
    Json(body): Json<WriteRequest>,
) -> Response {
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

/// `POST /api/workspace/fs/mkdir` — create a folder inside an allowed root.
pub async fn create_dir(
    State(state): State<AppState>,
    Json(body): Json<WriteRequest>,
) -> Response {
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
