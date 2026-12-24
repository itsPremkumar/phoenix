#![forbid(unsafe_code)]
pub mod agent;
pub mod audit;
pub mod budget;
pub mod correlation;
pub mod cost;
pub mod error;
pub mod event;
pub mod failure;
pub mod i18n;
pub mod ids;
pub mod invariants;
pub mod message;
pub mod model;
mod num;
pub mod record_id;
pub mod redact;
pub mod state;
pub mod tool;
pub mod workforce;

pub use agent::SpecialistRole;
pub use audit::{AuditActor, AuditEvent, AuditKind, AuditOutcome, AUDIT_SCHEMA_VERSION};
pub use budget::{Budget, BudgetSnapshot, BudgetTracker, CostReservation};
pub use correlation::Correlation;
pub use error::{ErrorClass, PhoenixError, Result};
pub use event::{EventKind, PhoenixEvent, Severity};
pub use failure::{classify, NodeFailureClass};
pub use ids::{
    AgentId, AgentMessageId, ApprovalId, ArtifactId, AutomationId, EventId, GoalId, MemoryId,
    MessageId, RunId, SwarmId, TaskId, ThreadId,
};
pub use invariants::{InvariantCheck, InvariantRegistry, InvariantReport, InvariantResult};
pub use message::{ContentPart, Message, Role, ToolCall};
pub use model::{
    Capabilities, CapabilitySource, CapabilityState, FallbackMode, FinishReason, ModelDescriptor,
    Pricing, ProviderKind, Usage,
};
pub use redact::redact;
pub use state::{GoalState, RunState, TaskState};
pub use tool::{
    ProcessSandboxMode, RiskLevel, ToolCapability, ToolDecision, ToolOutput, ToolSource, ToolSpec,
};
pub use workforce::{
    normalize_bot_name, AgentMessageKind, AgentMessageStatus, BotPatch, BotState, SwarmState,
    MAX_MESSAGE_CHARS,
};

pub trait EventSink: Send + Sync + 'static {
    fn emit(&self, event: PhoenixEvent);
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoopEventSink;

impl EventSink for NoopEventSink {
    fn emit(&self, _event: PhoenixEvent) {}
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
