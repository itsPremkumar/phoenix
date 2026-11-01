//! The Four Connected Graph Domains of Phoenix.

pub mod capability;
pub mod event;
pub mod execution;
pub mod knowledge;

pub use capability::{CapabilityNode, PermissionScopeNode, PluginNode, ToolNode};
pub use event::{ActionOutcomeNode, EventEnvelope, RuleEvaluationNode, TriggerNode};
pub use execution::{CheckpointNode, GoalNode, TaskDependencyEdge, TaskExecutionState, TaskNode};
pub use knowledge::{ClaimStatus, EntityKind, KnowledgeClaim, KnowledgeEntity, ProvenanceRecord};
