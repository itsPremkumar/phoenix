//! Phoenix domain core.
//!
//! This crate is intentionally dependency-light: it contains identifiers, errors, messages,
//! model descriptors, execution state machines, budgets, events and tool contracts. It has no
//! knowledge of HTTP, SQL, providers or UI, which keeps the dependency graph acyclic and makes
//! the domain testable in isolation.

pub mod agent;
pub mod audit;
pub mod budget;
pub mod cost;
pub mod error;
pub mod event;
pub mod failure;
pub mod i18n;
pub mod ids;
pub mod invariants;
pub mod message;
pub mod model;
pub mod redact;
pub mod state;
pub mod tool;
pub mod workforce;

pub use agent::SpecialistRole;
pub use audit::{AuditActor, AuditEvent, AuditKind, AuditOutcome, AUDIT_SCHEMA_VERSION};
pub use budget::{Budget, BudgetSnapshot, BudgetTracker, CostReservation};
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
pub use tool::{ProcessSandboxMode, RiskLevel, ToolDecision, ToolOutput, ToolSource, ToolSpec};
pub use workforce::{
    normalize_bot_name, AgentMessageKind, AgentMessageStatus, BotPatch, BotState, SwarmState,
    MAX_MESSAGE_CHARS,
};

/// Sink for execution events. Implementations must be non-blocking and must not panic.
pub trait EventSink: Send + Sync + 'static {
    fn emit(&self, event: PhoenixEvent);
}

/// Sink that discards everything. Useful for tests and for headless workers that do not record.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopEventSink;

impl EventSink for NoopEventSink {
    fn emit(&self, _event: PhoenixEvent) {}
}

/// Crate version, surfaced by the health endpoint.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
