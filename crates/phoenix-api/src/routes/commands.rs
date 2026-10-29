//! The slash-command catalog routes.
//!
//! The catalog is a list of named prompts the operator can invoke. The built-in commands
//! are always available; a user command with the same name replaces the built-in one,
//! because the operator's definition is the one they meant.

use axum::body::to_bytes;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_identity::{Action, Permission, Principal, Resource};
use serde::Deserialize;
use serde_json::json;
use std::str::FromStr;

use regex::Regex;
use phoenix_brain::CommandCatalog;

use crate::AppState;

/// The command routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/commands", get(list_commands))
        .route("/api/commands/categories", get(list_categories))
        .route("/api/commands/search", get(search_commands))
        .route("/api/commands/execute", post(execute_command))
        .route("/api/commands/auto-trigger", post(auto_trigger_command))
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

#[derive(Debug, Deserialize)]
struct AutoTriggerRequest {
    prompt: String,
    #[serde(default)]
    phase: Option<String>,
    #[serde(default = "default_auto_execute")]
    auto_execute: bool,
    #[serde(default)]
    context: Option<serde_json::Value>,
}

fn default_auto_execute() -> bool {
    true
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

/// Route slash and lifecycle dispatch through one response adapter so every
/// caller reports execution, missing handlers, and dispatch failures uniformly.
async fn dispatch_command_value(
    state: AppState,
    principal: Principal,
    command_line: String,
    context: Option<serde_json::Value>,
) -> (StatusCode, serde_json::Value) {
    let response = execute_command(
        State(state),
        principal,
        Json(ExecuteRequest {
            command: command_line,
            context,
        }),
    )
    .await;
    let status = response.status();
    let body = match to_bytes(response.into_body(), 1024 * 1024).await {
        Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes)
            .unwrap_or_else(|_| json!({"output":"command returned an unreadable response"})),
        Err(_) => json!({"output":"command response could not be read"}),
    };
    (status, body)
}

fn command_result_value(
    status: StatusCode,
    body: serde_json::Value,
    command: &str,
) -> serde_json::Value {
    if status.is_success() {
        body
    } else if status == StatusCode::NOT_IMPLEMENTED {
        json!({
            "status": "unimplemented",
            "verdict": "not_executed_no_handler",
            "command": command,
            "output": body.get("error").and_then(serde_json::Value::as_str).unwrap_or("The selected command has no Phoenix handler."),
            "data": {"executed": false, "http_status": status.as_u16(), "details": body},
        })
    } else {
        json!({
            "status": "error",
            "verdict": "failed",
            "command": command,
            "output": body.get("error").or_else(|| body.get("detail")).and_then(serde_json::Value::as_str).unwrap_or("Phoenix could not dispatch the selected command."),
            "data": {"executed": false, "http_status": status.as_u16(), "details": body},
        })
    }
}

/// Identify lifecycle commands using Alpha's documented trigger rules. Explicit
/// slash commands and auto-executed natural-language matches dispatch through
/// Phoenix's normal authorization and execution path.
async fn auto_trigger_command(
    State(state): State<AppState>,
    principal: Principal,
    Json(request): Json<AutoTriggerRequest>,
) -> Response {
    if request.prompt.is_empty() {
        return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "prompt must not be empty");
    }
    let prompt = request.prompt.trim();
    if prompt.is_empty() {
        return Json(json!({
            "matched": false,
            "command": "",
            "phase": "general",
            "confidence": 0.0,
            "reason": "Empty prompt.",
            "rule_id": "",
            "autonomous_directives": [],
            "execution_result": null,
        }))
        .into_response();
    }

    let phase_hint = request
        .phase
        .as_deref()
        .map(str::to_ascii_lowercase)
        .filter(|phase| {
            matches!(
                phase.as_str(),
                "planning" | "research" | "swarm" | "coding" | "verification"
                    | "self_heal" | "reflection" | "schedule" | "general"
            )
        });

    let (matched, command, phase, confidence, reason, rule_id) = if prompt.starts_with('/') {
        (
            true,
            prompt.split_whitespace().next().unwrap_or_default().to_owned(),
            "general".to_owned(),
            1.0,
            "Explicit user slash command entered.".to_owned(),
            "explicit_command".to_owned(),
        )
    } else {
        match detect_lifecycle_command(prompt, phase_hint.as_deref()) {
            Some(detection) => detection,
            None => (
                false,
                String::new(),
                "general".to_owned(),
                0.0,
                "Standard conversational intent (no special slash command triggered).".to_owned(),
                "none".to_owned(),
            ),
        }
    };

    let mut autonomous_directives = Vec::new();
    let execution_result = if matched && request.auto_execute && prompt.starts_with('/') {
        let (status, body) = dispatch_command_value(
            state.clone(),
            principal,
            prompt.to_owned(),
            request.context,
        )
        .await;
        let result = command_result_value(status, body, &command);
        if let Some(directives) = result
            .get("autonomous_directives")
            .and_then(serde_json::Value::as_array)
        {
            autonomous_directives.extend(
                directives
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_owned),
            );
        }
        Some(result)
    } else if matched && request.auto_execute {
        let command_line = format!("{command} {prompt}");
        let (status, body) = dispatch_command_value(
            state,
            principal,
            command_line,
            request.context,
        )
        .await;
        let result = command_result_value(status, body, &command);
        if let Some(directives) = result
            .get("autonomous_directives")
            .and_then(serde_json::Value::as_array)
        {
            autonomous_directives.extend(
                directives
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_owned),
            );
        }
        Some(result)
    } else {
        None
    };

    if matched && !prompt.starts_with('/') {
        autonomous_directives.insert(
            0,
            format!("[AUTONOMOUS TRIGGER] Identified '{command}' ({phase}) based on: {reason}."),
        );
    }
    Json(json!({
        "matched": matched,
        "command": command,
        "phase": phase,
        "confidence": confidence,
        "reason": reason,
        "rule_id": rule_id,
        "autonomous_directives": autonomous_directives,
        "execution_result": execution_result,
    }))
    .into_response()
}

fn detect_lifecycle_command(
    prompt: &str,
    phase_hint: Option<&str>,
) -> Option<(bool, String, String, f64, String, String)> {
    const RULES: &[(&str, &str, &str, &[&str], &[&str], i32)] = &[
        (
            "auto_goal_create",
            "planning",
            "/goal create",
            &[],
            &[r"\b(?:create|start|launch|provision)\s+(?:(?:a|an|the)\s+)?(?:(?:new|autonomous|continuous|long[- ]running)\s+)*(?:goal|mission|loop)\b"],
            80,
        ),
        (
            "auto_plan_mode",
            "planning",
            "/plan mode:auto",
            &["plan", "design", "architecture", "strategy", "design pattern", "system design", "spec", "specification", "from scratch", "build a complete", "build a full"],
            &[r"how\s+should\s+we\s+design", r"(?:design|create|build)\s+(?:an?\s+)?(?:\w+\s+)?(?:architecture|system)"],
            75,
        ),
        (
            "auto_swarm_create",
            "swarm",
            "/swarm create",
            &[],
            &[r"(?:use|spawn|start|create|launch|provision|deploy)\s+(?:(?:a|the)\s+)?(?:swarm|multi-agent(?:\s+swarm)?|team)"],
            85,
        ),
        (
            "auto_research_deep",
            "research",
            "/research deep",
            &["research", "investigate", "find papers", "state of the art", "compare solutions", "crawl", "documentation for", "how does"],
            &[r"research\s+(?:about|on|into)", r"look\s+up\s+the\s+latest"],
            70,
        ),
        (
            "auto_code_refactor",
            "coding",
            "/code refactor",
            &["refactor", "restructure", "clean up code", "modularize", "rewrite function", "optimize code"],
            &[r"refactor\s+(?:the\s+)?\w+", r"clean\s+up\s+(?:the\s+)?code"],
            65,
        ),
        (
            "auto_verify_tests",
            "verification",
            "/verify tests",
            &[],
            &[r"\b(?:run|execute)\s+(?:the\s+)?(?:tests?|pytest|test suite|typecheck)\b", r"\b(?:verify|validate|check)\s+(?:that\s+)?(?:it|this|invariants|(?:all|the)\s+(?:tests?|invariants|build|code|changes?|results?))\b", r"\bcheck\s+if\s+it\s+works?\b"],
            90,
        ),
        (
            "auto_self_heal",
            "self_heal",
            "/self-heal",
            &["error", "exception", "traceback", "failed", "bug", "crash", "broken", "fix error", "repair", "remedy"],
            &[r"(?:fix|resolve)\s+(?:the\s+)?(?:error|bug|issue)", r"traceback\s+\(most\s+recent"],
            95,
        ),
        (
            "auto_learn_save",
            "reflection",
            "/learn save",
            &["remember this", "save learning", "note for future", "reflect", "good job", "lesson learned", "persist heuristic"],
            &[r"(?:remember|save)\s+(?:this\s+)?(?:rule|lesson|pattern)"],
            60,
        ),
        (
            "auto_cron_schedule",
            "schedule",
            "/cron create",
            &["schedule", "cron", "every day", "every hour", "every 5 minutes", "recurring", "interval timer"],
            &[r"every\s+\d+\s+(?:minutes?|hours?|days?)", r"run\s+(?:this\s+)?on\s+a\s+schedule"],
            70,
        ),
    ];

    let text = prompt.to_lowercase();
    let verify_negated = Regex::new(
        r"\b(?:do not|don't|dont|never|avoid|without|no need to)\s+(?:run|execute|verify|validate|check|test)\b",
    )
    .ok()?
    .is_match(&text);
    let create_negated = Regex::new(
        r"\b(?:do not|don't|dont|never|avoid|without|no need to)\s+(?:create|start|launch|provision)\b",
    )
    .ok()?
    .is_match(&text);

    let mut best: Option<(String, String, String, f64, String)> = None;
    let mut best_score = 0.0f64;
    for (rule_id, phase, command, keywords, patterns, priority) in RULES {
        if (*rule_id == "auto_verify_tests" && verify_negated)
            || (*rule_id == "auto_goal_create" && create_negated)
        {
            continue;
        }
        let mut score = if phase_hint == Some(*phase) { 0.3 } else { 0.0 };
        let mut reason = String::new();
        for pattern in *patterns {
            let regex = Regex::new(pattern).ok()?;
            if regex.is_match(&text) {
                score += 0.5;
                reason = format!("Matched pattern '{pattern}'");
                break;
            }
        }
        let matched_keywords: Vec<&str> = keywords
            .iter()
            .copied()
            .filter(|keyword| {
                let escaped = regex::escape(keyword);
                Regex::new(&format!(r"\b{escaped}\b"))
                    .is_ok_and(|regex| regex.is_match(&text))
            })
            .collect();
        if !matched_keywords.is_empty() {
            score += (matched_keywords.len() as f64 * 0.25).min(0.5);
            if reason.is_empty() {
                reason = format!("Matched keyword(s): {}", matched_keywords.join(", "));
            }
        }
        let weighted = score * (*priority as f64 / 100.0);
        if weighted > best_score {
            best_score = weighted;
            best = Some((
                (*command).to_owned(),
                (*phase).to_owned(),
                reason,
                weighted,
                (*rule_id).to_owned(),
            ));
        }
    }
    best.filter(|_| best_score >= 0.15).map(|(command, phase, reason, score, rule_id)| {
        (true, command, phase, (score * 1.5).min(1.0), reason, rule_id)
    })
}

#[cfg(test)]
mod autonomous_trigger_tests {
    use super::{command_result_value, detect_lifecycle_command, rule_for_phase};
    use axum::http::StatusCode;

    #[test]
    fn explicit_goal_creation_phrase_selects_the_alpha_trigger() {
        let detection = detect_lifecycle_command("Create a new goal for the release", None).unwrap();
        assert_eq!(detection.1, "/goal create");
        assert_eq!(detection.2, "planning");
        assert_eq!(detection.5, "auto_goal_create");
    }

    #[test]
    fn negated_verification_request_does_not_trigger_tests() {
        assert!(detect_lifecycle_command("Do not run the tests", None).is_none());
    }

    #[test]
    fn phase_hint_biases_detection_without_fabricating_an_execution() {
        let detection = detect_lifecycle_command("Please continue", Some("research")).unwrap();
        assert_eq!(detection.1, "/research deep");
        assert_eq!(detection.2, "research");
        assert!(detection.3 > 0.0);
    }

    #[test]
    fn alpha_phase_transition_resolves_default_commands() {
        assert_eq!(rule_for_phase("planning"), Some(("auto_goal_create", "/goal create")));
        assert_eq!(rule_for_phase("verification"), Some(("auto_verify_tests", "/verify tests")));
        assert_eq!(rule_for_phase("general"), None);
    }

    #[test]
    fn command_dispatch_distinguishes_missing_handler_from_other_failure() {
        let missing = command_result_value(
            StatusCode::NOT_IMPLEMENTED,
            serde_json::json!({"error":"no registered handler"}),
            "/verify tests",
        );
        assert_eq!(missing["verdict"], "not_executed_no_handler");

        let denied = command_result_value(
            StatusCode::FORBIDDEN,
            serde_json::json!({"error":"permission denied"}),
            "/verify tests",
        );
        assert_eq!(denied["verdict"], "failed");
        assert_eq!(denied["output"], "permission denied");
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
    let phases = [
        "planning",
        "research",
        "swarm",
        "coding",
        "verification",
        "self_heal",
        "reflection",
        "schedule",
        "general",
    ];
    let rules = vec![
        json!({"rule_id":"auto_goal_create","phase":"planning","target_command":"/goal create","description":"Decomposes an explicitly requested long-running objective","keywords":[],"priority":80}),
        json!({"rule_id":"auto_plan_mode","phase":"planning","target_command":"/plan mode:auto","description":"Selects planning mode for architecture and multi-step design requests","keywords":["plan","design","architecture","strategy","design pattern","system design","spec","specification","from scratch","build a complete","build a full"],"priority":75}),
        json!({"rule_id":"auto_swarm_create","phase":"swarm","target_command":"/swarm create","description":"Selects swarm creation when explicitly requested","keywords":[],"priority":85}),
        json!({"rule_id":"auto_research_deep","phase":"research","target_command":"/research deep","description":"Selects deeper research for investigation requests","keywords":["research","investigate","find papers","state of the art","compare solutions","crawl","documentation for","how does"],"priority":70}),
        json!({"rule_id":"auto_code_refactor","phase":"coding","target_command":"/code refactor","description":"Selects code refactoring for restructuring requests","keywords":["refactor","restructure","clean up code","modularize","rewrite function","optimize code"],"priority":65}),
        json!({"rule_id":"auto_verify_tests","phase":"verification","target_command":"/verify tests","description":"Selects verification for explicit test and validation requests","keywords":[],"priority":90}),
        json!({"rule_id":"auto_self_heal","phase":"self_heal","target_command":"/self-heal","description":"Selects recovery for error and repair requests","keywords":["error","exception","traceback","failed","bug","crash","broken","fix error","repair","remedy"],"priority":95}),
        json!({"rule_id":"auto_learn_save","phase":"reflection","target_command":"/learn save","description":"Selects learning capture for reflection and retention requests","keywords":["remember this","save learning","note for future","reflect","good job","lesson learned","persist heuristic"],"priority":60}),
        json!({"rule_id":"auto_cron_schedule","phase":"schedule","target_command":"/cron create","description":"Selects schedule creation for recurring task requests","keywords":["schedule","cron","every day","every hour","every 5 minutes","recurring","interval timer"],"priority":70}),
    ];
    Json(json!({
        "source": "builtin",
        "phases": phases,
        "rules": rules,
        "count": rules.len(),
        "state_transitions": TRANSITIONS.iter().map(|(from, to)| json!({"from": from, "to": to})).collect::<Vec<_>>(),
        "detail": "Alpha lifecycle triggers are built in; Phoenix from/to state transitions remain available as a separate compatibility surface",
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
struct PhaseTransitionRequest {
    #[serde(default)]
    phase: Option<String>,
    #[serde(default)]
    details: Option<String>,
    #[serde(default)]
    context: Option<serde_json::Value>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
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
    // Alpha's endpoint is a phase-trigger dispatcher. Keep the older Phoenix
    // from/to state-transition payload as a compatibility path below.
    if let Some(phase) = body.phase.as_deref() {
        let phase = phase.trim().to_ascii_lowercase();
        if !matches!(phase.as_str(), "planning" | "research" | "swarm" | "coding" | "verification" | "self_heal" | "reflection" | "schedule" | "general") {
            return crate::api_error(
                StatusCode::BAD_REQUEST,
                "phase must be one of planning, research, swarm, coding, verification, self_heal, reflection, schedule, general",
            );
        }
        let Some((rule_id, command)) = rule_for_phase(&phase) else {
            return Json(json!({
                "matched": false,
                "command": "",
                "phase": phase,
                "confidence": 0.0,
                "reason": format!("No rules for phase {phase}"),
                "rule_id": "",
                "autonomous_directives": [],
                "execution_result": null,
            }))
            .into_response();
        };
        let details = body.details.as_deref().unwrap_or_default().trim();
        let command_line = if details.is_empty() {
            command.to_owned()
        } else {
            format!("{command} {details}")
        };
        let (status, execution_body) = dispatch_command_value(
            state,
            principal,
            command_line,
            body.context,
        )
        .await;
        let directives = vec![format!(
            "[AUTONOMOUS PHASE TRANSITION: {}] Selected '{}' for dispatch through Phoenix's authorized command path.",
            phase.to_ascii_uppercase(),
            command
        )];
        let result = command_result_value(status, execution_body, command);
        return Json(json!({
            "matched": true,
            "command": command,
            "phase": phase,
            "confidence": 1.0,
            "reason": format!("Lifecycle transition to {phase}"),
            "rule_id": rule_id,
            "autonomous_directives": directives,
            "execution_result": result,
        }))
        .into_response();
    }

    let (Some(from), Some(to)) = (body.from.as_deref(), body.to.as_deref()) else {
        return crate::api_error(StatusCode::BAD_REQUEST, "provide `phase` and `details` (Alpha contract), or both legacy `from` and `to` fields");
    };
    if !PHASES.contains(&from) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": format!("`{from}` is not a phase"), "phases": PHASES})),
        )
            .into_response();
    }
    if !PHASES.contains(&to) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": format!("`{to}` is not a phase"), "phases": PHASES})),
        )
            .into_response();
    }
    if !phase_allowed(from, to) {
        return (
            StatusCode::CONFLICT,
            Json(json!({
                "error": format!("`{from}` cannot transition to `{to}`"),
                "allowed": allowed_targets(from),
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
        "from": from,
        "to": to,
        "entity": body.entity,
        "reason": body.reason,
        "at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    });
    match ledger
        .put_and_append_event(
            "command_phase_transition",
            &id,
            to,
            record,
            Some(0),
            "phase_transition_recorded",
            json!({"from": from, "to": to}),
        )
        .await
    {
        Ok((record, _event)) => (
            StatusCode::CREATED,
            Json(json!({
                "from": from,
                "to": to,
                "allowed": true,
                "transition_id": id,
                "record": record,
            })),
        )
            .into_response(),
        Err(error) => crate::routes::parity::map_error(error),
    }
}

/// Alpha's phase engine selects the first default rule for each phase.
/// Phoenix dispatches it through the command catalog, which reports an explicit
/// no-handler result unless a real Phoenix prompt/system command is registered.
fn rule_for_phase(phase: &str) -> Option<(&'static str, &'static str)> {
    match phase {
        "planning" => Some(("auto_goal_create", "/goal create")),
        "research" => Some(("auto_research_deep", "/research deep")),
        "swarm" => Some(("auto_swarm_create", "/swarm create")),
        "coding" => Some(("auto_code_refactor", "/code refactor")),
        "verification" => Some(("auto_verify_tests", "/verify tests")),
        "self_heal" => Some(("auto_self_heal", "/self-heal")),
        "reflection" => Some(("auto_learn_save", "/learn save")),
        "schedule" => Some(("auto_cron_schedule", "/cron create")),
        _ => None,
    }
}
