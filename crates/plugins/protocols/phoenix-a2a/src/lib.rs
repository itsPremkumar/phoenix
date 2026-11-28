use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

pub mod core;
pub mod plugin;
pub mod router;
pub use plugin::CollaborationPlugin;

/// Source-local mirror of the canonical ACP core facade is exposed here so
/// hosts can flip `collaboration.a2a.use_core` through the same API shape.
pub use core::{flags as core_flags, AcpCore, CoreRoute, WireProfile};

/// Plugin id preserved for the A2A HTTP surface (alias `phoenix.protocols.acp`).
pub const A2A_PLUGIN_ID: &str = "phoenix.collaboration.core";

pub const PROTOCOL_VERSION: u32 = 1;

pub const JSONRPC_VERSION: &str = "2.0";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptCapability {
    Text,
    Images,
    Audio,
    Resources,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCapabilities {
    pub load_session: bool,
    pub resume_session: bool,
    pub fork_session: bool,
    pub plan_updates: bool,
    pub prompt_capabilities: Vec<PromptCapability>,
}

impl Default for AgentCapabilities {
    fn default() -> Self {
        Self {
            load_session: true,
            resume_session: true,
            fork_session: true,
            plan_updates: true,
            prompt_capabilities: vec![PromptCapability::Text],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCard {
    pub name: String,
    pub protocol_version: u32,
    pub agent_capabilities: AgentCapabilities,
    pub modes: Vec<SessionMode>,
    pub models: Vec<ModelInfo>,
}

impl AgentCard {
    pub fn phoenix(models: Vec<ModelInfo>) -> Self {
        Self {
            name: "phoenix".to_string(),
            protocol_version: PROTOCOL_VERSION,
            agent_capabilities: AgentCapabilities::default(),
            modes: vec![SessionMode::default()],
            models,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMode {
    pub id: String,
    pub name: String,
    pub description: String,
}

impl Default for SessionMode {
    fn default() -> Self {
        Self {
            id: "code".to_string(),
            name: "Code".to_string(),
            description: "Read, change and verify code in the workspace.".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub model_id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text { text: String },
    Image { data: String, mime_type: String },
    ResourceLink { uri: String, name: Option<String> },
    Resource { resource: ResourceContents },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceContents {
    pub uri: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptRequest {
    pub session_id: String,
    pub prompt: Vec<ContentBlock>,
    #[serde(default)]
    pub tools: Vec<ToolInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub input_schema: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Idle,
    Running,
    AwaitingInput,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub session_id: String,
    pub state: SessionState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    pub message_count: usize,
}

pub const SUPPORTED_METHODS: &[&str] = &[
    "initialize",
    "authenticate",
    "session/new",
    "session/load",
    "session/prompt",
    "session/cancel",
    "session/set_mode",
    "session/set_model",
    "session/list",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    #[serde(default)]
    pub jsonrpc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

impl Request {
    pub fn call(id: Value, method: impl Into<String>, params: Option<Value>) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id: Some(id),
            method: method.into(),
            params,
        }
    }

    pub fn notify(method: impl Into<String>, params: Option<Value>) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id: None,
            method: method.into(),
            params,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Response {
    pub jsonrpc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Error>,
}

impl Response {
    pub fn ok(id: Option<Value>, result: Value) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn fail(id: Option<Value>, error: Error) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id,
            result: None,
            error: Some(error),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Error {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl Error {
    pub fn method_not_found(method: &str) -> Self {
        Self {
            code: -32601,
            message: format!("`{method}` is not a method this agent answers"),
            data: None,
        }
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self {
            code: -32602,
            message: message.into(),
            data: None,
        }
    }

    pub fn no_such_session(session_id: &str) -> Self {
        Self {
            code: -32002,
            message: format!("no session named `{session_id}`"),
            data: None,
        }
    }

    pub fn refused(message: impl Into<String>) -> Self {
        Self {
            code: -32000,
            message: message.into(),
            data: None,
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AcpError {
    #[error("the request is not valid JSON: {0}")]
    Malformed(String),
    #[error("the method `{0}` is not answered by this agent")]
    UnknownMethod(String),
    #[error("no session named `{0}`")]
    NoSuchSession(String),
    #[error("the session is already running a prompt")]
    Busy(String),
    #[error("{0}")]
    Refused(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dispatch {
    Value(Value),
    Notification,
}

#[derive(Debug, Clone)]
pub struct AcpAgent {
    card: AgentCard,
    sessions: BTreeMap<String, SessionInfo>,
    history: BTreeMap<String, Vec<ContentBlock>>,
    authenticated: bool,
}

impl AcpAgent {
    pub fn new(card: AgentCard) -> Self {
        Self {
            card,
            sessions: BTreeMap::new(),
            history: BTreeMap::new(),
            authenticated: false,
        }
    }

    pub fn card(&self) -> &AgentCard {
        &self.card
    }

    pub fn sessions(&self) -> Vec<SessionInfo> {
        self.sessions.values().cloned().collect()
    }

    pub fn session(&self, session_id: &str) -> Option<&SessionInfo> {
        self.sessions.get(session_id)
    }

    pub fn handle(&mut self, request: &Request) -> Dispatch {
        let is_notification = request.id.is_none();
        let result = self.dispatch(request);
        if is_notification {
            return Dispatch::Notification;
        }
        match result {
            Ok(value) => Dispatch::Value(
                serde_json::to_value(Response::ok(request.id.clone(), value))
                    .unwrap_or(Value::Null),
            ),
            Err(error) => Dispatch::Value(
                serde_json::to_value(Response::fail(request.id.clone(), Self::to_error(&error)))
                    .unwrap_or(Value::Null),
            ),
        }
    }

    pub fn handle_bytes(&mut self, bytes: &[u8]) -> Option<Vec<u8>> {
        let request: Request = match serde_json::from_slice(bytes) {
            Ok(request) => request,
            Err(error) => {
                let response = Response::fail(
                    None,
                    Error {
                        code: -32700,
                        message: format!("the request is not valid JSON: {error}"),
                        data: None,
                    },
                );
                return serde_json::to_vec(&response).ok();
            }
        };
        match self.handle(&request) {
            Dispatch::Notification => None,
            Dispatch::Value(value) => serde_json::to_vec(&value).ok(),
        }
    }

    fn dispatch(&mut self, request: &Request) -> Result<Value, AcpError> {
        let params = request.params.clone().unwrap_or(Value::Null);
        match request.method.as_str() {
            "initialize" => Ok(json!({
                "protocolVersion": PROTOCOL_VERSION,
                "agentCapabilities": self.card.agent_capabilities,
                "authMethods": [],
                "modes": self.card.modes,
                "models": self.card.models,
            })),
            "authenticate" => {
                self.authenticated = true;
                Ok(Value::Null)
            }
            "session/new" => {
                let session_id = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| format!("acp-{}", self.sessions.len() + 1));
                let info = SessionInfo {
                    session_id: session_id.clone(),
                    state: SessionState::Idle,
                    title: params
                        .get("cwd")
                        .and_then(Value::as_str)
                        .map(|value| value.to_string()),
                    mode_id: self.card.modes.first().map(|mode| mode.id.clone()),
                    model_id: self.card.models.first().map(|model| model.model_id.clone()),
                    message_count: 0,
                };
                self.sessions.insert(session_id.clone(), info.clone());
                self.history.insert(session_id.clone(), Vec::new());
                Ok(serde_json::to_value(info).unwrap_or(Value::Null))
            }
            "session/list" => Ok(serde_json::to_value(self.sessions()).unwrap_or(Value::Null)),
            "session/load" => {
                let session_id = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AcpError::Refused("`sessionId` is required".into()))?;
                let info = self
                    .sessions
                    .get(session_id)
                    .cloned()
                    .ok_or_else(|| AcpError::NoSuchSession(session_id.to_string()))?;
                Ok(serde_json::to_value(info).unwrap_or(Value::Null))
            }
            "session/prompt" => {
                let session_id = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AcpError::Refused("`sessionId` is required".into()))?;
                let prompt = params
                    .get("prompt")
                    .cloned()
                    .ok_or_else(|| AcpError::Refused("`prompt` is required".into()))?;
                let blocks: Vec<ContentBlock> = serde_json::from_value(prompt)
                    .map_err(|error| AcpError::Refused(format!("`prompt` is invalid: {error}")))?;
                let Some(session) = self.sessions.get(session_id) else {
                    return Err(AcpError::NoSuchSession(session_id.to_string()));
                };
                if session.state == SessionState::Running {
                    return Err(AcpError::Busy(session_id.to_string()));
                }
                let message_count = session.message_count + blocks.len();
                if let Some(session) = self.sessions.get_mut(session_id) {
                    session.state = SessionState::Running;
                    session.message_count = message_count;
                }
                self.history
                    .entry(session_id.to_string())
                    .or_default()
                    .extend(blocks);
                Ok(json!({ "sessionId": session_id, "state": "running" }))
            }
            "session/cancel" => {
                let session_id = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AcpError::Refused("`sessionId` is required".into()))?;
                if !self.sessions.contains_key(session_id) {
                    return Err(AcpError::NoSuchSession(session_id.to_string()));
                }
                if let Some(session) = self.sessions.get_mut(session_id) {
                    session.state = SessionState::Idle;
                }
                Ok(Value::Null)
            }
            "session/set_mode" => {
                let session_id = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AcpError::Refused("`sessionId` is required".into()))?;
                let mode_id = params
                    .get("modeId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AcpError::Refused("`modeId` is required".into()))?;
                if !self.card.modes.iter().any(|mode| mode.id == mode_id) {
                    return Err(AcpError::Refused(format!(
                        "`{mode_id}` is not a mode this agent offers"
                    )));
                }
                let Some(session) = self.sessions.get_mut(session_id) else {
                    return Err(AcpError::NoSuchSession(session_id.to_string()));
                };
                session.mode_id = Some(mode_id.to_string());
                Ok(Value::Null)
            }
            "session/set_model" => {
                let session_id = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AcpError::Refused("`sessionId` is required".into()))?;
                let model_id = params
                    .get("modelId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AcpError::Refused("`modelId` is required".into()))?;
                if !self
                    .card
                    .models
                    .iter()
                    .any(|model| model.model_id == model_id)
                {
                    return Err(AcpError::Refused(format!(
                        "`{model_id}` is not a model this agent offers"
                    )));
                }
                let Some(session) = self.sessions.get_mut(session_id) else {
                    return Err(AcpError::NoSuchSession(session_id.to_string()));
                };
                session.model_id = Some(model_id.to_string());
                Ok(Value::Null)
            }
            other => Err(AcpError::UnknownMethod(other.to_string())),
        }
    }

    pub fn finish_turn(&mut self, session_id: &str) {
        if let Some(session) = self.sessions.get_mut(session_id) {
            session.state = SessionState::Idle;
        }
    }

    pub fn history(&self, session_id: &str) -> &[ContentBlock] {
        self.history
            .get(session_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    fn to_error(error: &AcpError) -> Error {
        match error {
            AcpError::Malformed(message) => Error {
                code: -32700,
                message: message.clone(),
                data: None,
            },
            AcpError::UnknownMethod(method) => Error::method_not_found(method),
            AcpError::NoSuchSession(session_id) => Error::no_such_session(session_id),
            AcpError::Busy(session_id) => Error {
                code: -32001,
                message: format!("the session `{session_id}` is already running a prompt"),
                data: None,
            },
            AcpError::Refused(message) => Error::refused(message.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent() -> AcpAgent {
        AcpAgent::new(AgentCard::phoenix(vec![ModelInfo {
            model_id: "test-model".into(),
            name: "Test".into(),
        }]))
    }

    fn call(agent: &mut AcpAgent, method: &str, params: Value) -> Value {
        let request = Request::call(json!(1), method, Some(params));
        match agent.handle(&request) {
            Dispatch::Value(value) => value,
            Dispatch::Notification => Value::Null,
        }
    }

    #[test]
    fn initialize_reports_the_protocol_version_and_the_capabilities() {
        let mut agent = agent();
        let response = call(&mut agent, "initialize", json!({}));
        assert_eq!(response["result"]["protocolVersion"], PROTOCOL_VERSION);
        assert!(response["result"]["agentCapabilities"]["loadSession"]
            .as_bool()
            .unwrap());
    }

    #[test]
    fn an_unknown_method_is_refused() {
        let mut agent = agent();
        let response = call(&mut agent, "session/teleport", json!({}));
        assert_eq!(response["error"]["code"], -32601);
    }

    #[test]
    fn a_session_is_created_and_listed() {
        let mut agent = agent();
        let created = call(&mut agent, "session/new", json!({"cwd": "/work"}));
        let session_id = created["result"]["sessionId"].as_str().unwrap().to_string();
        let listed = call(&mut agent, "session/list", json!({}));
        assert_eq!(listed["result"].as_array().unwrap().len(), 1);
        assert_eq!(agent.session(&session_id).unwrap().message_count, 0);
    }

    #[test]
    fn a_prompt_is_recorded_and_marks_the_session_running() {
        let mut agent = agent();
        let created = call(&mut agent, "session/new", json!({}));
        let session_id = created["result"]["sessionId"].as_str().unwrap().to_string();
        let response = call(
            &mut agent,
            "session/prompt",
            json!({"sessionId": session_id, "prompt": [{"type": "text", "text": "hello"}]}),
        );
        assert_eq!(response["result"]["state"], "running");
        assert_eq!(
            agent.session(&session_id).unwrap().state,
            SessionState::Running
        );
        assert_eq!(agent.history(&session_id).len(), 1);
    }

    #[test]
    fn a_prompt_to_an_unknown_session_is_refused() {
        let mut agent = agent();
        let response = call(
            &mut agent,
            "session/prompt",
            json!({"sessionId": "nope", "prompt": [{"type": "text", "text": "hello"}]}),
        );
        assert_eq!(response["error"]["code"], -32002);
    }

    #[test]
    fn a_second_prompt_to_a_running_session_is_refused() {
        let mut agent = agent();
        let created = call(&mut agent, "session/new", json!({}));
        let session_id = created["result"]["sessionId"].as_str().unwrap().to_string();
        call(
            &mut agent,
            "session/prompt",
            json!({"sessionId": session_id, "prompt": [{"type": "text", "text": "one"}]}),
        );
        let response = call(
            &mut agent,
            "session/prompt",
            json!({"sessionId": session_id, "prompt": [{"type": "text", "text": "two"}]}),
        );
        assert_eq!(response["error"]["code"], -32001);
    }

    #[test]
    fn cancelling_a_session_makes_it_idle_again() {
        let mut agent = agent();
        let created = call(&mut agent, "session/new", json!({}));
        let session_id = created["result"]["sessionId"].as_str().unwrap().to_string();
        call(
            &mut agent,
            "session/prompt",
            json!({"sessionId": session_id, "prompt": [{"type": "text", "text": "one"}]}),
        );
        call(
            &mut agent,
            "session/cancel",
            json!({"sessionId": session_id}),
        );
        assert_eq!(
            agent.session(&session_id).unwrap().state,
            SessionState::Idle
        );
    }

    #[test]
    fn a_mode_the_agent_does_not_offer_is_refused() {
        let mut agent = agent();
        let created = call(&mut agent, "session/new", json!({}));
        let session_id = created["result"]["sessionId"].as_str().unwrap().to_string();
        let response = call(
            &mut agent,
            "session/set_mode",
            json!({"sessionId": session_id, "modeId": "nope"}),
        );
        assert!(response["error"].is_object());
    }

    #[test]
    fn a_model_the_agent_does_not_offer_is_refused() {
        let mut agent = agent();
        let created = call(&mut agent, "session/new", json!({}));
        let session_id = created["result"]["sessionId"].as_str().unwrap().to_string();
        let response = call(
            &mut agent,
            "session/set_model",
            json!({"sessionId": session_id, "modelId": "nope"}),
        );
        assert!(response["error"].is_object());
    }

    #[test]
    fn a_notification_produces_no_response() {
        let mut agent = agent();
        let request = Request::notify("session/cancel", Some(json!({})));
        assert_eq!(agent.handle(&request), Dispatch::Notification);
    }

    #[test]
    fn malformed_bytes_produce_a_parse_error() {
        let mut agent = agent();
        let response = agent.handle_bytes(b"{not json");
        assert!(response.is_some());
        let parsed: Value = serde_json::from_slice(&response.unwrap()).unwrap();
        assert_eq!(parsed["error"]["code"], -32700);
    }

    #[test]
    fn a_well_formed_request_is_answered_with_the_same_id() {
        let mut agent = agent();
        let response = agent
            .handle_bytes(br#"{"jsonrpc":"2.0","id":7,"method":"initialize"}"#)
            .unwrap();
        let parsed: Value = serde_json::from_slice(&response).unwrap();
        assert_eq!(parsed["id"], 7);
        assert_eq!(parsed["jsonrpc"], "2.0");
    }

    #[test]
    fn the_card_only_advertises_what_the_agent_does() {
        let card = AgentCard::phoenix(Vec::new());
        assert!(card.agent_capabilities.load_session);
        assert_eq!(card.agent_capabilities.prompt_capabilities.len(), 1);
        assert_eq!(card.protocol_version, PROTOCOL_VERSION);
    }
}
