//! Collaboration (A2A / ACP) Plugin API Routes.
//!
//! Provides namespaced HTTP endpoints for Phoenix Agent-to-Agent collaboration:
//! `/api/plugins/phoenix.collaboration.core/v1/*`

use std::sync::Arc;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::{AgentCard, JSONRPC_VERSION, PROTOCOL_VERSION};

#[derive(Clone, Default)]
pub struct CollaborationApiState;

pub fn create_router() -> Router {
    let state = Arc::new(CollaborationApiState);

    Router::new()
        .route("/health", get(health_check))
        .route("/card", get(agent_card_handler))
        .route("/capabilities", get(capabilities_handler))
        .route("/rpc", post(json_rpc_handler))
        .with_state(state)
}

async fn health_check() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "plugin": "phoenix.collaboration.core",
        "protocol_version": PROTOCOL_VERSION
    }))
}

async fn agent_card_handler() -> impl IntoResponse {
    let card = AgentCard::phoenix(vec![]);
    Json(json!({
        "status": "active",
        "card": card
    }))
}

async fn capabilities_handler() -> impl IntoResponse {
    let card = AgentCard::phoenix(vec![]);
    Json(json!({
        "protocol_version": PROTOCOL_VERSION,
        "jsonrpc": JSONRPC_VERSION,
        "capabilities": card.agent_capabilities
    }))
}

async fn json_rpc_handler(
    Json(payload): Json<Value>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let method = payload.get("method").and_then(Value::as_str).unwrap_or("");
    let id = payload.get("id").cloned().unwrap_or(Value::Null);

    match method {
        "initialize" => Ok(Json(json!({
            "jsonrpc": JSONRPC_VERSION,
            "id": id,
            "result": {
                "protocolVersion": PROTOCOL_VERSION,
                "agent": AgentCard::phoenix(vec![])
            }
        }))),
        "ping" => Ok(Json(json!({
            "jsonrpc": JSONRPC_VERSION,
            "id": id,
            "result": "pong"
        }))),
        _ => Ok(Json(json!({
            "jsonrpc": JSONRPC_VERSION,
            "id": id,
            "error": {
                "code": -32601,
                "message": format!("Method '{method}' not implemented")
            }
        }))),
    }
}
