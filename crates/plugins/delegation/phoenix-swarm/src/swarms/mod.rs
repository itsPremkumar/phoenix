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
    use std::sync::Arc;

    use super::*;
    use crate::swarms::agent::SwarmAgent;
    use crate::swarms::llm::ScriptedLlm;
    use crate::swarms::types::SwarmType;

    fn agent(name: &str) -> Arc<SwarmAgent> {
        Arc::new(SwarmAgent::new(
            name,
            Arc::new(ScriptedLlm::from_texts(Vec::new())),
        ))
    }

    #[test]
    fn build_structure_returns_the_requested_structure() {
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(Vec::new())));
        let structure = build_structure(
            &ctx,
            "unit-swarm",
            SwarmType::SequentialWorkflow,
            vec![agent("worker")],
            &SwarmRouterSettings::new(),
        )
        .expect("a one-agent sequential structure builds");

        assert_eq!(structure.name(), "unit-swarm");
        assert_eq!(structure.swarm_type(), SwarmType::SequentialWorkflow);
    }

    #[test]
    fn build_structure_rejects_a_swarm_without_agents() {
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(Vec::new())));
        let result = build_structure(
            &ctx,
            "empty-swarm",
            SwarmType::SequentialWorkflow,
            Vec::new(),
            &SwarmRouterSettings::new(),
        );

        assert!(
            result.is_err(),
            "a swarm with no agents must be rejected instead of built"
        );
    }
}
