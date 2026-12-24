#![forbid(unsafe_code)]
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
pub use transport::{serve, serve_with_prompt_limit};

/// Plugin id preserved for the stdio ACP surface (alias used by the A2A HTTP plugin).
pub const ACP_PLUGIN_ID: &str = "phoenix.protocols.acp";

// W3 protocol core: shared vocabulary plus flag-gated dispatch in both transports.
pub use core::{
    flags, method_role, AcpCore, AgentCardView, CoreRoute, MethodRole, WireProfile,
    ACP_METHOD_COUNT, ACP_METHODS, EXTRA_METHODS, OUTBOUND_METHODS, UNION_METHOD_COUNT,
    UNION_METHODS,
};

#[cfg(test)]
mod plugin_format_tests {
    use super::*;

    #[test]
    fn acp_plugin_id_is_stable() {
        assert_eq!(ACP_PLUGIN_ID, "phoenix.protocols.acp");
    }

    #[test]
    fn advertised_method_counts_are_stable() {
        assert_eq!(ACP_METHODS.len(), ACP_METHOD_COUNT);
        assert_eq!(ACP_METHOD_COUNT, 19);
        assert_eq!(
            WireProfile::A2aHttp.advertised_methods().len(),
            10
        );
    }
}
