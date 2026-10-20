//! The slash-command catalog routes.
//!
//! The catalog is a list of named prompts the operator can invoke. The built-in commands
//! are always available; a user command with the same name replaces the built-in one,
//! because the operator's definition is the one they meant.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;

use phoenix_brain::CommandCatalog;

use crate::AppState;

/// The command routes.
pub fn router() -> Router<AppState> {
    Router::new().route("/api/commands", get(list_commands))
}

/// The command file, resolved from the configuration.
fn command_path(state: &AppState) -> std::path::PathBuf {
    phoenix_brain::resolve_root(&state.config.commands.path)
}

/// The merged catalog.
fn catalog(state: &AppState) -> (CommandCatalog, Option<String>) {
    let path = command_path(state);
    match CommandCatalog::load(&path) {
        Ok(user) => (CommandCatalog::builtin().merge(user), None),
        Err(error) => (
            CommandCatalog::builtin(),
            Some(error.to_string()),
        ),
    }
}

/// The catalog.
async fn list_commands(State(state): State<AppState>) -> Response {
    let (catalog, error) = catalog(&state);
    Json(json!({
        "enabled": state.config.commands.enabled,
        "path": command_path(&state).display().to_string(),
        "commands": catalog.commands.iter().map(|command| json!({
            "name": command.name,
            "description": command.description,
            "action": command.action.as_str(),
            "review_gate": command.review_gate,
            "aliases": command.aliases,
            "built_in": command.built_in,
        })).collect::<Vec<_>>(),
        "count": catalog.len(),
        "error": error,
    }))
    .into_response()
}

/// A hint for the operator when the command file cannot be read.
#[allow(dead_code)]
fn unusable() -> Response {
    (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "the command catalog is unusable"})))
        .into_response()
}
