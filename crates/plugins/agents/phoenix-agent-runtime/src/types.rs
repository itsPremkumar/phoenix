use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::BoxFut;
use crate::abort::AbortSignal;

pub use phoenix_agent_types::ai::ThinkingLevel;

pub use phoenix_agent_types::ai::ServiceTier;

pub use phoenix_agent_types::ai::Transport;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolExecutionMode {
    Sequential,
    #[default]
    Parallel,
}

pub use phoenix_agent_types::ai::StopReason;

pub use phoenix_agent_types::ai::TextContent;
pub use phoenix_agent_types::ai::ThinkingContent;
pub use phoenix_agent_types::ai::ImageContent;

pub type AssistantContent = phoenix_agent_types::ai::AssistantContentBlock;

pub use phoenix_agent_types::ai::ToolCall;
pub use phoenix_agent_types::ai::ProviderResponse;
pub use phoenix_agent_types::ai::UsageCost;
pub use phoenix_agent_types::ai::Usage;
pub use phoenix_agent_types::ai::AssistantMessageDiagnostic;

pub fn assistant_message_diagnostic(
    kind: impl Into<String>,
    error: &anyhow::Error,
    details: Option<serde_json::Value>,
) -> AssistantMessageDiagnostic {
    let details_map = details.and_then(|v| match v {
        serde_json::Value::Object(m) => Some(m),
        _ => None,
    });
    AssistantMessageDiagnostic {
        type_: kind.into(),
        timestamp: crate::now_ms().max(0) as u64,
        error: Some(phoenix_agent_types::ai::DiagnosticErrorInfo {
            name: None,
            message: format!("{error:#}"),
            stack: None,
            code: None,
            rest: phoenix_agent_types::JsonMap::new(),
        }),
        details: details_map,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserMessage {
    #[serde(default)]
    pub content: UserContent,
    #[serde(default)]
    pub timestamp: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum UserContent {
    Text(String),
    Parts(Vec<UserPart>),
}

impl Default for UserContent {
    fn default() -> Self {
        UserContent::Text(String::new())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum UserPart {
    Text(TextContent),
    Image(ImageContent),
}

pub use phoenix_agent_types::ai::AssistantMessage;
pub use phoenix_agent_types::ai::ToolResultMessage;
pub type ToolResultContent = phoenix_agent_types::ai::UserContentBlock;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "camelCase")]
pub enum Message {
    User(UserMessage),
    Assistant(AssistantMessage),
    ToolResult(ToolResultMessage),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomAgentMessage {
    pub role: String,
    #[serde(flatten)]
    pub payload: serde_json::Value,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AgentMessage {
    Standard(Message),
    Custom(CustomAgentMessage),
}

impl AgentMessage {
    #[must_use]
    pub fn role(&self) -> &str {
        match self {
            AgentMessage::Standard(Message::User(_)) => "user",
            AgentMessage::Standard(Message::Assistant(_)) => "assistant",
            AgentMessage::Standard(Message::ToolResult(_)) => "toolResult",
            AgentMessage::Custom(custom) => custom.role.as_str(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        AgentMessage::Standard(Message::User(UserMessage {
            content: UserContent::Text(content.into()),
            timestamp: crate::now_ms(),
        }))
    }

    pub fn timestamp(&self) -> i64 {
        match self {
            AgentMessage::Standard(Message::User(m)) => m.timestamp,
            AgentMessage::Standard(Message::Assistant(m)) => m.timestamp as i64,
            AgentMessage::Standard(Message::ToolResult(m)) => m.timestamp as i64,
            AgentMessage::Custom(m) => m
                .payload
                .get("timestamp")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0),
        }
    }
}

impl From<Message> for AgentMessage {
    fn from(m: Message) -> Self {
        AgentMessage::Standard(m)
    }
}

impl From<AssistantMessage> for AgentMessage {
    fn from(m: AssistantMessage) -> Self {
        AgentMessage::Standard(Message::Assistant(m))
    }
}

impl From<ToolResultMessage> for AgentMessage {
    fn from(m: ToolResultMessage) -> Self {
        AgentMessage::Standard(Message::ToolResult(m))
    }
}

impl From<UserMessage> for AgentMessage {
    fn from(m: UserMessage) -> Self {
        AgentMessage::Standard(Message::User(m))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub api: String,
    pub provider: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub reasoning: bool,
    #[serde(default)]
    pub cost: UsageCost,
    #[serde(rename = "contextWindow", default)]
    pub context_window: u64,
    #[serde(rename = "maxTokens", default)]
    pub max_tokens: u64,
    #[serde(
        rename = "maxTokensExplicit",
        default,
        skip_serializing_if = "is_false"
    )]
    pub max_tokens_explicit: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(value: &bool) -> bool {
    !*value
}

impl Model {
    #[must_use]
    pub fn unknown() -> Self {
        Model {
            id: "unknown".into(),
            name: "unknown".into(),
            api: "unknown".into(),
            provider: "unknown".into(),
            base_url: String::new(),
            reasoning: false,
            cost: UsageCost::default(),
            context_window: 0,
            max_tokens: 0,
            max_tokens_explicit: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AgentToolResult {
    pub content: Vec<ToolResultContent>,
    #[serde(default)]
    pub details: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminate: Option<bool>,
}

impl AgentToolResult {
    pub fn text(s: impl Into<String>) -> Self {
        AgentToolResult {
            content: vec![phoenix_agent_types::ai::UserContentBlock::Text(
                phoenix_agent_types::ai::TextContent::new(s),
            )],
            details: serde_json::Value::Null,
            terminate: None,
        }
    }

    pub fn error(s: impl Into<String>) -> Self {
        AgentToolResult {
            content: vec![phoenix_agent_types::ai::UserContentBlock::Text(
                phoenix_agent_types::ai::TextContent::new(s),
            )],
            details: serde_json::Value::Object(serde_json::Map::new()),
            terminate: None,
        }
    }
}

pub type AgentToolUpdateCallback = Arc<dyn Fn(AgentToolResult) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolProgressCadence {
    pub after_ms: u64,
    pub every_ms: u64,
}

impl Default for ToolProgressCadence {
    fn default() -> Self {
        ToolProgressCadence {
            after_ms: 60_000,
            every_ms: 60_000,
        }
    }
}

pub trait AgentTool: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn parameters(&self) -> &serde_json::Value;
    fn label(&self) -> &str {
        self.name()
    }
    fn prepare_arguments(&self, _args: &serde_json::Value) -> Option<serde_json::Value> {
        None
    }
    fn accepts_alias(&self, _name: &str) -> bool {
        false
    }
    fn execute(
        self: Arc<Self>,
        tool_call_id: String,
        params: serde_json::Value,
        signal: AbortSignal,
        on_update: AgentToolUpdateCallback,
    ) -> BoxFut<'static, anyhow::Result<AgentToolResult>>;
    fn execution_mode(&self) -> Option<ToolExecutionMode> {
        None
    }
}

#[derive(Clone, Default)]
pub struct AgentContext {
    pub system_prompt: String,
    pub messages: Vec<AgentMessage>,
    pub tools: Vec<Arc<dyn AgentTool>>,
}

#[derive(Debug, Clone)]
pub enum AgentEvent {
    AgentStart,
    AgentEnd {
        messages: Vec<AgentMessage>,
    },
    TurnStart,
    TurnEnd {
        message: AgentMessage,
        tool_results: Vec<ToolResultMessage>,
    },
    MessageStart {
        message: AgentMessage,
    },
    MessageUpdate {
        message: Arc<AgentMessage>,
        assistant_message_event: Arc<crate::stream::AssistantMessageEvent>,
    },
    MessageEnd {
        message: AgentMessage,
    },
    ToolExecutionStart {
        tool_call_id: String,
        tool_name: String,
        args: serde_json::Value,
    },
    ToolExecutionProgress {
        tool_call_id: String,
        tool_name: String,
        elapsed_ms: u64,
    },
    ToolExecutionUpdate {
        tool_call_id: String,
        tool_name: String,
        args: serde_json::Value,
        partial_result: AgentToolResult,
    },
    ToolExecutionEnd {
        tool_call_id: String,
        tool_name: String,
        result: AgentToolResult,
        is_error: bool,
    },
}

#[derive(Debug, Clone, Default)]
pub struct BeforeToolCallResult {
    pub block: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AfterToolCallResult {
    pub content: Option<Vec<ToolResultContent>>,
    pub details: Option<serde_json::Value>,
    pub is_error: Option<bool>,
    pub terminate: Option<bool>,
}

#[derive(Clone)]
pub struct BeforeToolCallContext {
    pub assistant_message: AssistantMessage,
    pub tool_call: ToolCall,
    pub args: serde_json::Value,
    pub context: AgentContext,
}

#[derive(Clone)]
pub struct AfterToolCallContext {
    pub assistant_message: AssistantMessage,
    pub tool_call: ToolCall,
    pub args: serde_json::Value,
    pub result: AgentToolResult,
    pub is_error: bool,
    pub context: AgentContext,
}

#[derive(Clone)]
pub struct ShouldStopAfterTurnContext {
    pub message: AssistantMessage,
    pub tool_results: Vec<ToolResultMessage>,
    pub context: AgentContext,
    pub new_messages: Vec<AgentMessage>,
}

pub type GetContinuationMessagesContext = ShouldStopAfterTurnContext;
