use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::sync::Arc;

use crate::{
    AcpAgent, AgentCard, Dispatch, Error, Request, Response, JSONRPC_VERSION, PROTOCOL_VERSION,
};
use phoenix_acp::{AcpCore, CoreRoute, WireProfile};

#[derive(Debug)]
pub struct CollaborationApiState {
    agent: std::sync::Mutex<AcpAgent>,
}

impl Default for CollaborationApiState {
    fn default() -> Self {
        Self {
            agent: std::sync::Mutex::new(AcpAgent::new(AgentCard::phoenix(Vec::new()))),
        }
    }
}

pub fn create_router() -> Router {
    let state = Arc::new(CollaborationApiState::default());

    Router::new()
        .route("/health", get(health_check))
        .route("/card", get(agent_card_handler))
        .route("/capabilities", get(capabilities_handler))
        .route("/rpc", post(json_rpc_handler))
        .with_state(state)
}

async fn health_check() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "plugin": "phoenix.collaboration.core",
        "protocol_version": PROTOCOL_VERSION
    }))
}

async fn agent_card_handler() -> Json<Value> {
    let card = AgentCard::phoenix(vec![]);
    Json(json!({
        "status": "active",
        "card": card
    }))
}

async fn capabilities_handler() -> Json<Value> {
    let card = AgentCard::phoenix(vec![]);
    Json(json!({
        "protocol_version": PROTOCOL_VERSION,
        "jsonrpc": JSONRPC_VERSION,
        "capabilities": card.agent_capabilities
    }))
}

/// Flag-gated JSON-RPC entry point. With `collaboration.a2a.use_core=false`
/// (the default) the original handler body is used verbatim; when enabled,
/// `AcpCore` resolves the method family and A2A profile policy.
async fn json_rpc_handler(
    State(state): State<Arc<CollaborationApiState>>,
    Json(payload): Json<Value>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if AcpCore::new(WireProfile::A2aHttp).use_core() {
        Ok(Json(dispatch_core(&state, &payload)))
    } else {
        legacy_json_rpc(&payload)
    }
}

/// Unchanged legacy handler body, kept as the default path.
fn legacy_json_rpc(payload: &Value) -> Result<Json<Value>, (StatusCode, String)> {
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

fn error_response(id: Value, error: Error) -> Value {
    serde_json::to_value(Response::fail(Some(id), error)).unwrap_or(Value::Null)
}

fn ok_response(id: Value, result: Value) -> Value {
    serde_json::to_value(Response::ok(Some(id), result)).unwrap_or(Value::Null)
}

/// Core-backed dispatch. The A2A `AcpAgent` owns the nine mutating methods and
/// the A2A error codes (-32002 no session, -32001 busy, -32000 refused);
/// `AcpCore` supplies the profile policy for everything else.
fn dispatch_core(state: &CollaborationApiState, payload: &Value) -> Value {
    let method = payload.get("method").and_then(Value::as_str).unwrap_or("");
    let id = payload.get("id").cloned().unwrap_or(Value::Null);
    let core = AcpCore::new(WireProfile::A2aHttp);

    // Terminal and elicitation requests are answered with INVALID_PARAMS on
    // both profiles; keep that behaviour ahead of the advertisement gate.
    match core.route(method) {
        CoreRoute::TerminalUnsupported => {
            return error_response(
                id,
                Error::invalid_params(format!("`{method}` is not supported by this agent")),
            );
        }
        CoreRoute::ElicitationOutbound => {
            return error_response(
                id,
                Error::invalid_params(
                    "elicitation is sent by the agent, not requested by the client",
                ),
            );
        }
        _ => {}
    }

    if !core.accepts_inbound(method) {
        return error_response(id, Error::method_not_found(method));
    }

    if matches!(core.route(method), CoreRoute::Ping) {
        return ok_response(id, json!("pong"));
    }

    let request = Request {
        jsonrpc: payload
            .get("jsonrpc")
            .and_then(Value::as_str)
            .unwrap_or(JSONRPC_VERSION)
            .to_string(),
        id: payload.get("id").cloned(),
        method: method.to_string(),
        params: payload.get("params").cloned(),
    };
    let dispatch = {
        let mut agent = state.agent.lock().expect("the lock is not poisoned");
        agent.handle(&request)
    };
    match dispatch {
        Dispatch::Value(value) => value,
        Dispatch::Notification => ok_response(id, Value::Null),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn golden(name: &str) -> Value {
        match name {
            "health" => serde_json::from_str(include_str!("golden/health.json"))
                .expect("golden JSON parses"),
            "card" => {
                serde_json::from_str(include_str!("golden/card.json")).expect("golden JSON parses")
            }
            "capabilities" => serde_json::from_str(include_str!("golden/capabilities.json"))
                .expect("golden JSON parses"),
            "methods" => serde_json::from_str(include_str!("golden/methods_a2a_http.json"))
                .expect("golden JSON parses"),
            other => panic!("unknown golden fixture {other}"),
        }
    }

    #[tokio::test]
    async fn route_health_card_and_capabilities_surfaces_are_unchanged() {
        assert_eq!(health_check().await.0, golden("health"));
        assert_eq!(agent_card_handler().await.0, golden("card"));
        assert_eq!(capabilities_handler().await.0, golden("capabilities"));

        // The router's shapes are the canonical `AgentCardView` shapes.
        let canonical_card: Value = serde_json::from_str(include_str!(
            "../../phoenix-acp/src/core/golden/a2a_wrapped.json"
        ))
        .expect("canonical golden JSON parses");
        let canonical_capabilities: Value = serde_json::from_str(include_str!(
            "../../phoenix-acp/src/core/golden/a2a_capabilities.json"
        ))
        .expect("canonical golden JSON parses");
        assert_eq!(agent_card_handler().await.0, canonical_card);
        assert_eq!(capabilities_handler().await.0, canonical_capabilities);
    }

    #[test]
    fn legacy_path_is_kept_without_the_core_flag() {
        phoenix_acp::flags::set_use_core(WireProfile::A2aHttp, false);
        let initialize = legacy_json_rpc(&json!({"jsonrpc":"2.0","id":1,"method":"initialize"}))
            .expect("a response")
            .0;
        assert_eq!(initialize["jsonrpc"], "2.0");
        assert_eq!(initialize["id"], 1);
        assert_eq!(initialize["result"]["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(initialize["result"]["agent"]["name"], "phoenix");

        let ping = legacy_json_rpc(&json!({"jsonrpc":"2.0","id":2,"method":"ping"}))
            .expect("a response")
            .0;
        assert_eq!(ping["result"], json!("pong"));

        let unknown = legacy_json_rpc(&json!({"jsonrpc":"2.0","id":3,"method":"nope"}))
            .expect("a response")
            .0;
        assert_eq!(unknown["error"]["code"], json!(-32601));
        assert_eq!(
            unknown["error"]["message"],
            json!("Method 'nope' not implemented")
        );
        phoenix_acp::flags::clear_use_core(WireProfile::A2aHttp);
    }

    #[test]
    fn core_method_contracts_match_golden_json() {
        let state = CollaborationApiState::default();
        let expected = golden("methods");
        for (method, contract) in expected.as_object().expect("an object") {
            let params = if method == "session/prompt" {
                json!({"sessionId": "nope", "prompt": []})
            } else {
                json!({})
            };
            let response = dispatch_core(
                &state,
                &json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": method,
                    "params": params
                }),
            );
            for (field, want) in contract.as_object().expect("an object") {
                assert_eq!(&response[field.as_str()], want, "A2A contract for {method}");
            }
        }
    }

    #[test]
    fn core_path_answers_ping_and_keeps_a2a_error_codes() {
        let state = CollaborationApiState::default();
        let ping = dispatch_core(&state, &json!({"jsonrpc":"2.0","id":2,"method":"ping"}));
        assert_eq!(ping["result"], json!("pong"));
        assert_eq!(ping["id"], 2);

        let unknown = dispatch_core(&state, &json!({"jsonrpc":"2.0","id":3,"method":"nope"}));
        assert_eq!(unknown["error"]["code"], json!(-32601));

        let refused = dispatch_core(
            &state,
            &json!({"jsonrpc":"2.0","id":4,"method":"session/load","params":{}}),
        );
        assert_eq!(
            refused["error"]["code"],
            json!(AcpCore::new(WireProfile::A2aHttp).refused_code())
        );

        let no_session = dispatch_core(
            &state,
            &json!({"jsonrpc":"2.0","id":5,"method":"session/prompt","params":{"sessionId":"nope","prompt":[]}}),
        );
        assert_eq!(no_session["error"]["code"], json!(-32002));

        let terminal = dispatch_core(
            &state,
            &json!({"jsonrpc":"2.0","id":6,"method":"terminal/create"}),
        );
        assert_eq!(terminal["error"]["code"], json!(-32602));

        let elicitation = dispatch_core(
            &state,
            &json!({"jsonrpc":"2.0","id":7,"method":"elicitation/create"}),
        );
        assert_eq!(elicitation["error"]["code"], json!(-32602));
    }

    #[test]
    fn core_path_keeps_mutating_set_mode_and_session_state() {
        let state = CollaborationApiState::default();
        let created = dispatch_core(
            &state,
            &json!({"jsonrpc":"2.0","id":1,"method":"session/new","params":{}}),
        );
        let session_id = created["result"]["sessionId"]
            .as_str()
            .expect("a session id")
            .to_string();
        let prompt = dispatch_core(
            &state,
            &json!({"jsonrpc":"2.0","id":2,"method":"session/prompt","params":{"sessionId":session_id,"prompt":[{"type":"text","text":"hi"}]}}),
        );
        assert_eq!(prompt["result"]["state"], json!("running"));
        let busy = dispatch_core(
            &state,
            &json!({"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{"sessionId":"acp-1","prompt":[]}}),
        );
        assert_eq!(busy["error"]["code"], json!(-32001));
        let mode = dispatch_core(
            &state,
            &json!({"jsonrpc":"2.0","id":4,"method":"session/set_mode","params":{"sessionId":"acp-1","modeId":"code"}}),
        );
        assert!(mode["result"].is_null());
    }
}
