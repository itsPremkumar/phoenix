pub mod context;
pub mod error;
pub mod service;

pub use context::AgentContext;
pub use error::{AgentError, Result, format_user_error};
pub use service::{
    AgentResponse, AgentService, AgentStreamResponse, ApprovalCallback, BgTaskMeta, BrainRebuild,
    ChannelSessionEvent, MessageQueueCallback, PendingOrigin, ProgressCallback, ProgressEvent,
    PushOrigin, QueuedUserMessage, SshPasswordCallback, SudoCallback, ToolApprovalInfo,
};
