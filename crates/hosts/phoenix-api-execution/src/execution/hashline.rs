use std::path::{Component, Path, PathBuf};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use phoenix_apply_patch::hashline::{self, LineEdit};
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::{AppState, Principal};
use phoenix_security::identity::{Action, Resource};

const MAX_FILE_BYTES: u64 = 256 * 1024;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/hashline/read", post(read_lines))
        .route("/api/hashline/edit", post(edit_lines))
}

#[derive(Debug, Deserialize)]
pub struct ReadRequest {
    pub path: String,
}

#[derive(Debug, Deserialize)]
pub struct EditBody {
    pub anchor: String,
    pub replacement: String,
}

#[derive(Debug, Deserialize)]
pub struct EditRequest {
    pub path: String,
    pub edits: Vec<EditBody>,
}

fn resolve(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("the path is empty".into());
    }
    let candidate = Path::new(raw);
    if candidate.is_absolute() || raw.starts_with('/') || raw.starts_with('\\') {
        return Err("the path must be relative to the workspace root".into());
    }
    if candidate
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err("the path may not climb out of the workspace".into());
    }
    // Canonicalize both sides so an intermediate/final symlink cannot redirect
    // reads or writes outside the workspace root (the previous check was only
    // textual and let a planted symlink escape the jail).
    let canonical_root = std::fs::canonicalize(root)
        .map_err(|error| format!("could not resolve the workspace root: {error}"))?;
    let joined = canonical_root.join(candidate);
    let resolved = std::fs::canonicalize(&joined)
        .map_err(|_| "the file could not be resolved inside the workspace".to_string())?;
    if !resolved.starts_with(&canonical_root) {
        return Err("the path escapes the workspace".into());
    }
    Ok(resolved)
}

async fn read_lines(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<ReadRequest>,
) -> Response {
    if let Err(response) = phoenix_api_kernel::require_permission(
        &state,
        &principal,
        Resource::Projects,
        Action::Read,
    ) {
        return response;
    }
    let Some(root) = state.config.security.workspace_roots.first().cloned() else {
        return phoenix_api_kernel::api_error(
            StatusCode::CONFLICT,
            "no workspace root is configured to read from",
        );
    };
    let path = match resolve(&root, &body.path) {
        Ok(path) => path,
        Err(reason) => return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, reason),
    };
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::NOT_FOUND,
                format!("the file could not be read: {error}"),
            );
        }
    };
    let lines = hashline::hash_lines(&content);
    let lines = lines
        .into_iter()
        .map(|line| {
            json!({
                "number": line.number,
                "hash": line.hash,
                "text": line.text,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({
        "data": {
            "path": body.path,
            "lines": lines,
        }
    }))
    .into_response()
}

async fn edit_lines(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<EditRequest>,
) -> Response {
    if let Err(response) = phoenix_api_kernel::require_permission(
        &state,
        &principal,
        Resource::Projects,
        Action::Write,
    ) {
        return response;
    }
    if state.config.security.read_only {
        return phoenix_api_kernel::api_error(
            StatusCode::FORBIDDEN,
            "this installation is read_only: file writes are refused",
        );
    }
    let Some(root) = state.config.security.workspace_roots.first().cloned() else {
        return phoenix_api_kernel::api_error(
            StatusCode::CONFLICT,
            "no workspace root is configured to edit in",
        );
    };
    let path = match resolve(&root, &body.path) {
        Ok(path) => path,
        Err(reason) => return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, reason),
    };
    let metadata = match std::fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::NOT_FOUND,
                format!("the file could not be read: {error}"),
            );
        }
    };
    if metadata.len() > MAX_FILE_BYTES {
        return phoenix_api_kernel::api_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "the file is too large to edit line by line",
        );
    }
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::NOT_FOUND,
                format!("the file could not be read: {error}"),
            );
        }
    };
    let edits: Vec<LineEdit> = body
        .edits
        .into_iter()
        .map(|edit| LineEdit::new(edit.anchor, edit.replacement))
        .collect();
    let result = match hashline::apply_line_edits(&content, &edits) {
        Ok(result) => result,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::CONFLICT,
                format!("the edit was refused: {error}"),
            );
        }
    };
    if let Err(error) = std::fs::write(&path, &result.content) {
        return phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("the file could not be written: {error}"),
        );
    }
    let changes = result
        .changes
        .into_iter()
        .map(|change| {
            json!({
                "number": change.number,
                "before_hash": change.before_hash,
                "after_hash": change.after_hash,
                "text": change.text,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({
        "data": {
            "path": body.path,
            "changes": changes,
        }
    }))
    .into_response()
}
