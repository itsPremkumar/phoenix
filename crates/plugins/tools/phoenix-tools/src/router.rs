//! Tools Plugin API Routes.
//!
//! Provides namespaced HTTP endpoints for Phoenix Tools & MCP services:
//! `/api/plugins/phoenix.tools.core/v1/*`

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

use crate::lifecycle::{ApprovalState, Origin, SessionMode, ToolInvocation};
use crate::ToolRegistry;

#[derive(Clone)]
pub struct ToolsApiState {
    pub registry: Arc<ToolRegistry>,
}

#[derive(Debug, Deserialize)]
pub struct InvokeToolRequest {
    pub tool: String,
    pub arguments: Value,
    pub call_id: Option<String>,
    pub thread_id: Option<String>,
    pub run_id: Option<String>,
    pub owner_id: Option<String>,
}

pub fn create_router(registry: Arc<ToolRegistry>) -> Router {
    let state = Arc::new(ToolsApiState { registry });

    Router::new()
        .route("/health", get(health_check))
        .route("/specs", get(list_specs))
        .route("/catalog", get(catalog_handler))
        .route("/tools", get(list_compat_tools))
        .route("/tools/visible", get(list_compat_visible_tools))
        .route("/toolsets", get(list_compat_toolsets))
        .route("/invoke", post(invoke_handler))
        .route("/mcp/spend", get(mcp_spend_handler))
        .with_state(state)
}

/// The compatibility API's complete tool list envelope.
pub fn tools_json(registry: &ToolRegistry) -> Value {
    json!({"data": registry.specs()})
}

/// The compatibility API's model-visible and deferred tool list envelope.
pub fn visible_tools_json(registry: &ToolRegistry) -> Value {
    let plan = registry.tool_search_plan();
    let visible_specs = registry.visible_specs();
    let visible = visible_specs
        .iter()
        .map(|spec| spec.name.as_str())
        .collect::<Vec<_>>();
    let deferred = plan
        .deferred
        .iter()
        .map(|spec| spec.name.as_str())
        .collect::<Vec<_>>();
    json!({
        "data": visible_specs,
        "visible": visible,
        "deferred": deferred,
        "tool_search": registry.tool_search_config().mode.as_str(),
    })
}

/// The compatibility API's toolset summary envelope.
pub fn toolsets_json(registry: &ToolRegistry) -> Value {
    let toolsets = registry.toolsets();
    let active = toolsets
        .active_summary()
        .unwrap_or_default()
        .into_iter()
        .map(|(name, tools)| json!({"name": name, "tools": tools}))
        .collect::<Vec<_>>();
    let known = toolsets
        .names()
        .into_iter()
        .map(|name| {
            json!({
                "name": name,
                "description": toolsets.description(&name).unwrap_or_default(),
                "enabled": toolsets.is_enabled(&name),
            })
        })
        .collect::<Vec<_>>();
    json!({"data": known, "active": active})
}

async fn list_compat_tools(State(state): State<Arc<ToolsApiState>>) -> Json<Value> {
    Json(tools_json(&state.registry))
}

async fn list_compat_visible_tools(State(state): State<Arc<ToolsApiState>>) -> Json<Value> {
    Json(visible_tools_json(&state.registry))
}

async fn list_compat_toolsets(State(state): State<Arc<ToolsApiState>>) -> Json<Value> {
    Json(toolsets_json(&state.registry))
}

async fn health_check() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "plugin": "phoenix.tools.core",
        "tier": "execution_mesh"
    }))
}

async fn list_specs(State(state): State<Arc<ToolsApiState>>) -> impl IntoResponse {
    let specs = state.registry.specs();
    Json(json!({
        "count": specs.len(),
        "tools": specs
    }))
}

async fn catalog_handler(State(state): State<Arc<ToolsApiState>>) -> impl IntoResponse {
    let specs = state.registry.specs();
    let categories: std::collections::BTreeSet<_> = specs
        .iter()
        .map(|s| s.name.split('_').next().unwrap_or("general").to_string())
        .collect();

    Json(json!({
        "tool_count": specs.len(),
        "categories": categories,
        "tools": specs.into_iter().map(|s| json!({
            "name": s.name,
            "description": s.description,
            "risk": format!("{:?}", s.risk),
            "idempotent": s.idempotent
        })).collect::<Vec<_>>()
    }))
}

async fn invoke_handler(
    State(state): State<Arc<ToolsApiState>>,
    Json(payload): Json<InvokeToolRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let call_id = payload
        .call_id
        .unwrap_or_else(|| format!("call_{}", uuid::Uuid::new_v4()));
    let cancellation = CancellationToken::new();

    let thread_id = payload
        .thread_id
        .and_then(|s| s.parse::<phoenix_core::ThreadId>().ok());
    let run_id = payload
        .run_id
        .and_then(|s| s.parse::<phoenix_core::RunId>().ok());

    let invocation = ToolInvocation {
        call_id: call_id.clone(),
        tool: payload.tool,
        arguments: payload.arguments,
        approval: ApprovalState::NotRequired,
        cancellation,
        thread_id,
        run_id,
        owner_id: payload.owner_id,
        origin: Origin::LoopRun,
        mode: SessionMode::Default,
        environment_overrides: BTreeMap::new(),
        process_start_only: false,
    };

    let outcome = state.registry.invoke(invocation).await;
    Ok(Json(json!({
        "call_id": call_id,
        "status": "completed",
        "decision": format!("{:?}", outcome.decision),
        "output": {
            "content": outcome.output().content,
            "structured": outcome.output().structured,
            "is_error": outcome.output().is_error,
        }
    })))
}

async fn mcp_spend_handler(State(state): State<Arc<ToolsApiState>>) -> impl IntoResponse {
    let _mcp = state.registry.mcp_registry();
    Json(json!({
        "status": "active",
        "mcp_enabled": true
    }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn compatibility_catalogues_keep_the_expected_envelopes() {
        let registry = crate::ToolRegistry::new(&[], true, &[]).unwrap();
        assert!(super::tools_json(&registry)["data"].is_array());
        let visible = super::visible_tools_json(&registry);
        assert!(visible["data"].is_array());
        assert!(visible["visible"].is_array());
        assert!(visible["deferred"].is_array());
        let toolsets = super::toolsets_json(&registry);
        assert!(toolsets["data"].is_array());
        assert!(toolsets["active"].is_array());
    }
}
