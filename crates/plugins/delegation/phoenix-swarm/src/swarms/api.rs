//! Operator HTTP API for the swarms layer (feature `server`).
//!
//! Mirrors the phoenix-swarm plugin API shape: a Clone state bundling the
//! [`SwarmContext`] and the registered agent roster, handlers returning JSON,
//! and errors rendered as `{"error", "kind"}`. Mount it standalone or as a
//! plugin contribution under `/api/plugins/phoenix.swarms/v1` via
//! `phoenix_api::PluginApiRoutes`.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::structures::agent_loader::AgentConfig;
use crate::swarms::structures::auto_swarm_builder::AutoSwarmBuilder;
use crate::swarms::structures::swarm_router::{SwarmRouter, SwarmRouterSettings};
use crate::swarms::structures::{agent_from_spec, SwarmContext};
use crate::swarms::types::{AgentSpec, OutputType, SwarmType};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use parking_lot::RwLock;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Shared API state.
#[derive(Clone)]
pub struct SwarmsApiState {
    pub ctx: SwarmContext,
    agents: Arc<RwLock<BTreeMap<String, Arc<SwarmAgent>>>>,
}

impl SwarmsApiState {
    pub fn new(ctx: SwarmContext) -> Self {
        Self {
            ctx,
            agents: Arc::new(RwLock::new(BTreeMap::new())),
        }
    }

    pub fn register(&self, agent: Arc<SwarmAgent>) {
        self.agents.write().insert(agent.name.clone(), agent);
    }

    pub fn unregister(&self, name: &str) -> bool {
        self.agents.write().remove(name).is_some()
    }

    pub fn get(&self, name: &str) -> Option<Arc<SwarmAgent>> {
        self.agents.read().get(name).cloned()
    }

    pub fn names(&self) -> Vec<String> {
        self.agents.read().keys().cloned().collect()
    }

    fn resolve_agents(&self, names: &[String]) -> Result<Vec<Arc<SwarmAgent>>> {
        names
            .iter()
            .map(|name| {
                self.get(name).ok_or_else(|| {
                    SwarmsError::NotFound(format!("agent '{name}' is not registered"))
                })
            })
            .collect()
    }
}

impl IntoResponse for SwarmsError {
    fn into_response(self) -> Response {
        let status = match &self {
            SwarmsError::NotFound(_) => StatusCode::NOT_FOUND,
            SwarmsError::Invalid(_) | SwarmsError::Parse(_) => StatusCode::BAD_REQUEST,
            SwarmsError::Llm { .. } => StatusCode::BAD_GATEWAY,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        let kind = match &self {
            SwarmsError::NotFound(_) => "not_found",
            SwarmsError::Invalid(_) => "invalid",
            SwarmsError::Parse(_) => "parse",
            SwarmsError::Llm { .. } => "llm",
            SwarmsError::ToolExecution { .. } => "tool_execution",
            SwarmsError::Agent { .. } => "agent",
            SwarmsError::Run(_) => "run",
            SwarmsError::Storage(_) | SwarmsError::Surreal(_) => "storage",
            SwarmsError::Json(_) | SwarmsError::Io(_) | SwarmsError::Http(_) => "transport",
        };
        (
            status,
            Json(json!({"error": self.to_string(), "kind": kind})),
        )
            .into_response()
    }
}

/// Mount at `/api/plugins/phoenix.swarms/v1`.
pub fn plugin_router(state: SwarmsApiState) -> Router {
    router_at("/api/plugins/phoenix.swarms/v1", state)
}

/// Mount standalone (the default prefix).
pub fn router(state: SwarmsApiState) -> Router {
    router_at("/api/swarms-orchestrator", state)
}

/// Build the router with paths relative to the owning plugin namespace.
///
/// Plugin hosts nest this router under the namespace declared by the plugin manifest,
/// applying their shared authentication and transport policy around the complete surface.
pub fn create_router(state: SwarmsApiState) -> Router {
    router_at("", state)
}

fn router_at(prefix: &str, state: SwarmsApiState) -> Router {
    Router::new()
        .route(
            &format!("{prefix}/agents"),
            get(list_agents).post(register_agent),
        )
        .route(&format!("{prefix}/agents/{{name}}"), delete(remove_agent))
        .route(&format!("{prefix}/agents/{{name}}/run"), post(run_agent))
        .route(&format!("{prefix}/swarms/run"), post(run_swarm))
        .route(&format!("{prefix}/auto-swarm"), post(run_auto_swarm))
        .route(&format!("{prefix}/runs"), get(list_runs))
        .route(&format!("{prefix}/runs/{{run_id}}"), get(get_run))
        .route(&format!("{prefix}/conversations"), get(list_conversations))
        .route(
            &format!("{prefix}/conversations/{{conversation_id}}"),
            get(get_conversation),
        )
        .route(
            &format!("{prefix}/memory/{{agent_name}}"),
            post(add_memory).get(search_memory),
        )
        .with_state(state)
}

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

async fn list_agents(State(state): State<SwarmsApiState>) -> Json<Value> {
    let agents: Vec<Value> = state
        .agents
        .read()
        .values()
        .map(|agent| agent.to_config())
        .collect();
    Json(json!({"agents": agents, "count": agents.len()}))
}

#[derive(Deserialize)]
struct RegisterAgentBody {
    config: AgentConfig,
}

async fn register_agent(
    State(state): State<SwarmsApiState>,
    Json(body): Json<RegisterAgentBody>,
) -> Result<Json<Value>> {
    let agent = Arc::new(crate::swarms::structures::agent_loader::agent_from_config(
        &body.config,
        state.ctx.llm.clone(),
        &state.ctx.default_model,
    ));
    let name = agent.name.clone();
    state.register(agent);
    Ok(Json(json!({"registered": name})))
}

async fn remove_agent(
    State(state): State<SwarmsApiState>,
    Path(name): Path<String>,
) -> Result<Json<Value>> {
    if state.unregister(&name) {
        Ok(Json(json!({"removed": name})))
    } else {
        Err(SwarmsError::NotFound(format!("agent '{name}'")))
    }
}

#[derive(Deserialize)]
struct RunAgentBody {
    task: String,
    #[serde(default)]
    output_type: Option<String>,
}

async fn run_agent(
    State(state): State<SwarmsApiState>,
    Path(name): Path<String>,
    Json(body): Json<RunAgentBody>,
) -> Result<Json<Value>> {
    let agent = state
        .get(&name)
        .ok_or_else(|| SwarmsError::NotFound(format!("agent '{name}'")))?;
    let task = body.task;
    let run_id = state
        .ctx
        .begin_run(SwarmType::SequentialWorkflow, &name, &task)
        .await;
    let result = agent.run(&task).await;
    let output = result?;
    state
        .ctx
        .finish_run(&run_id, Ok(&Value::String(output.clone())))
        .await;
    Ok(Json(json!({
        "agent": name,
        "task": task,
        "output": output,
        "run_id": run_id,
        "usage": serde_json::to_value(agent.usage()).unwrap_or(Value::Null),
    })))
}

#[derive(Deserialize)]
struct RunSwarmBody {
    swarm_type: String,
    /// Registered agent names in roster order.
    agents: Vec<String>,
    task: String,
    #[serde(default)]
    max_loops: Option<usize>,
    #[serde(default)]
    rearrange_flow: Option<String>,
    #[serde(default)]
    output_type: Option<String>,
    #[serde(default)]
    fallback_swarm_types: Vec<String>,
}

async fn run_swarm(
    State(state): State<SwarmsApiState>,
    Json(body): Json<RunSwarmBody>,
) -> Result<Json<Value>> {
    let swarm_type = SwarmType::parse(&body.swarm_type)?;
    let agents = state.resolve_agents(&body.agents)?;
    let mut settings = SwarmRouterSettings::new().max_loops(body.max_loops.unwrap_or(1).max(1));
    if let Some(flow) = &body.rearrange_flow {
        settings = settings.flow(flow.clone());
    }
    if let Some(output_type) = &body.output_type {
        settings = settings.output_type(OutputType::parse(output_type)?);
    }
    let mut fallbacks = Vec::new();
    for fallback in &body.fallback_swarm_types {
        fallbacks.push(SwarmType::parse(fallback)?);
    }
    let task = body.task;
    let router = SwarmRouter::new(
        state.ctx.clone(),
        format!("api-{}", swarm_type.as_str()),
        "API-dispatched swarm",
        swarm_type,
        agents,
        settings,
        fallbacks,
    )?;
    let run_id = state
        .ctx
        .begin_run(
            swarm_type,
            format!("api-{}", swarm_type.as_str()).as_str(),
            &task,
        )
        .await;
    let result = crate::swarms::structures::SwarmStructure::run(&router, &task).await;
    state.ctx.finish_run(&run_id, result.as_ref()).await;
    let output = result?;
    Ok(Json(json!({
        "swarm_type": swarm_type.as_str(),
        "task": task,
        "output": output,
        "run_id": run_id,
        "fallback_attempts": router.fallback_attempts(),
    })))
}

#[derive(Deserialize)]
struct RunAutoSwarmBody {
    task: String,
    #[serde(default)]
    execute: bool,
    #[serde(default)]
    model: Option<String>,
}

async fn run_auto_swarm(
    State(state): State<SwarmsApiState>,
    Json(body): Json<RunAutoSwarmBody>,
) -> Result<Json<Value>> {
    let builder = AutoSwarmBuilder::new(
        state.ctx.clone(),
        "api-auto-swarm",
        body.model
            .unwrap_or_else(|| state.ctx.default_model.clone()),
        1,
        body.execute,
        !body.execute,
    );
    let task = body.task;
    let run_id = state
        .ctx
        .begin_run(SwarmType::AutoSwarmBuilder, "api-auto-swarm", &task)
        .await;
    let result = crate::swarms::structures::SwarmStructure::run(&builder, &task).await;
    state.ctx.finish_run(&run_id, result.as_ref()).await;
    let output = result?;
    Ok(Json(json!({"run_id": run_id, "result": output})))
}

#[derive(Deserialize)]
struct ListRunsQuery {
    #[serde(default)]
    swarm_type: Option<String>,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    50
}

async fn list_runs(
    State(state): State<SwarmsApiState>,
    Query(query): Query<ListRunsQuery>,
) -> Result<Json<Value>> {
    let Some(store) = &state.ctx.store else {
        return Err(SwarmsError::Invalid(
            "no durable store configured for this API state".into(),
        ));
    };
    let runs = store
        .list_runs(query.swarm_type.as_deref(), query.limit)
        .await?;
    Ok(Json(json!({"runs": runs})))
}

async fn get_run(
    State(state): State<SwarmsApiState>,
    Path(run_id): Path<String>,
) -> Result<Json<Value>> {
    let Some(store) = &state.ctx.store else {
        return Err(SwarmsError::Invalid("no durable store configured".into()));
    };
    let run = store
        .get_run(&run_id)
        .await?
        .ok_or_else(|| SwarmsError::NotFound(format!("run '{run_id}'")))?;
    let events = store.list_run_events(&run_id, 500).await?;
    Ok(Json(json!({"run": run, "events": events})))
}

async fn list_conversations(
    State(state): State<SwarmsApiState>,
    Query(query): Query<ListRunsQuery>,
) -> Result<Json<Value>> {
    let Some(store) = &state.ctx.store else {
        return Err(SwarmsError::Invalid("no durable store configured".into()));
    };
    let conversations = store.list_conversations(query.limit).await?;
    Ok(Json(json!({"conversations": conversations})))
}

async fn get_conversation(
    State(state): State<SwarmsApiState>,
    Path(conversation_id): Path<String>,
) -> Result<Json<Value>> {
    let Some(store) = &state.ctx.store else {
        return Err(SwarmsError::Invalid("no durable store configured".into()));
    };
    let conversation = store
        .get_conversation(&conversation_id)
        .await?
        .ok_or_else(|| SwarmsError::NotFound(format!("conversation '{conversation_id}'")))?;
    Ok(Json(json!(conversation)))
}

async fn add_memory(
    State(state): State<SwarmsApiState>,
    Path(agent_name): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>> {
    let text = body
        .get("text")
        .and_then(|t| t.as_str())
        .ok_or_else(|| SwarmsError::Invalid("body must contain 'text'".into()))?;
    let memory = crate::swarms::memory::StoreMemory::new(
        state
            .ctx
            .store
            .clone()
            .ok_or_else(|| SwarmsError::Invalid("no durable store configured".into()))?,
        agent_name.clone(),
    );
    use crate::swarms::memory::SwarmsMemory as _;
    let memory_id = memory.add(text, body.get("metadata").cloned()).await?;
    Ok(Json(json!({"memory_id": memory_id, "agent": agent_name})))
}

#[derive(Deserialize)]
struct MemoryQuery {
    q: String,
    #[serde(default = "default_memory_k")]
    k: usize,
}

fn default_memory_k() -> usize {
    5
}

async fn search_memory(
    State(state): State<SwarmsApiState>,
    Path(agent_name): Path<String>,
    Query(query): Query<MemoryQuery>,
) -> Result<Json<Value>> {
    let memory = crate::swarms::memory::StoreMemory::new(
        state
            .ctx
            .store
            .clone()
            .ok_or_else(|| SwarmsError::Invalid("no durable store configured".into()))?,
        agent_name.clone(),
    );
    let hits = crate::swarms::memory::SwarmsMemory::search(&memory, &query.q, query.k).await?;
    Ok(Json(json!({
        "agent": agent_name,
        "query": query.q,
        "hits": hits,
    })))
}

// Keep AgentSpec referenced for spec-based registration extensions.
#[allow(dead_code)]
fn _spec_example(spec: &AgentSpec, ctx: &SwarmContext) -> Arc<SwarmAgent> {
    agent_from_spec(spec, ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;
    use crate::swarms::store::MemorySwarmsStore;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    fn test_state() -> SwarmsApiState {
        let store = Arc::new(MemorySwarmsStore::new());
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec!["api answer"])))
            .with_store(store)
            .with_model("test-model");
        let state = SwarmsApiState::new(ctx);
        state.register(Arc::new(
            SwarmAgent::builder("alpha", state.ctx.llm.clone())
                .description("test agent")
                .build(),
        ));
        state
    }

    #[tokio::test]
    async fn agent_lifecycle_endpoints() {
        let app = router(test_state());
        // List agents.
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/swarms-orchestrator/agents")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        // Run an agent.
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/swarms-orchestrator/agents/alpha/run")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"task": "say hi"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["output"], "api answer");
        assert!(body["run_id"].is_string());
        // Unknown agent → 404.
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/swarms-orchestrator/agents/ghost/run")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"task": "x"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn swarm_run_endpoint() {
        let app = router(test_state());
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/swarms-orchestrator/swarms/run")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"swarm_type": "concurrent_workflow", "agents": ["alpha"], "task": "go"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["swarm_type"], "concurrent_workflow");
        assert!(body["output"].is_object() || body["output"].is_array());
    }

    #[tokio::test]
    async fn memory_endpoints_round_trip() {
        let app = router(test_state());
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/swarms-orchestrator/memory/alpha")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"text": "phoenix uses surrealdb"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/swarms-orchestrator/memory/alpha?q=surrealdb")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["hits"].as_array().unwrap().len(), 1);
    }
}
