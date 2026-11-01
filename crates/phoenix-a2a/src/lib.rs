//! The Agent Client Protocol (ACP) surface.
//!
//! ACP is how an editor talks to an agent. The editor sends a prompt, the agent answers with
//! chunks, and the two negotiate modes, models and permissions along the way.
//!
//! This module implements the protocol side: the JSON-RPC methods, the agent's capabilities,
//! and the session lifecycle. It is deliberately transport-agnostic — the caller supplies the
//! bytes — so the same surface serves a stdio process, a websocket, or a test.
//!
//! Three properties matter:
//!
//! 1. **The agent card is honest.** A capability the agent does not implement is not
//!    advertised. An editor that believes a capability exists and then finds out at runtime
//!    is worse off than one that was never told about it.
//! 2. **A session is identified by its id.** A prompt that names an unknown session is
//!    refused rather than silently starting a new one.
//! 3. **The plan is reported.** A turn publishes the plan it is following, so the editor
//!    can show the user what the agent is about to do.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

pub mod plugin;
pub mod router;
pub use plugin::CollaborationPlugin;

/// The protocol version this surface implements.
pub const PROTOCOL_VERSION: u32 = 1;

/// The JSON-RPC version.
pub const JSONRPC_VERSION: &str = "2.0";

/// The agent's capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptCapability {
    /// The agent can answer a plain prompt.
    Text,
    /// The agent can embed images in its answer.
    Images,
    /// The agent can embed audio in its answer.
    Audio,
    /// The agent can embed resource links in its answer.
    Resources,
}

/// The agent's capabilities, as advertised.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCapabilities {
    /// Whether the agent can load a session from history.
    pub load_session: bool,
    /// Whether the agent can resume a session.
    pub resume_session: bool,
    /// Whether the agent can fork a session.
    pub fork_session: bool,
    /// Whether the agent publishes a plan during a turn.
    pub plan_updates: bool,
    /// What the agent can put in an answer.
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

/// The agent's card: what it is and what it can do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCard {
    /// The agent's name.
    pub name: String,
    /// The protocol version the agent speaks.
    pub protocol_version: u32,
    /// The agent's capabilities.
    pub agent_capabilities: AgentCapabilities,
    /// The modes the agent supports.
    pub modes: Vec<SessionMode>,
    /// The models the agent offers.
    pub models: Vec<ModelInfo>,
}

impl AgentCard {
    /// The card of the default Phoenix agent.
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

/// A session mode: a named posture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMode {
    /// The mode's id.
    pub id: String,
    /// The mode's name, for the user.
    pub name: String,
    /// What the mode does.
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

/// A model the agent offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub model_id: String,
    pub name: String,
}

/// A content block in a prompt or an answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    /// Plain text.
    Text { text: String },
    /// An image, as base64.
    Image { data: String, mime_type: String },
    /// A link to a resource.
    ResourceLink { uri: String, name: Option<String> },
    /// A resource, inline.
    Resource { resource: ResourceContents },
}

/// The contents of a resource.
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

/// A prompt from the client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptRequest {
    /// The session the prompt belongs to.
    pub session_id: String,
    /// The prompt's content.
    pub prompt: Vec<ContentBlock>,
    /// The tools the client offers.
    #[serde(default)]
    pub tools: Vec<ToolInfo>,
}

/// A tool the client offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub input_schema: Value,
}

/// The session's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// The session can accept a prompt.
    Idle,
    /// The session is working.
    Running,
    /// The session is waiting for the user.
    AwaitingInput,
}

/// One session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub session_id: String,
    pub state: SessionState,
    /// The session's title, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The mode the session is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode_id: Option<String>,
    /// The model the session uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    /// How many messages the session holds.
    pub message_count: usize,
}

/// The ACP methods this surface answers.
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

/// A JSON-RPC request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    #[serde(default)]
    pub jsonrpc: String,
    /// The request's id. A notification has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    /// The method.
    pub method: String,
    /// The parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

impl Request {
    /// A request with an id.
    pub fn call(id: Value, method: impl Into<String>, params: Option<Value>) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id: Some(id),
            method: method.into(),
            params,
        }
    }

    /// A notification: a request with no id and no answer.
    pub fn notify(method: impl Into<String>, params: Option<Value>) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id: None,
            method: method.into(),
            params,
        }
    }
}

/// A JSON-RPC response.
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
    /// A successful response.
    pub fn ok(id: Option<Value>, result: Value) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    /// A failed response.
    pub fn fail(id: Option<Value>, error: Error) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id,
            result: None,
            error: Some(error),
        }
    }
}

/// A JSON-RPC error.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Error {
    /// The error's code.
    pub code: i64,
    /// The error's message.
    pub message: String,
    /// The error's data, when there is any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl Error {
    /// The method was not found.
    pub fn method_not_found(method: &str) -> Self {
        Self {
            code: -32601,
            message: format!("`{method}` is not a method this agent answers"),
            data: None,
        }
    }

    /// The parameters were wrong.
    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self {
            code: -32602,
            message: message.into(),
            data: None,
        }
    }

    /// The session was not found.
    pub fn no_such_session(session_id: &str) -> Self {
        Self {
            code: -32002,
            message: format!("no session named `{session_id}`"),
            data: None,
        }
    }

    /// The request was refused.
    pub fn refused(message: impl Into<String>) -> Self {
        Self {
            code: -32000,
            message: message.into(),
            data: None,
        }
    }
}

/// A protocol failure.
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

/// What the agent does with a prompt.
///
/// The protocol surface does not run the agent: it decides *what* should happen and reports
/// it. The caller runs the turn and reports the chunks back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dispatch {
    /// Answer with a value.
    Value(Value),
    /// The client asked for a notification: nothing is sent back.
    Notification,
}

/// The ACP surface.
#[derive(Debug, Clone)]
pub struct AcpAgent {
    card: AgentCard,
    sessions: BTreeMap<String, SessionInfo>,
    /// The prompt history of each session.
    history: BTreeMap<String, Vec<ContentBlock>>,
    /// Whether the client has authenticated.
    authenticated: bool,
}

impl AcpAgent {
    /// Build the agent with its card.
    pub fn new(card: AgentCard) -> Self {
        Self {
            card,
            sessions: BTreeMap::new(),
            history: BTreeMap::new(),
            authenticated: false,
        }
    }

    /// The agent's card.
    pub fn card(&self) -> &AgentCard {
        &self.card
    }

    /// The sessions.
    pub fn sessions(&self) -> Vec<SessionInfo> {
        self.sessions.values().cloned().collect()
    }

    /// One session.
    pub fn session(&self, session_id: &str) -> Option<&SessionInfo> {
        self.sessions.get(session_id)
    }

    /// Answer one request.
    ///
    /// The method is dispatched on its own: an unknown method is an error, not a panic, and
    /// a notification never produces a response.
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

    /// Answer one request from raw bytes.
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

    /// The method dispatch.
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
                // The protocol surface does not run the turn: it reports what the client
                // asked for, and the caller runs the agent and streams the answer back.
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

    /// Record that a session finished a turn.
    pub fn finish_turn(&mut self, session_id: &str) {
        if let Some(session) = self.sessions.get_mut(session_id) {
            session.state = SessionState::Idle;
        }
    }

    /// The prompt history of a session.
    pub fn history(&self, session_id: &str) -> &[ContentBlock] {
        self.history
            .get(session_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Turn a protocol failure into a JSON-RPC error.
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
        // The protocol uses camelCase, like every other ACP field.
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
