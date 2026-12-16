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

pub fn tools_json(registry: &ToolRegistry) -> Value {
    json!({"data": registry.specs()})
}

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

pub fn toolsets_json(registry: &ToolRegistry) -> Value {
    // The catalogue is the source of truth: a toolset may only advertise the
    // tools this composition actually registered and can call.
    let registered: std::collections::BTreeSet<String> = registry
        .specs()
        .into_iter()
        .map(|spec| spec.name)
        .collect();
    let entries = registry.toolsets().availability(&registered);
    let active = entries
        .iter()
        .filter(|entry| entry.enabled())
        .map(|entry| json!({"name": &entry.name, "tools": &entry.tools}))
        .collect::<Vec<_>>();
    let known = entries
        .iter()
        .map(|entry| {
            json!({
                "name": &entry.name,
                "description": &entry.description,
                "enabled": entry.enabled(),
                "selected": entry.selected,
                "tools": &entry.tools,
                "unavailable_tools": &entry.unavailable,
                "reason": entry.reason(),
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
    use super::*;
    use crate::ToolPolicyConfig;

    fn toolset_entry<'a>(toolsets: &'a Value, name: &str) -> &'a Value {
        toolsets["data"]
            .as_array()
            .expect("data is a list")
            .iter()
            .find(|entry| entry["name"] == name)
            .unwrap_or_else(|| panic!("toolset `{name}` is listed"))
    }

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

    #[test]
    fn toolsets_never_advertise_tools_the_composition_did_not_register() {
        let dir = tempfile::tempdir().unwrap();
        // Shell is off by policy: allow_shell=false, no allowlist.
        let registry = crate::ToolRegistry::with_policy(&ToolPolicyConfig {
            roots: vec![dir.path().to_path_buf()],
            ..Default::default()
        })
        .unwrap();
        let toolsets = super::toolsets_json(&registry);

        let shell = toolset_entry(&toolsets, "shell");
        assert_eq!(shell["selected"], true);
        assert_eq!(shell["enabled"], false);
        assert_eq!(shell["tools"], json!([]));
        let unavailable = shell["unavailable_tools"].as_array().expect("a list");
        for tool in [
            "shell_exec",
            "exec_command",
            "write_stdin",
            "request_permissions",
        ] {
            assert!(
                unavailable.iter().any(|name| name == tool),
                "`{tool}` must be reported unavailable: {shell}"
            );
        }
        assert!(
            shell["reason"].as_str().is_some_and(|reason| {
                reason.contains("registered") && reason.contains("policy or configuration")
            }),
            "{shell}"
        );

        let active = toolsets["active"].as_array().expect("a list");
        assert!(
            !active.iter().any(|entry| entry["name"] == "shell"),
            "shell must not be active when none of its tools are registered"
        );
        let registered: Vec<String> = registry.specs().into_iter().map(|spec| spec.name).collect();
        for entry in active {
            for tool in entry["tools"].as_array().expect("a list") {
                let tool = tool.as_str().expect("tool names are strings");
                assert!(
                    registered.iter().any(|name| name == tool),
                    "active toolset {entry} advertises unregistered `{tool}`"
                );
            }
        }
    }

    #[test]
    fn an_enabled_toolset_lists_its_registered_tools() {
        let dir = tempfile::tempdir().unwrap();
        let registry = crate::ToolRegistry::with_policy(&ToolPolicyConfig {
            roots: vec![dir.path().to_path_buf()],
            allow_shell: true,
            process_sandbox: phoenix_core::ProcessSandboxMode::TrustedLocal,
            shell_allowlist: vec!["cargo".into()],
            ..Default::default()
        })
        .unwrap();
        let toolsets = super::toolsets_json(&registry);

        let shell = toolset_entry(&toolsets, "shell");
        assert_eq!(shell["enabled"], true);
        assert_eq!(shell["unavailable_tools"], json!([]));
        assert!(
            shell["reason"].is_null(),
            "an enabled toolset needs no reason: {shell}"
        );

        let active = toolsets["active"].as_array().expect("a list");
        let shell = active
            .iter()
            .find(|entry| entry["name"] == "shell")
            .expect("shell is active");
        assert_eq!(shell["tools"].as_array().expect("a list").len(), 4);
    }
}
