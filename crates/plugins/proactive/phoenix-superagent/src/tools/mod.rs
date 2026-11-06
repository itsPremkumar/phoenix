//! Tool Definitions for Router and Worker Agents.
//!
//! The tool surface enforces the mandate's capability tokens at the
//! tool-layer side of the two-sided model (plan §5.A A6): tools that carry
//! capabilities (via `with_capabilities`) refuse exercises outside them and
//! map every refusal into the shared Phoenix error taxonomy. The pure guard
//! lives in [`enforce`]; the sandbox underneath stays the real boundary.
//! The enforcement map — which tool checks which dimension, and which
//! arguments carry no capability dimension at all — is documented per tool
//! in [`router_tools`] and [`worker_tools`].

pub mod router_tools;
pub mod worker_tools;

/// Capability-token enforcement at the superagent's tool surface (A6).
///
/// Declared here with `#[path]` so the pure guard compiles and its tests
/// run without editing `lib.rs` (whose module list is orchestrator-owned).
/// When `lib.rs` gains `pub mod enforce;`, delete this shim block and move
/// imports from `crate::tools::enforce` to `crate::enforce`.
#[path = "../enforce.rs"]
pub mod enforce;

pub use enforce::{CapabilityGuard, CapabilityViolation};
pub use router_tools::{
    EngineEvalReadModel, EvalReadModel, SuperagentEvalDecideTool, SuperagentEvalReadTool,
    SuperagentEvalTool, SuperagentReplyTool, SuperagentRouteTool, SuperagentTicketNoteTool,
    SuperagentTicketRetryTool, SuperagentTicketStatusTool, SuperagentTriggerRequeueTool,
};
pub use worker_tools::{
    SuperagentWorkerAckTool, SuperagentWorkerAttentionTool, SuperagentWorkerFollowTool,
    SuperagentWorkerHandbackTool, SuperagentWorkerReportTool, SuperagentWorkerUnrelatedTool,
};
