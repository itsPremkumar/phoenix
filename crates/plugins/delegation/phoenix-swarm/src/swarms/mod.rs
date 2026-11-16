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
