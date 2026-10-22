//! The Agent Client Protocol (ACP) for Phoenix.
//!
//! ACP is how an *editor* talks to an *agent*. The editor is the client; Phoenix is the
//! agent. The editor creates a session, sends prompts, receives streamed updates, and
//! answers the permission questions Phoenix asks.
//!
//! This crate implements the protocol, not the work. The [`server::AcpBackend`] trait is
//! the seam: Phoenix's threads, runs and tools implement it, and the protocol layer turns
//! their events into `session/update` notifications. That split keeps the protocol
//! testable without a database, a provider or a sandbox, and it keeps the protocol
//! independent of how Phoenix happens to store a conversation.
//!
//! The method set:
//!
//! | Method | Direction | Purpose |
//! |---|---|---|
//! | `initialize` | client → agent | Negotiate the protocol version and capabilities. |
//! | `authenticate` | client → agent | Authenticate; Phoenix uses its own configuration. |
//! | `session/new` | client → agent | Start a session. |
//! | `session/load` | client → agent | Resume a session. |
//! | `session/prompt` | client → agent | Run a turn. |
//! | `session/cancel` | client → agent | Stop the running turn. |
//! | `session/list` | client → agent | List the sessions. |
//! | `session/delete` | client → agent | Delete a session. |
//! | `session/fork` | client → agent | Fork a session. |
//! | `session/close` | client → agent | Close a session. |
//! | `session/update` | agent → client | Streamed progress. |
//! | `session/request_permission` | agent → client | Ask for a decision. |
//! | `fs/read_text_file` | client → agent | Read a file. |
//! | `fs/write_text_file` | client → agent | Write a file. |
//!
//! The transport is newline-delimited JSON-RPC 2.0 over stdio.

pub mod error;
pub mod protocol;
pub mod rpc;
pub mod server;
pub mod transport;

pub use error::{code, AcpError};
pub use protocol::{
    ContentBlock, InitializeRequest, InitializeResponse, PermissionOption, PermissionOptionKind,
    PermissionOutcome, PromptRequest, PromptResponse, ReadTextFileRequest,
    RequestPermissionRequest, RequestPermissionResponse, SessionConfigOption, SessionInfo,
    SessionListResponse, SessionMode, SessionModes, SessionRequest, SessionResponse, SessionUpdate,
    SessionUpdateNotification, StopReason, ToolCall, ToolCallContent, ToolCallStatus,
    ToolCallUpdate, ToolKind, Usage, AGENT_NAME, PROTOCOL_VERSION, SUPPORTED_METHODS,
};
pub use rpc::{Incoming, Notification, Outbound, Request, Response, ResponseError};
pub use server::{
    default_config_options, default_modes, default_permission_options, pending_tool_call,
    session_info, tool_call_status, AcpBackend, AcpEvent, AcpEventStream, AcpRole, AcpServer,
};
pub use transport::serve;
