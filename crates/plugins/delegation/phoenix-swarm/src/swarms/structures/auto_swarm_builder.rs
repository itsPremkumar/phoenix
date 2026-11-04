//! `AutoSwarmBuilder` (`swarms/structs/auto_swarm_builder.py` port): an LLM
//! designs the swarm — agent roster, prompts, roles, and architecture — as a
//! validated [`crate::swarms::types::SwarmRouterConfig`]; it either returns the spec
//! (`swarm_type = "return-agents"`) or builds and runs it through
//! [`crate::swarms::structures::swarm_router::SwarmRouter`].

use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::llm::{request_json, LlmRequest};
use crate::swarms::structures::{impl_structure, SwarmContext, SwarmStructure};
use crate::swarms::types::{SwarmRouterConfig, SwarmType};
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::sync::Arc;

/// Boss design rubric (BOSS_SYSTEM_PROMPT, condensed): names the architecture
/// catalogue and the agent-design principles.
pub const BOSS_SYSTEM_PROMPT: &str = "You are an elite swarm architect. Design a multi-agent swarm for the task. \
Choose one architecture: AgentRearrange (flow DAG, e.g. 'planner -> researcher, analyst -> writer'), \
MixtureOfAgents, SequentialWorkflow, ConcurrentWorkflow, GroupChat, MultiAgentRouter, HierarchicalSwarm, \
MajorityVoting, CouncilAsAJudge, HeavySwarm, or SpreadsheetSwarm. \
Design each agent with a crisp role, a self-sufficient system prompt, and a worker/boss role label. \
Agents must be non-overlapping in responsibility and jointly sufficient for the task. \
Respond only through the design_swarm function.";

/// Design-then-(optionally)-execute swarm factory.
pub struct AutoSwarmBuilder {
    ctx: SwarmContext,
    name: String,
    model_name: String,
    max_loops: usize,
    /// When true (or `swarm_type != "return-agents"`), the generated swarm runs.
    auto_execute: bool,
    /// `return-agents` mode returns only the generated spec.
    return_agents_only: bool,
    conversation: RwLock<Arc<Conversation>>,
}

impl AutoSwarmBuilder {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        model_name: impl Into<String>,
        max_loops: usize,
        auto_execute: bool,
        return_agents_only: bool,
    ) -> Self {
        Self {
            ctx,
            name: name.into(),
            model_name: model_name.into(),
            max_loops: max_loops.max(1),
            auto_execute,
            return_agents_only,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        }
    }

    /// Generate one validated swarm configuration (`create_agents` /
    /// `build_and_run_swarm`'s spec stage), with the JSON-repair retry inside
    /// [`request_json`].
    pub async fn create_swarm_config(&self, task: &str) -> Result<SwarmRouterConfig> {
        let schema = json!({
            "type": "object",
            "properties": {
                "name": {"type": "string"},
                "description": {"type": "string"},
                "agents": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "agent_name": {"type": "string"},
                            "description": {"type": "string"},
                            "system_prompt": {"type": "string"},
                            "model_name": {"type": "string"},
                            "max_tokens": {"type": "integer"},
                            "temperature": {"type": "number"},
                            "role": {"type": "string", "description": "worker or boss"},
                            "max_loops": {"type": "integer"},
                            "goal": {"type": "string"}
                        },
                        "required": ["agent_name", "system_prompt"]
                    }
                },
                "swarm_type": {
                    "type": "string",
                    "enum": [
                        "agent_rearrange", "mixture_of_agents", "sequential_workflow",
                        "concurrent_workflow", "group_chat", "multi_agent_router",
                        "hierarchical_swarm", "majority_voting", "council_as_a_judge",
                        "heavy_swarm", "llm_council", "debate_with_judge", "round_robin",
                        "planner_worker_swarm", "spreadsheet_swarm"
                    ]
                },
                "rearrange_flow": {"type": "string"},
                "rules": {"type": "string"},
                "task": {"type": "string"}
            },
            "required": ["agents", "swarm_type"]
        });
        let request = LlmRequest::new(
            self.model_name.clone(),
            vec![
                crate::swarms::types::ChatTurn::system(BOSS_SYSTEM_PROMPT),
                crate::swarms::types::ChatTurn::user(format!(
                    "Design the swarm for this task:\n\n{task}\n\nMaximum agents: 8. If you chose AgentRearrange, also provide rearrange_flow."
                )),
            ],
        );
        let value = request_json(self.ctx.llm.as_ref(), &request, "design_swarm", schema).await?;
        let mut config: SwarmRouterConfig = serde_json::from_value(value)
            .map_err(|e| SwarmsError::Parse(format!("invalid swarm spec: {e}")))?;
        config.task = Some(task.to_owned());
        // Deduplicate agent names (create_agents_from_specs dedup).
        let mut seen = std::collections::BTreeSet::new();
        for agent in config.agents.iter_mut() {
            let mut name = agent.agent_name.clone();
            let mut suffix = 2;
            while !seen.insert(name.clone()) {
                name = format!("{}-{suffix}", agent.agent_name);
                suffix += 1;
            }
            agent.agent_name = name;
        }
        Ok(config)
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::AutoSwarmBuilder, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let config = self.create_swarm_config(task).await?;
        let spec_json = serde_json::to_value(&config).unwrap_or(Value::Null);
        conversation.add_system(format!(
            "Designed swarm '{}' with {} agent(s), type {}",
            config.name,
            config.agents.len(),
            config.swarm_type.as_str()
        ));
        if self.return_agents_only || !self.auto_execute {
            return Ok(json!({ "agents": spec_json.get("agents").cloned().unwrap_or(Value::Null) }));
        }
        // Build and run through SwarmRouter.
        let router = crate::swarms::structures::swarm_router::SwarmRouter::from_config(
            self.ctx.clone(),
            &config,
        )?;
        let output = router.run(task).await?;
        Ok(json!({
            "name": config.name,
            "description": config.description,
            "swarm_type": config.swarm_type.as_str(),
            "agents": spec_json.get("agents").cloned().unwrap_or(Value::Null),
            "task": task,
            "output": output,
        }))
    }
}

impl_structure!(AutoSwarmBuilder, SwarmType::AutoSwarmBuilder);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::{LlmResponse, ScriptedLlm};
    use crate::swarms::structures::SwarmStructure as _;

    #[tokio::test]
    async fn generates_spec_without_executing() {
        let llm = Arc::new(ScriptedLlm::new(vec![
            LlmResponse {
                content: String::new(),
                tool_calls: vec![crate::swarms::llm::LlmToolCall {
                    id: "call_1".into(),
                    name: "design_swarm".into(),
                    arguments: json!({
                        "name": "pipeline",
                        "agents": [
                            {"agent_name": "planner", "system_prompt": "plan"},
                            {"agent_name": "planner", "system_prompt": "plan again"},
                            {"agent_name": "worker", "system_prompt": "work"}
                        ],
                        "swarm_type": "sequential_workflow"
                    }),
                }],
                ..Default::default()
            },
        ]));
        let ctx = SwarmContext::new(llm);
        let builder = AutoSwarmBuilder::new(ctx, "auto", "gpt-5.4", 1, false, true);
        let out = builder.run("organize a project").await.unwrap();
        let agents = out["agents"].as_array().unwrap();
        assert_eq!(agents.len(), 3);
        // Duplicate names deduplicated.
        assert_eq!(agents[1]["agent_name"], "planner-2");
        assert!(builder.run("again").await.is_ok());
    }

    #[tokio::test]
    async fn executes_generated_swarm() {
        let llm = Arc::new(ScriptedLlm::new(vec![
            LlmResponse {
                content: String::new(),
                tool_calls: vec![crate::swarms::llm::LlmToolCall {
                    id: "call_1".into(),
                    name: "design_swarm".into(),
                    arguments: json!({
                        "name": "pipeline",
                        "agents": [
                            {"agent_name": "planner", "system_prompt": "plan"}
                        ],
                        "swarm_type": "concurrent_workflow"
                    }),
                }],
                ..Default::default()
            },
        ]));
        let ctx = SwarmContext::new(llm);
        let builder = AutoSwarmBuilder::new(ctx, "auto", "gpt-5.4", 1, true, false);
        let out = builder.run("do the thing").await.unwrap();
        assert_eq!(out["swarm_type"], "concurrent_workflow");
        assert!(out.get("output").is_some());
    }
}
