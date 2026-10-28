//! The slash-command catalog routes.
//!
//! The catalog is a list of named prompts the operator can invoke. The built-in commands
//! are always available; a user command with the same name replaces the built-in one,
//! because the operator's definition is the one they meant.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_identity::{Action, Permission, Principal, Resource};
use serde::Deserialize;
use serde_json::json;
use std::str::FromStr;

use phoenix_brain::CommandCatalog;

use crate::AppState;

/// The command routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/commands", get(list_commands))
        .route("/api/commands/categories", get(list_categories))
        .route("/api/commands/search", get(search_commands))
        .route("/api/commands/execute", post(execute_command))
        .route("/api/commands/lifecycle-rules", get(lifecycle_rules))
        .route(
            "/api/commands/phase-transition",
            post(phase_transition),
        )
}

#[derive(Debug, Deserialize)]
struct SearchQuery {
    q: String,
}

#[derive(Debug, Deserialize)]
struct ExecuteRequest {
    command: String,
    #[serde(default)]
    context: Option<serde_json::Value>,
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
        Err(error) => (CommandCatalog::builtin(), Some(error.to_string())),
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
            "category": command_category(command.built_in),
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

/// The command categories used by the frontend's discovery surface.
///
/// Phoenix's catalog models executable behavior (prompt/system) rather than
/// Alpha's much larger command-family taxonomy. Keep this honest: the UI can
/// distinguish Phoenix built-ins from operator-defined prompt commands without
/// pretending that Alpha's handlers were ported.
async fn list_categories(State(state): State<AppState>) -> Response {
    let (catalog, error) = catalog(&state);
    let builtin = catalog
        .commands
        .iter()
        .filter(|command| command.built_in)
        .count();
    let custom = catalog.commands.len().saturating_sub(builtin);
    let categories = [
        json!({ "name": "phoenix", "count": builtin }),
        json!({ "name": "custom", "count": custom }),
    ]
    .into_iter()
    .filter(|category| category["count"].as_u64().unwrap_or(0) > 0)
    .collect::<Vec<_>>();

    Json(json!({
        "enabled": state.config.commands.enabled,
        "categories": categories,
        "total_categories": categories.len(),
        "error": error,
    }))
    .into_response()
}

/// Search the configured Phoenix command catalog by name or description.
async fn search_commands(
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> Response {
    let needle = query.q.trim().to_lowercase();
    if needle.is_empty() {
        return crate::api_error(StatusCode::BAD_REQUEST, "search query must not be empty");
    }

    let (catalog, error) = catalog(&state);
    let commands = catalog
        .commands
        .iter()
        .filter(|command| {
            command.name.to_lowercase().contains(&needle)
                || command.description.to_lowercase().contains(&needle)
        })
        .map(|command| {
            json!({
                "name": command.name,
                "description": command.description,
                "category": command_category(command.built_in),
                "action": command.action.as_str(),
                "review_gate": command.review_gate,
                "aliases": command.aliases,
                "built_in": command.built_in,
            })
        })
        .collect::<Vec<_>>();

    Json(json!({
        "query": query.q,
        "total": commands.len(),
        "commands": commands,
        "error": error,
    }))
    .into_response()
}

fn command_category(built_in: bool) -> &'static str {
    if built_in {
        "phoenix"
    } else {
        "custom"
    }
}

/// Execute a prompt-backed catalog command through the same persisted agent
/// turn path as chat. The caller supplies only a thread identifier; identity,
/// memory scope, execution permission and tool policy come from the request's
/// authenticated principal and the regular runtime.
async fn execute_command(
    State(state): State<AppState>,
    principal: Principal,
    Json(request): Json<ExecuteRequest>,
) -> Response {
    if !state.auth.allows(
        &principal,
        Permission::new(Resource::Threads, Action::Execute),
    ) {
        return crate::api_error(
            StatusCode::FORBIDDEN,
            "thread execution permission is required",
        );
    }

    let raw_command = request.command.trim();
    if raw_command.is_empty() || raw_command.len() > 64 * 1024 {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "command must be non-empty and at most 64 KiB",
        );
    }
    let Some(command_line) = raw_command.strip_prefix('/') else {
        return crate::api_error(StatusCode::BAD_REQUEST, "command must start with '/'");
    };
    let command_line = command_line.trim();
    let mut words = command_line.splitn(2, char::is_whitespace);
    let name = words.next().unwrap_or_default().to_lowercase();
    let arguments = words.next().unwrap_or_default().trim();
    if name.is_empty() {
        return crate::api_error(StatusCode::BAD_REQUEST, "command name is required");
    }

    let (catalog, catalog_error) = catalog(&state);
    let Some(command) = catalog.commands.iter().find(|candidate| {
        candidate.name.eq_ignore_ascii_case(&name)
            || candidate
                .aliases
                .iter()
                .any(|alias| alias.eq_ignore_ascii_case(&name))
    }) else {
        let message = catalog_error
            .map(|error| {
                format!(
                    "unknown command; the configured command catalog could not be loaded: {error}"
                )
            })
            .unwrap_or_else(|| format!("unknown Phoenix command: /{name}"));
        return crate::api_error(StatusCode::NOT_FOUND, message);
    };
    if command.review_gate {
        return crate::api_error(
            StatusCode::CONFLICT,
            "this command requires a review-gated execution path that is not available through this endpoint",
        );
    }
    if command.action != phoenix_brain::CommandAction::Prompt {
        return crate::api_error(
            StatusCode::NOT_IMPLEMENTED,
            "this system command has no registered Phoenix API handler",
        );
    }

    let thread_id = request
        .context
        .as_ref()
        .and_then(|context| context.get("thread_id"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|thread_id| !thread_id.is_empty());
    let Some(thread_id) = thread_id else {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "a thread_id is required to run a prompt command",
        );
    };
    let thread_id = match phoenix_core::ThreadId::from_str(thread_id) {
        Ok(id) => id,
        Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid thread id"),
    };
    let owner_id = crate::memory_owner_for_principal(&principal);
    if let Some(repository) = state.conversation_repository.as_ref() {
        match repository.scoped_to(&owner_id).get_thread(thread_id).await {
            Ok(Some(_)) => {}
            Ok(None) => return crate::api_error(StatusCode::NOT_FOUND, "thread not found"),
            Err(error) => return crate::phoenix_error(error),
        }
    } else {
        match state.store.get_thread(thread_id).await {
            Ok(Some(_)) => {}
            Ok(None) => return crate::api_error(StatusCode::NOT_FOUND, "thread not found"),
            Err(error) => return crate::phoenix_error(error),
        }
    }

    let mut prompt = command.prompt.trim().to_owned();
    if !arguments.is_empty() {
        prompt.push_str("\n\nOperator-provided command input:\n");
        prompt.push_str(arguments);
    }
    let agent = state.agent.clone().with_memory_owner(&owner_id);
    match agent.execute_turn(thread_id, &prompt).await {
        Ok(message) => {
            let output = phoenix_agent::extract_message_text(&message.parts).unwrap_or_default();
            Json(json!({
                "status": "success",
                "verdict": "succeeded",
                "command": format!("/{name}"),
                "output": output,
                "data": {
                    "thread_id": thread_id.to_string(),
                    "message_id": message.id,
                    "run_id": message.run_id,
                },
            }))
            .into_response()
        }
        Err(error) => crate::phoenix_error(error),
    }
}

/// A hint for the operator when the command file cannot be read.
#[allow(dead_code)]
fn unusable() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error": "the command catalog is unusable"})),
    )
        .into_response()
}

// ---------------------------------------------------------------------------
// Lifecycle vocabulary
// ---------------------------------------------------------------------------

/// The phases a command-driven workflow may occupy.
const PHASES: [&str; 6] = ["draft", "active", "paused", "completed", "failed", "cancelled"];

/// The allowed phase transitions, defined once and served to the UI.
const TRANSITIONS: [(&str, &str); 8] = [
    ("draft", "active"),
    ("active", "paused"),
    ("paused", "active"),
    ("active", "completed"),
    ("active", "failed"),
    ("paused", "cancelled"),
    ("draft", "cancelled"),
    ("active", "cancelled"),
];

fn phase_allowed(from: &str, to: &str) -> bool {
    TRANSITIONS
        .iter()
        .any(|(allowed_from, allowed_to)| *allowed_from == from && *allowed_to == to)
}

fn allowed_targets(from: &str) -> Vec<&'static str> {
    TRANSITIONS
        .iter()
        .filter(|(allowed_from, _)| *allowed_from == from)
        .map(|(_, allowed_to)| *allowed_to)
        .collect()
}

/// The lifecycle rule set.
async fn lifecycle_rules(State(state): State<AppState>) -> Response {
    let _ = &state;
    let rules: Vec<serde_json::Value> = TRANSITIONS
        .iter()
        .map(|(from, to)| json!({"from": from, "to": to}))
        .collect();
    Json(json!({
        "source": "builtin",
        "phases": PHASES,
        "rules": rules,
        "count": rules.len(),
        "detail": "the vocabulary and its transitions are code, not operator configuration",
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
struct PhaseTransitionRequest {
    from: String,
    to: String,
    #[serde(default)]
    entity: Option<String>,
    #[serde(default)]
    reason: Option<String>,
}

/// Validate a phase transition and record it.
async fn phase_transition(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<PhaseTransitionRequest>,
) -> Response {
    if !PHASES.contains(&body.from.as_str()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": format!("`{}` is not a phase", body.from), "phases": PHASES})),
        )
            .into_response();
    }
    if !PHASES.contains(&body.to.as_str()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": format!("`{}` is not a phase", body.to), "phases": PHASES})),
        )
            .into_response();
    }
    if !phase_allowed(&body.from, &body.to) {
        return (
            StatusCode::CONFLICT,
            Json(json!({
                "error": format!("`{}` cannot transition to `{}`", body.from, body.to),
                "allowed": allowed_targets(&body.from),
            })),
        )
            .into_response();
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let id = format!(
        "phase_{}",
        uuid::Uuid::now_v7().simple()
    );
    let record = json!({
        "from": body.from,
        "to": body.to,
        "entity": body.entity,
        "reason": body.reason,
        "at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    });
    match ledger
        .put("command_phase_transition", &id, &body.to, record, Some(0))
        .await
    {
        Ok(record) => (
            StatusCode::CREATED,
            Json(json!({
                "from": body.from,
                "to": body.to,
                "allowed": true,
                "transition_id": id,
                "record": record,
            })),
        )
            .into_response(),
        Err(error) => crate::routes::parity::map_error(error),
    }
}