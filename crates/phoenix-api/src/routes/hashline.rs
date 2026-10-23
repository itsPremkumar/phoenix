//! The hashline editing routes.
//!
//! A line is addressed by the hash of its content, so an edit lands on exactly that
//! line or on nothing at all. The routes are workspace-scoped: a path that leaves the
//! workspace is refused before anything is read.

use std::path::{Component, Path, PathBuf};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use phoenix_apply_patch::hashline::{self, LineEdit};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The largest file the routes will read.
const MAX_FILE_BYTES: u64 = 256 * 1024;

/// The hashline routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/hashline/read", post(read_lines))
        .route("/api/hashline/edit", post(edit_lines))
}

/// The body of a read.
#[derive(Debug, Deserialize)]
pub struct ReadRequest {
    /// The path, relative to the workspace root.
    pub path: String,
}

/// One edit in the body of an edit.
#[derive(Debug, Deserialize)]
pub struct EditBody {
    /// The anchor of the line to replace: `line:12` or `hash:3f9a2b71`.
    pub anchor: String,
    /// The text the line becomes.
    pub replacement: String,
}

/// The body of an edit.
#[derive(Debug, Deserialize)]
pub struct EditRequest {
    /// The path, relative to the workspace root.
    pub path: String,
    /// The edits.
    pub edits: Vec<EditBody>,
}

/// Resolve a path inside the workspace.
///
/// The path is relative and may not climb out. The check is on the resolved path, not
/// on the text of the path, so `a/../../b` cannot escape.
fn resolve(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("the path is empty".into());
    }
    let candidate = Path::new(raw);
    // A path that names a root is refused even where the platform calls it relative:
    // `/etc/passwd` is absolute on one system and root-relative on another, and a
    // caller that means an absolute path should be told so.
    if candidate.is_absolute() || raw.starts_with('/') || raw.starts_with('\\') {
        return Err("the path must be relative to the workspace root".into());
    }
    if candidate
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err("the path may not climb out of the workspace".into());
    }
    Ok(root.join(candidate))
}

/// Read the file's lines with their hashes.
async fn read_lines(State(state): State<AppState>, Json(body): Json<ReadRequest>) -> Response {
    let Some(root) = state.config.security.workspace_roots.first().cloned() else {
        return crate::api_error(
            StatusCode::CONFLICT,
            "no workspace root is configured to read from",
        );
    };
    let path = match resolve(&root, &body.path) {
        Ok(path) => path,
        Err(reason) => return crate::api_error(StatusCode::BAD_REQUEST, reason),
    };
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) => {
            return crate::api_error(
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

/// Replace lines by their anchors.
async fn edit_lines(State(state): State<AppState>, Json(body): Json<EditRequest>) -> Response {
    let Some(root) = state.config.security.workspace_roots.first().cloned() else {
        return crate::api_error(
            StatusCode::CONFLICT,
            "no workspace root is configured to edit in",
        );
    };
    let path = match resolve(&root, &body.path) {
        Ok(path) => path,
        Err(reason) => return crate::api_error(StatusCode::BAD_REQUEST, reason),
    };
    let metadata = match std::fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) => {
            return crate::api_error(
                StatusCode::NOT_FOUND,
                format!("the file could not be read: {error}"),
            );
        }
    };
    if metadata.len() > MAX_FILE_BYTES {
        return crate::api_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "the file is too large to edit line by line",
        );
    }
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) => {
            return crate::api_error(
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
            return crate::api_error(
                StatusCode::CONFLICT,
                format!("the edit was refused: {error}"),
            );
        }
    };
    if let Err(error) = std::fs::write(&path, &result.content) {
        return crate::api_error(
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
