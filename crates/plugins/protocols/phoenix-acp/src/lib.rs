pub mod core;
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

// Additive W2 protocol core; existing server/router are untouched.
pub use core::{
    method_role, AcpCore, AgentCardView, MethodRole, WireProfile, ACP_METHOD_COUNT, ACP_METHODS,
    EXTRA_METHODS, OUTBOUND_METHODS, UNION_METHOD_COUNT, UNION_METHODS,
};
