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

use phoenix_api_kernel::AppState;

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

#[derive(Debug, Deserialize)]
pub struct PanelQuery {
    #[serde(default)]
    pub task: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ExpertRequest {
    #[serde(flatten)]
    pub expert: Expert,
}

#[derive(Debug, Deserialize)]
pub struct RouteRequest {
    pub task: String,
}

#[derive(Debug, Deserialize)]
pub struct PlanRequest {
    pub query: String,
    #[serde(default)]
    pub allowlist: Vec<String>,
    #[serde(default)]
    pub max_fan_out: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct SearchRequest {
    pub pattern: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub replacement: Option<String>,
}

async fn panel_service(
    state: &AppState,
) -> Result<std::sync::Arc<phoenix_agent::experts::ExpertPanelService>, Response> {
    if let Some(status) = state
        .plugin_statuses
        .iter()
        .find(|status| status.id == "phoenix.experts.panel")
    {
        if status.state != phoenix_plugins::PluginState::Active {
            return Err(phoenix_api_kernel::api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "the experts panel plugin is not active",
            ));
        }
        return state.tools.runtime_service().ok_or_else(|| {
            phoenix_api_kernel::api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "the experts panel plugin did not publish its service",
            )
        });
    }
    let service = std::sync::Arc::new(phoenix_agent::experts::ExpertPanelService::new(
        std::sync::Arc::new(state.store.clone()),
    ));
    service.initialize(default_panel()).await.map_err(|error| {
        phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message())
    })?;
    Ok(service)
}

async fn list_experts(State(state): State<AppState>, Query(query): Query<PanelQuery>) -> Response {
    let panel_service = match panel_service(&state).await {
        Ok(service) => service,
        Err(response) => return response,
    };
    let panel = match panel_service.snapshot().await {
        Ok(panel) => panel,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            )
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

async fn add_expert(State(state): State<AppState>, Json(body): Json<ExpertRequest>) -> Response {
    let service = match panel_service(&state).await {
        Ok(service) => service,
        Err(response) => return response,
    };
    match service.add(body.expert).await {
        Ok(panel) => Json(json!({"data": {"experts": panel.experts}})).into_response(),
        Err(phoenix_core::PhoenixError::Invalid(reason)) => {
            phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &reason)
        }
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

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
        Ok(None) => {
            phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no expert with that identifier")
        }
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

async fn route_task(State(state): State<AppState>, Json(body): Json<RouteRequest>) -> Response {
    let service = match panel_service(&state).await {
        Ok(service) => service,
        Err(response) => return response,
    };
    let routing = match service.route(&body.task).await {
        Ok(routing) => routing,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            )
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

async fn plan_sources(State(_state): State<AppState>, Json(body): Json<PlanRequest>) -> Response {
    let config = AgentEyeConfig {
        allowlist: body.allowlist,
        max_fan_out: body.max_fan_out.unwrap_or(8).clamp(1, 64),
    };
    let plan = agent_eye::plan(&body.query, &config);
    Json(json!({"data": plan})).into_response()
}

async fn search_ast(State(state): State<AppState>, Json(body): Json<SearchRequest>) -> Response {
    let pattern = match ast_grep::parse_pattern(&body.pattern) {
        Ok(pattern) => pattern,
        Err(reason) => return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, reason),
    };
    let roots = state.config.security.workspace_roots.clone();
    let Some(root) = roots.first().cloned() else {
        return phoenix_api_kernel::api_error(
            StatusCode::CONFLICT,
            "no workspace root is configured to search in",
        );
    };
    let target = match &body.path {
        Some(path) => {
            let candidate = std::path::Path::new(path.trim());
            if candidate.is_absolute() || path.trim().split(['/', '\\']).any(|part| part == "..") {
                return phoenix_api_kernel::api_error(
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
            let changed = match rewrite_tree_off_executor(
                target,
                pattern.clone(),
                replacement.clone(),
                limits.clone(),
            )
            .await
            {
                Ok(changed) => changed,
                Err(reason) => {
                    return phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, reason)
                }
            };
            Json(json!({"data": {"pattern": pattern.describe(), "changed": changed}}))
                .into_response()
        }
        None => {
            let matches = match read_matches_off_executor(target, pattern.clone(), limits).await {
                Ok(matches) => matches,
                Err(reason) => {
                    return phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, reason)
                }
            };
            Json(json!({"data": {"pattern": pattern.describe(), "matches": matches}}))
                .into_response()
        }
    }
}

/// Run the synchronous rewrite walk on the blocking pool so a long scan never
/// parks a tokio worker. The limits and the returned count are unchanged.
async fn rewrite_tree_off_executor(
    target: std::path::PathBuf,
    pattern: ast_grep::Pattern,
    replacement: String,
    limits: ast_grep::SearchLimits,
) -> Result<usize, String> {
    match tokio::task::spawn_blocking(move || {
        ast_grep::rewrite_tree(&target, &pattern, &replacement, &limits)
    })
    .await
    {
        Ok(result) => result,
        Err(error) => Err(format!(
            "the ast-grep rewrite task could not be joined: {error}"
        )),
    }
}

/// Run the synchronous search walk on the blocking pool so a long scan never
/// parks a tokio worker. The limits and the returned matches are unchanged.
async fn read_matches_off_executor(
    target: std::path::PathBuf,
    pattern: ast_grep::Pattern,
    limits: ast_grep::SearchLimits,
) -> Result<Vec<serde_json::Value>, String> {
    match tokio::task::spawn_blocking(move || read_matches(&target, &pattern, &limits)).await {
        Ok(result) => result,
        Err(error) => Err(format!(
            "the ast-grep search task could not be joined: {error}"
        )),
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_WORKSPACE: AtomicU64 = AtomicU64::new(0);

    /// A throwaway directory tree under the OS temp directory.
    struct TempWorkspace {
        root: PathBuf,
    }

    impl TempWorkspace {
        fn new(tag: &str) -> Self {
            let unique = NEXT_WORKSPACE.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "phoenix-ast-grep-{tag}-{}-{unique}",
                std::process::id()
            ));
            std::fs::create_dir_all(&root).expect("create temp workspace");
            Self { root }
        }

        fn write(&self, relative: &str, content: &str) {
            let path = self.root.join(relative);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("create fixture parent");
            }
            std::fs::write(path, content).expect("write fixture");
        }

        fn path(&self) -> &Path {
            &self.root
        }
    }

    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            if let Err(error) = std::fs::remove_dir_all(&self.root) {
                eprintln!("could not remove {}: {error}", self.root.display());
            }
        }
    }

    const SOURCE: &str = "fn main() {\n    compute(1, nested(2));\n}\n";

    #[tokio::test]
    async fn an_offloaded_search_returns_exactly_the_synchronous_matches() {
        let workspace = TempWorkspace::new("search-parity");
        workspace.write("src/main.rs", SOURCE);
        workspace.write("src/deep/lib.rs", "helper(3);\n");
        workspace.write("target/generated.rs", "ignored(1);\n");
        workspace.write(".hidden/secret.rs", "hidden(1);\n");
        workspace.write("node_modules/pkg/index.js", "vendored(1);\n");
        let pattern = ast_grep::parse_pattern("call $FUNC($$$ARGS)").expect("pattern");
        let limits = ast_grep::SearchLimits::default();
        let synchronous =
            read_matches(workspace.path(), &pattern, &limits).expect("synchronous search");
        let offloaded = read_matches_off_executor(workspace.path().to_path_buf(), pattern, limits)
            .await
            .expect("offloaded search");
        assert_eq!(offloaded, synchronous);
        assert!(!synchronous.is_empty());
        for found in &synchronous {
            let path = found["path"].as_str().expect("path");
            assert!(!path.contains("target"), "{path}");
            assert!(!path.contains("node_modules"), "{path}");
            assert!(!path.contains(".hidden"), "{path}");
        }
    }

    #[tokio::test]
    async fn the_offloaded_search_keeps_the_match_limit() {
        let workspace = TempWorkspace::new("search-limits");
        workspace.write("many.rs", "one(1);\ntwo(2);\nthree(3);\n");
        let pattern = ast_grep::parse_pattern("call $FUNC($$$ARGS)").expect("pattern");
        let limits = ast_grep::SearchLimits {
            max_matches: 2,
            ..ast_grep::SearchLimits::default()
        };
        let found = read_matches_off_executor(workspace.path().to_path_buf(), pattern, limits)
            .await
            .expect("search");
        assert_eq!(found.len(), 2);
    }

    #[tokio::test]
    async fn an_offloaded_rewrite_changes_the_same_files_as_the_synchronous_walk() {
        let synchronous_workspace = TempWorkspace::new("rewrite-sync");
        let offloaded_workspace = TempWorkspace::new("rewrite-async");
        for workspace in [&synchronous_workspace, &offloaded_workspace] {
            workspace.write("src/main.rs", SOURCE);
            workspace.write("src/other.rs", "compute(4);\n");
        }
        let pattern = ast_grep::parse_pattern("call compute($$$ARGS)").expect("pattern");
        let limits = ast_grep::SearchLimits::default();
        let synchronous =
            ast_grep::rewrite_tree(synchronous_workspace.path(), &pattern, "compute()", &limits)
                .expect("synchronous rewrite");
        let offloaded = rewrite_tree_off_executor(
            offloaded_workspace.path().to_path_buf(),
            pattern,
            "compute()".to_string(),
            limits,
        )
        .await
        .expect("offloaded rewrite");
        assert_eq!(offloaded, synchronous);
        assert_eq!(offloaded, 2);
        for file in ["src/main.rs", "src/other.rs"] {
            let left = std::fs::read_to_string(synchronous_workspace.path().join(file))
                .expect("synchronous file");
            let right = std::fs::read_to_string(offloaded_workspace.path().join(file))
                .expect("offloaded file");
            assert_eq!(left, right);
        }
    }
}
