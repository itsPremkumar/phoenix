//! `swarms` — a Rust port of the [kyegomez/swarms](https://github.com/kyegomez/swarms)
//! multi-agent orchestration library, embedded in Phoenix as a subsystem of
//! `phoenix-swarm`. (Moved from the former `phoenix-swarms` crate, which is now
//! a compatibility shim re-exporting this module — see
//! `docs/CRATE_CONSOLIDATION_PLAN.md`, Merge Group 1.)
//!
//! Everything the Python library exposes is reimplemented here as first-class,
//! typed, async Rust: the autonomous [`agent::SwarmAgent`], the shared
//! [`conversation::Conversation`] transcript, tool calling with retries and
//! handoffs ([`tools`]), long-term memory with RAG retrieval ([`memory`]),
//! durable [`store`] persistence on SurrealDB, and the full catalogue of
//! multi-agent [`structures`] (sequential/concurrent workflows, flow-DAG
//! rearrangement, hierarchical direction, mixture-of-agents, majority voting,
//! group chats, councils, debates, graph workflows, planners, auto-builders,
//! routers, and more). Existing Phoenix crates are untouched; this module only
//! adds the orchestration surface and wires execution through Phoenix's
//! `ModelRouter` when the `router` feature is enabled.

pub mod agent;
pub mod channels;
pub mod conversation;
pub mod error;
pub mod llm;
pub mod memory;
pub mod store;
pub mod structures;
pub mod tools;
pub mod transforms;
pub mod types;

#[cfg(feature = "server")]
pub mod api;

// -- Core -------------------------------------------------------------------

pub use agent::{
    run_agents_concurrently, HandoffRegistry, HandoffTool, StoppingCondition, SwarmAgent,
    SwarmAgentBuilder,
};
pub use channels::{CommsChannel, CommsMessage, FileChannel, QueueChannel};
pub use conversation::{Conversation, ConversationMessage};
pub use error::{Result, SwarmsError};
pub use llm::{
    extract_json, request_json, LlmRequest, LlmResponse, LlmToolCall, ScriptedLlm, StreamCallback,
    SwarmLlm, ToolSchema,
};
pub use memory::{MemoryHit, StoreMemory, SwarmsMemory};
pub use store::{
    AgentRecord, ArtifactRecord, ConversationRecord, MemoryRecord, RunEventRecord, RunState,
    SwarmRunRecord, SwarmsStore,
};
pub use tools::{DeferredCatalog, FunctionTool, SwarmTool, ToolRegistry};
pub use transforms::{transform_messages, TransformConfig, TransformResult};
pub use types::{
    estimate_tokens, generate_id, AgentSpec, ChatTurn, OutputType, SwarmRouterConfig, SwarmType,
    ToolCallRecord, TurnRole, UsageSnapshot,
};

// -- Structures -------------------------------------------------------------

#[cfg(feature = "server")]
pub use api::{plugin_router, router, SwarmsApiState};
pub use structures::auto_swarm_builder::AutoSwarmBuilder;
pub use structures::swarm_router::{
    build_structure, SwarmRouter, SwarmRouterSettings, ROUTER_SUPPORTED,
};
pub use structures::util::MULTI_AGENT_COLLAB_PROMPT;
pub use structures::{agent_from_spec, SwarmContext, SwarmStructure};

#[cfg(test)]
mod tests {
    #[test]
    fn workspace_compiles() {
        assert!(true);
    }
}
