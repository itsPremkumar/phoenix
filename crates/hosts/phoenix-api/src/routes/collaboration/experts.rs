//! The expert panel, the subagent presets, the live-source plane and the structural
//! search and rewrite.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_agent::experts::{default_panel, Expert};
use phoenix_agent::presets::PRESETS;
use phoenix_tools::agent_eye::{self, AgentEyeConfig};
use phoenix_tools::ast_grep;
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The expert and source routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/experts", get(list_experts).post(add_expert))
        .route("/api/experts/route", post(route_task))
        .route("/api/experts/{id}", axum::routing::delete(remove_expert))
        .route("/api/presets", get(list_presets))
        .route("/api/subagents/extensions", get(list_subagent_extensions))
        .route("/api/live-sources", get(list_sources))
        .route("/api/live-sources/plan", post(plan_sources))
        .route("/api/ast-grep/search", post(search_ast))
}

/// The query for the panel.
#[derive(Debug, Deserialize)]
pub struct PanelQuery {
    /// The task to route.
    #[serde(default)]
    pub task: Option<String>,
}

/// The body of an expert.
#[derive(Debug, Deserialize)]
pub struct ExpertRequest {
    /// The expert.
    #[serde(flatten)]
    pub expert: Expert,
}

/// The body of a routing request.
#[derive(Debug, Deserialize)]
pub struct RouteRequest {
    /// The task to route.
    pub task: String,
}

/// The body of a plan request.
#[derive(Debug, Deserialize)]
pub struct PlanRequest {
    /// The query.
    pub query: String,
    /// The operator's allowlist.
    #[serde(default)]
    pub allowlist: Vec<String>,
    /// The most sources the query may reach.
    #[serde(default)]
    pub max_fan_out: Option<usize>,
}

/// The body of a search.
#[derive(Debug, Deserialize)]
pub struct SearchRequest {
    /// The pattern to look for.
    pub pattern: String,
    /// The path to search, relative to the workspace root.
    #[serde(default)]
    pub path: Option<String>,
    /// The replacement to write. Without one the search only reads.
    #[serde(default)]
    pub replacement: Option<String>,
}

/// Resolve the lifecycle-managed panel. Routers assembled without the standard host retain the
/// historic default catalog for embedding and compatibility tests.
async fn panel_service(
    state: &AppState,
) -> Result<std::sync::Arc<phoenix_agent::experts::ExpertPanelService>, Response> {
    if let Some(status) = state
        .plugin_statuses
        .iter()
        .find(|status| status.id == "phoenix.experts.panel")
    {
        if status.state != phoenix_plugins::PluginState::Active {
            return Err(crate::api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "the experts panel plugin is not active",
            ));
        }
        return state.tools.runtime_service().ok_or_else(|| {
            crate::api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "the experts panel plugin did not publish its service",
            )
        });
    }
    let service = std::sync::Arc::new(phoenix_agent::experts::ExpertPanelService::new(
        std::sync::Arc::new(state.store.clone()),
    ));
    service.initialize(default_panel()).await.map_err(|error| {
        crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message())
    })?;
    Ok(service)
}

/// The experts of the panel.
async fn list_experts(State(state): State<AppState>, Query(query): Query<PanelQuery>) -> Response {
    let panel_service = match panel_service(&state).await {
        Ok(service) => service,
        Err(response) => return response,
    };
    let panel = match panel_service.snapshot().await {
        Ok(panel) => panel,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message())
        }
    };
    let data = json!({
        "experts": panel.experts,
        "routing": match &query.task {
            Some(task) => panel
                .route(task)
                .into_iter()
                .map(|routing| serde_json::to_value(routing).unwrap_or(serde_json::Value::Null))
                .collect::<Vec<_>>(),
            None => Vec::new(),
        },
    });
    Json(json!({"data": data})).into_response()
}

/// Add an expert to the panel.
async fn add_expert(State(state): State<AppState>, Json(body): Json<ExpertRequest>) -> Response {
    let service = match panel_service(&state).await {
        Ok(service) => service,
        Err(response) => return response,
    };
    match service.add(body.expert).await {
        Ok(panel) => Json(json!({"data": {"experts": panel.experts}})).into_response(),
        Err(phoenix_core::PhoenixError::Invalid(reason)) => {
            crate::api_error(StatusCode::BAD_REQUEST, &reason)
        }
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Take an expert off the panel.
async fn remove_expert(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let service = match panel_service(&state).await {
        Ok(service) => service,
        Err(response) => return response,
    };
    match service.remove(&id).await {
        Ok(Some(panel)) => {
            Json(json!({"data": {"removed": id, "experts": panel.experts}})).into_response()
        }
        Ok(None) => crate::api_error(StatusCode::NOT_FOUND, "no expert with that identifier"),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Route a task to the experts that match it.
async fn route_task(State(state): State<AppState>, Json(body): Json<RouteRequest>) -> Response {
    let service = match panel_service(&state).await {
        Ok(service) => service,
        Err(response) => return response,
    };
    let routing = match service.route(&body.task).await {
        Ok(routing) => routing,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message())
        }
    };
    Json(json!({
        "data": {
            "task": body.task,
            "routing": routing,
        }
    }))
    .into_response()
}

/// The subagent presets.
async fn list_presets(State(state): State<AppState>) -> Response {
    let mut presets: Vec<serde_json::Value> = state
        .agent
        .subagent_extensions()
        .list(Some(phoenix_agent::SubagentExtensionKind::Preset))
        .into_iter()
        .filter_map(|extension| extension.preset)
        .map(|preset| {
            let soul = expanded_preset_soul(&preset);
            json!({
                "id": preset.id,
                "name": preset.name,
                "description": preset.description,
                "role": preset.role,
                "soul": soul,
                "guidelines": preset.guidelines,
                "max_steps": preset.max_steps,
                "budget": preset.budget,
            })
        })
        .collect();
    // Compatibility for API states assembled directly in tests or embedding applications
    // without any plugin inventory. A composed host's active catalog is authoritative, even
    // when it intentionally contains no preset contributions.
    if presets.is_empty() && state.plugin_statuses.is_empty() {
        presets = PRESETS
            .iter()
            .map(|preset| {
                json!({
                    "id": preset.id,
                    "name": preset.name,
                    "description": preset.description,
                    "role": preset.role,
                    "max_steps": preset.max_steps,
                    "guidelines": preset.guidelines,
                    "soul": preset.soul_text(),
                    "budget": preset.budget(),
                })
            })
            .collect();
    }
    Json(json!({"data": presets})).into_response()
}

/// The active, non-secret subagent extension catalog used by this agent runtime.
async fn list_subagent_extensions(State(state): State<AppState>) -> Response {
    let data = state
        .agent
        .subagent_extensions()
        .list(None)
        .into_iter()
        .map(|mut extension| {
            if let Some(preset) = extension.preset.as_mut() {
                preset.soul = expanded_preset_soul(preset);
            }
            extension
        })
        .collect::<Vec<_>>();
    Json(json!({
        "data": data
    }))
    .into_response()
}

/// Preserve the existing API representation while the internal plugin contract keeps prompt
/// text and its guidance as separate fields.
fn expanded_preset_soul(preset: &phoenix_agent::SubagentPresetDefinition) -> String {
    let mut soul = preset.soul.clone();
    if !preset.guidelines.is_empty() {
        soul.push_str("\n\nRules:\n");
        for guideline in &preset.guidelines {
            soul.push_str("- ");
            soul.push_str(guideline);
            soul.push('\n');
        }
    }
    soul
}

/// The catalogue of live sources.
async fn list_sources(State(_state): State<AppState>) -> Response {
    let sources: Vec<serde_json::Value> = agent_eye::CATALOG
        .iter()
        .map(|source| {
            json!({
                "id": source.id,
                "name": source.name,
                "category": source.category.as_str(),
                "endpoint": source.endpoint,
            })
        })
        .collect();
    Json(json!({"data": sources})).into_response()
}

/// Plan a live-source query.
async fn plan_sources(State(_state): State<AppState>, Json(body): Json<PlanRequest>) -> Response {
    let config = AgentEyeConfig {
        allowlist: body.allowlist,
        max_fan_out: body.max_fan_out.unwrap_or(8).clamp(1, 64),
    };
    let plan = agent_eye::plan(&body.query, &config);
    Json(json!({"data": plan})).into_response()
}

/// Search the workspace structurally, and rewrite what it finds.
async fn search_ast(State(state): State<AppState>, Json(body): Json<SearchRequest>) -> Response {
    let pattern = match ast_grep::parse_pattern(&body.pattern) {
        Ok(pattern) => pattern,
        Err(reason) => return crate::api_error(StatusCode::BAD_REQUEST, reason),
    };
    let roots = state.config.security.workspace_roots.clone();
    let Some(root) = roots.first().cloned() else {
        return crate::api_error(
            StatusCode::CONFLICT,
            "no workspace root is configured to search in",
        );
    };
    let target = match &body.path {
        Some(path) => {
            let candidate = std::path::Path::new(path.trim());
            if candidate.is_absolute() || path.trim().split(['/', '\\']).any(|part| part == "..") {
                return crate::api_error(
                    StatusCode::BAD_REQUEST,
                    "the path must be relative to the workspace root",
                );
            }
            root.join(candidate)
        }
        None => root.clone(),
    };
    let limits = ast_grep::SearchLimits::default();
    match &body.replacement {
        Some(replacement) => {
            let changed = match ast_grep::rewrite_tree(&target, &pattern, replacement, &limits) {
                Ok(changed) => changed,
                Err(reason) => return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, reason),
            };
            Json(json!({"data": {"pattern": pattern.describe(), "changed": changed}}))
                .into_response()
        }
        None => {
            let matches = match read_matches(&target, &pattern, &limits) {
                Ok(matches) => matches,
                Err(reason) => return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, reason),
            };
            Json(json!({"data": {"pattern": pattern.describe(), "matches": matches}}))
                .into_response()
        }
    }
}

/// Read the matches of a pattern under a path.
fn read_matches(
    target: &std::path::Path,
    pattern: &ast_grep::Pattern,
    limits: &ast_grep::SearchLimits,
) -> Result<Vec<serde_json::Value>, String> {
    let mut found = Vec::new();
    let mut files = 0usize;
    let mut stack = vec![target.to_path_buf()];
    while let Some(path) = stack.pop() {
        if path.is_file() {
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            for found_match in ast_grep::search(&content, pattern) {
                found.push(json!({
                    "path": path.to_string_lossy(),
                    "start_line": found_match.start_line,
                    "end_line": found_match.end_line,
                    "text": found_match.text,
                    "captures": found_match.captures,
                }));
                if found.len() >= limits.max_matches {
                    return Ok(found);
                }
            }
            continue;
        }
        let Ok(listing) = std::fs::read_dir(&path) else {
            continue;
        };
        for entry in listing.flatten() {
            let child = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if child.is_dir() {
                if name.starts_with('.') || name == "target" || name == "node_modules" {
                    continue;
                }
                stack.push(child);
                continue;
            }
            if files >= limits.max_files {
                return Ok(found);
            }
            files += 1;
            stack.push(child);
        }
    }
    Ok(found)
}
