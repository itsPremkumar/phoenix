//! The Agent Client Protocol wire types.
//!
//! ACP is JSON-RPC 2.0 with a fixed method set. This module holds the request, response and
//! notification shapes, plus the constants that name the methods and the update kinds.
//!
//! Everything is `camelCase` on the wire, matching the protocol, and every optional field is
//! omitted rather than sent as `null`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The protocol version Phoenix implements.
pub const PROTOCOL_VERSION: u32 = 1;

/// The methods the server answers.
///
/// An editor that wants to spawn Phoenix reads this to learn what it can ask for, so the
/// list is the dispatch table and not a description of it.
pub const SUPPORTED_METHODS: &[&str] = &[
    method::INITIALIZE,
    method::AUTHENTICATE,
    method::SESSION_NEW,
    method::SESSION_LOAD,
    method::SESSION_LIST,
    method::SESSION_DELETE,
    method::SESSION_FORK,
    method::SESSION_CLOSE,
    method::SESSION_PROMPT,
    method::SESSION_CANCEL,
    method::SESSION_SET_MODE,
    method::FS_READ_TEXT_FILE,
    method::FS_WRITE_TEXT_FILE,
    method::TERMINAL_CREATE,
    method::TERMINAL_OUTPUT,
    method::TERMINAL_WAIT_FOR_EXIT,
    method::TERMINAL_KILL,
    method::TERMINAL_RELEASE,
    method::ELICITATION_CREATE,
];

/// The agent's name, reported in `initialize`.
pub const AGENT_NAME: &str = "phoenix";

/// The methods Phoenix answers.
pub mod method {
    pub const INITIALIZE: &str = "initialize";
    pub const AUTHENTICATE: &str = "authenticate";
    pub const SESSION_NEW: &str = "session/new";
    pub const SESSION_LOAD: &str = "session/load";
    pub const SESSION_PROMPT: &str = "session/prompt";
    pub const SESSION_CANCEL: &str = "session/cancel";
    pub const SESSION_LIST: &str = "session/list";
    pub const SESSION_DELETE: &str = "session/delete";
    pub const SESSION_FORK: &str = "session/fork";
    pub const SESSION_CLOSE: &str = "session/close";
    pub const SESSION_SET_MODE: &str = "session/set_mode";
    pub const SESSION_UPDATE: &str = "session/update";
    pub const SESSION_REQUEST_PERMISSION: &str = "session/request_permission";
    pub const FS_READ_TEXT_FILE: &str = "fs/read_text_file";
    pub const FS_WRITE_TEXT_FILE: &str = "fs/write_text_file";
    pub const TERMINAL_CREATE: &str = "terminal/create";
    pub const TERMINAL_OUTPUT: &str = "terminal/output";
    pub const TERMINAL_WAIT_FOR_EXIT: &str = "terminal/wait_for_exit";
    pub const TERMINAL_KILL: &str = "terminal/kill";
    pub const TERMINAL_RELEASE: &str = "terminal/release";
    pub const ELICITATION_CREATE: &str = "elicitation/create";
}

/// The `sessionUpdate` discriminator values.
pub mod update_kind {
    pub const USER_MESSAGE_CHUNK: &str = "user_message_chunk";
    pub const AGENT_MESSAGE_CHUNK: &str = "agent_message_chunk";
    pub const AGENT_THOUGHT_CHUNK: &str = "agent_thought_chunk";
    pub const TOOL_CALL: &str = "tool_call";
    pub const TOOL_CALL_UPDATE: &str = "tool_call_update";
    pub const PLAN: &str = "plan";
    pub const CURRENT_MODE_UPDATE: &str = "current_mode_update";
    pub const CONFIG_OPTION_UPDATE: &str = "config_option_update";
    pub const SESSION_INFO_UPDATE: &str = "session_info_update";
    pub const USAGE_UPDATE: &str = "usage_update";
}

// ---------------------------------------------------------------------------
// initialize
// ---------------------------------------------------------------------------

/// The `initialize` request.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeRequest {
    /// The protocol version the client speaks.
    #[serde(default)]
    pub protocol_version: Option<u32>,
    /// What the client can do.
    #[serde(default)]
    pub client_capabilities: ClientCapabilities,
    /// The client's identity.
    #[serde(default)]
    pub client_info: Option<Implementation>,
}

/// What the client is able to do.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientCapabilities {
    /// The client can serve file reads.
    #[serde(default)]
    pub fs: FileSystemCapabilities,
    /// The client can host terminals.
    #[serde(default)]
    pub terminal: bool,
}

/// The client's file-system capabilities.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSystemCapabilities {
    #[serde(default)]
    pub read_text_file: bool,
    #[serde(default)]
    pub write_text_file: bool,
}

/// An implementation's name and version.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Implementation {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// The `initialize` response.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResponse {
    /// The protocol version Phoenix implements.
    pub protocol_version: u32,
    /// What Phoenix can do.
    pub agent_capabilities: AgentCapabilities,
    /// The ways a client can authenticate.
    pub auth_methods: Vec<AuthMethod>,
    /// Phoenix's identity.
    pub agent_info: Implementation,
}

/// What Phoenix can do.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCapabilities {
    /// Phoenix can resume a persisted session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load_session: Option<bool>,
    /// The session-level capabilities.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_capabilities: Option<SessionCapabilities>,
    /// What a prompt may carry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_capabilities: Option<PromptCapabilities>,
}

/// The session-level capabilities.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCapabilities {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delete: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub close: Option<Value>,
}

/// What a prompt may carry.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptCapabilities {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub embedded_context: Option<bool>,
}

/// A way to authenticate.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthMethod {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

// ---------------------------------------------------------------------------
// sessions
// ---------------------------------------------------------------------------

/// The `session/new` and `session/load` request.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRequest {
    /// The working directory the session runs in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Extra directories the session may read.
    #[serde(default)]
    pub additional_directories: Vec<String>,
    /// The MCP servers the client offers.
    #[serde(default)]
    pub mcp_servers: Vec<McpServer>,
}

/// An MCP server the client offers.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum McpServer {
    Stdio {
        name: String,
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: Vec<EnvVar>,
    },
    Http {
        name: String,
        url: String,
        #[serde(default)]
        headers: Vec<EnvVar>,
    },
    Sse {
        name: String,
        url: String,
    },
}

/// A name/value pair.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvVar {
    pub name: String,
    pub value: String,
}

/// The `session/new` response.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionResponse {
    /// The session's identifier.
    pub session_id: String,
    /// The modes the session offers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modes: Option<SessionModes>,
    /// The settings a client may change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_options: Option<Vec<SessionConfigOption>>,
}

/// The modes a session offers.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionModes {
    pub current_mode_id: String,
    pub available_modes: Vec<SessionMode>,
}

/// One mode.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMode {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A setting a client may change.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionConfigOption {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// `mode`, `model`, `model_config` or `thought_level`.
    pub category: String,
    /// `select` or `boolean`.
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_value: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<SessionConfigOptionChoice>>,
}

/// One choice of a `select` setting.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionConfigOptionChoice {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// The `session/list` request.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionListRequest {
    #[serde(default)]
    pub cursor: Option<String>,
}

/// The `session/list` response.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionListResponse {
    pub sessions: Vec<SessionInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// A session's metadata.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

/// The `session/fork` request.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionForkRequest {
    #[serde(default)]
    pub session_id: Option<String>,
}

/// The `session/fork` response.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionForkResponse {
    pub session_id: String,
}

/// The `session/prompt` request.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptRequest {
    pub session_id: String,
    #[serde(default)]
    pub prompt: Vec<ContentBlock>,
}

/// One piece of a prompt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ContentBlock {
    /// Plain text.
    Text { text: String },
    /// An inline image.
    Image {
        data: String,
        mime_type: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uri: Option<String>,
    },
    /// An embedded resource.
    Resource { resource: Resource },
    /// A link to a resource.
    ResourceLink {
        uri: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mime_type: Option<String>,
    },
}

/// An embedded resource.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resource {
    pub uri: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
}

/// The `session/prompt` response.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptResponse {
    /// `end_turn`, `max_tokens`, `max_turn_requests`, `refusal` or `cancelled`.
    pub stop_reason: StopReason,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
}

/// Why a prompt ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    MaxTokens,
    MaxTurnRequests,
    Refusal,
    Cancelled,
}

/// The token usage of a turn.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    #[serde(default)]
    pub total_tokens: u64,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thought_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<u64>,
}

// ---------------------------------------------------------------------------
// session updates
// ---------------------------------------------------------------------------

/// A `session/update` notification.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUpdateNotification {
    pub session_id: String,
    pub update: SessionUpdate,
}

/// One streamed update.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "sessionUpdate", rename_all = "snake_case")]
pub enum SessionUpdate {
    /// A piece of the user's message.
    UserMessageChunk { content: ContentBlock },
    /// A piece of the agent's message.
    AgentMessageChunk { content: ContentBlock },
    /// A piece of the agent's reasoning.
    AgentThoughtChunk { content: ContentBlock },
    /// A tool call started.
    ToolCall { tool_call: ToolCall },
    /// A tool call progressed.
    ToolCallUpdate { tool_call_update: ToolCallUpdate },
    /// The agent published a plan.
    Plan { plan: Plan },
    /// The session's mode changed.
    CurrentModeUpdate { current_mode_id: String },
    /// The session's settings changed.
    ConfigOptionUpdate {
        config_options: Vec<SessionConfigOption>,
    },
    /// The session's metadata changed.
    SessionInfoUpdate {
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        updated_at: Option<String>,
    },
    /// The context window's usage changed.
    UsageUpdate {
        used: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        context_limit: Option<u64>,
    },
}

/// A tool call.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    pub tool_call_id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<ToolKind>,
    /// `pending`, `in_progress`, `completed` or `failed`.
    pub status: ToolCallStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub content: Vec<ToolCallContent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locations: Vec<ToolCallLocation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_input: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_output: Option<Value>,
}

/// What a tool does, for the client's iconography.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    Fetch,
    SwitchMode,
    Other,
}

/// How far along a tool call is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallStatus {
    #[default]
    Pending,
    InProgress,
    Completed,
    Failed,
}

/// One piece of a tool call's output.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolCallContent {
    /// Plain content.
    Content { content: ContentBlock },
    /// A file diff.
    Diff {
        path: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        old_text: Option<String>,
        new_text: String,
    },
    /// A terminal session the call is attached to.
    Terminal { terminal_id: String },
}

/// Where a tool call touched the workspace.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallLocation {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// A change to a tool call.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallUpdate {
    pub tool_call_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<ToolKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<ToolCallStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub content: Vec<ToolCallContent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locations: Vec<ToolCallLocation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_input: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_output: Option<Value>,
}

/// A plan the agent published.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub entries: Vec<PlanEntry>,
}

/// One entry of a plan.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEntry {
    pub content: String,
    pub priority: PlanPriority,
    pub status: PlanEntryStatus,
}

/// A plan entry's priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanPriority {
    High,
    Medium,
    Low,
}

/// A plan entry's status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanEntryStatus {
    Pending,
    InProgress,
    Completed,
}

// ---------------------------------------------------------------------------
// permissions
// ---------------------------------------------------------------------------

/// The `session/request_permission` request Phoenix sends to the client.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestPermissionRequest {
    pub session_id: String,
    pub tool_call: ToolCallUpdate,
    pub options: Vec<PermissionOption>,
}

/// One choice the client may make.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionOption {
    /// The identifier the client sends back.
    pub option_id: String,
    /// The label shown to the operator.
    pub name: String,
    /// What the choice means.
    pub kind: PermissionOptionKind,
}

/// What a permission choice means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionOptionKind {
    AllowOnce,
    AllowAlways,
    RejectOnce,
    RejectAlways,
}

/// The `session/request_permission` response.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestPermissionResponse {
    pub outcome: PermissionOutcome,
}

/// What the client decided.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "outcome",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum PermissionOutcome {
    /// The client picked an option.
    Selected { option_id: String },
    /// The client cancelled.
    Cancelled,
}

/// An answer the client gave to a request Phoenix sent.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerAnswer {
    /// The client answered a permission request.
    Permission(PermissionOutcome),
    /// The client answered an elicitation.
    Elicitation(ElicitationOutcome),
}

// ---------------------------------------------------------------------------
// elicitation
// ---------------------------------------------------------------------------

/// The `elicitation/create` request Phoenix sends to the client.
///
/// Elicitation is how an agent asks the client to fill something in — a form, a choice, a
/// missing piece of configuration — as opposed to a permission request, which asks the
/// client to *allow* something.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationRequest {
    /// The scope the answer applies to.
    pub mode: ElicitationMode,
    /// What the agent wants.
    pub message: String,
    /// The JSON Schema the answer must satisfy.
    pub schema: Value,
}

/// Where an elicitation's answer applies.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationMode {
    /// `form` is the only mode Phoenix uses.
    pub mode: String,
    /// The scope of the answer.
    pub scope: ElicitationScope,
}

/// The scope of an elicitation's answer.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationScope {
    /// `session` or `connection`.
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

/// The `elicitation/create` response.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationResponse {
    /// `accept`, `decline` or `cancel`.
    pub action: String,
    /// The answer, when the action was `accept`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<Value>,
}

/// What the client decided.
#[derive(Debug, Clone, PartialEq)]
pub enum ElicitationOutcome {
    /// The client filled the form in.
    Accepted(Value),
    /// The client declined to answer.
    Declined,
    /// The client cancelled.
    Cancelled,
}

impl ElicitationOutcome {
    /// The value the client supplied, if any.
    pub fn content(&self) -> Option<&Value> {
        match self {
            ElicitationOutcome::Accepted(value) => Some(value),
            _ => None,
        }
    }
}

/// The `elicitation/create` response, as the protocol names it.
///
/// The outcome is carried by the response's `action` and `content` fields; this type
/// exists so a caller can name the shape.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationOutcomeResponse {
    /// `accept`, `decline` or `cancel`.
    pub action: String,
    /// The answer, when the action was `accept`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<Value>,
}

// ---------------------------------------------------------------------------
// filesystem and terminal
// ---------------------------------------------------------------------------

/// The `fs/read_text_file` request.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTextFileRequest {
    #[serde(default)]
    pub session_id: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// The `fs/read_text_file` response.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTextFileResponse {
    pub content: String,
}

/// The `fs/write_text_file` request.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteTextFileRequest {
    #[serde(default)]
    pub session_id: String,
    pub path: String,
    pub content: String,
}

/// The `terminal/create` request.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalCreateRequest {
    #[serde(default)]
    pub session_id: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: Vec<EnvVar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_byte_limit: Option<u64>,
}

/// The `terminal/create` response.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalCreateResponse {
    pub terminal_id: String,
}

/// The `terminal/output` request.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalOutputRequest {
    #[serde(default)]
    pub session_id: String,
    pub terminal_id: String,
}

/// The `terminal/output` response.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalOutputResponse {
    pub output: String,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_status: Option<ExitStatus>,
}

/// How a terminal ended.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExitStatus {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signal: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_block_round_trips() {
        let block = ContentBlock::Text { text: "hi".into() };
        let json = serde_json::to_value(&block).expect("serializes");
        assert_eq!(json["type"], "text");
        assert_eq!(json["text"], "hi");
        let back: ContentBlock = serde_json::from_value(json).expect("parses");
        assert_eq!(block, back);
    }

    #[test]
    fn an_image_block_uses_the_camel_case_mime_type() {
        let block = ContentBlock::Image {
            data: "AAAA".into(),
            mime_type: "image/png".into(),
            uri: None,
        };
        let json = serde_json::to_value(&block).expect("serializes");
        assert_eq!(json["mimeType"], "image/png");
    }

    #[test]
    fn a_session_update_is_tagged() {
        let update = SessionUpdate::AgentMessageChunk {
            content: ContentBlock::Text { text: "x".into() },
        };
        let json = serde_json::to_value(&update).expect("serializes");
        assert_eq!(json["sessionUpdate"], "agent_message_chunk");
    }

    #[test]
    fn a_permission_outcome_parses() {
        let outcome: PermissionOutcome = serde_json::from_value(
            serde_json::json!({"outcome": "selected", "optionId": "allow_once"}),
        )
        .expect("parses");
        assert_eq!(
            outcome,
            PermissionOutcome::Selected {
                option_id: "allow_once".into()
            }
        );
        let outcome: PermissionOutcome =
            serde_json::from_value(serde_json::json!({"outcome": "cancelled"})).expect("parses");
        assert_eq!(outcome, PermissionOutcome::Cancelled);
    }

    #[test]
    fn a_prompt_request_parses_content_blocks() {
        let request: PromptRequest = serde_json::from_value(serde_json::json!({
            "sessionId": "s1",
            "prompt": [
                {"type": "text", "text": "hello"},
                {"type": "image", "data": "AAA", "mimeType": "image/png"}
            ]
        }))
        .expect("parses");
        assert_eq!(request.session_id, "s1");
        assert_eq!(request.prompt.len(), 2);
    }

    #[test]
    fn an_sse_mcp_server_is_recognised() {
        let server: McpServer = serde_json::from_value(
            serde_json::json!({"type": "sse", "name": "n", "url": "https://x"}),
        )
        .expect("parses");
        assert!(matches!(server, McpServer::Sse { .. }));
    }
}
