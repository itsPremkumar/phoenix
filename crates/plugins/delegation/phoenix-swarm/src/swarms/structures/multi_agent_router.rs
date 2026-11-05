//! `MultiAgentRouter` (`swarms/structs/multi_agent_router.py` port): a boss LLM
//! call decides which specialist(s) handle the task (structured handoffs), then
//! the selected agents run concurrently.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::llm::{request_json, LlmRequest};
use crate::swarms::structures::util::run_bounded;
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::sync::Arc;

/// One handoff decision.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Handoff {
    pub agent_name: String,
    #[serde(default)]
    pub task: String,
    #[serde(default)]
    pub reasoning: String,
}

/// Boss-routed task dispatch to specialists.
pub struct MultiAgentRouter {
    ctx: SwarmContext,
    name: String,
    agents: Vec<Arc<SwarmAgent>>,
    output_type: OutputType,
    skip_null_tasks: bool,
    conversation: RwLock<Arc<Conversation>>,
}

impl MultiAgentRouter {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        agents: Vec<Arc<SwarmAgent>>,
        output_type: OutputType,
        skip_null_tasks: bool,
    ) -> Result<Self> {
        if agents.is_empty() {
            return Err(SwarmsError::invalid("MultiAgentRouter requires agents"));
        }
        Ok(Self {
            ctx,
            name: name.into(),
            agents,
            output_type,
            skip_null_tasks,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        })
    }

    /// Ask the boss model which agents should handle the task.
    pub async fn route_task(&self, task: &str) -> Result<Vec<Handoff>> {
        let schema = json!({
            "type": "object",
            "properties": {
                "handoffs": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "agent_name": {"type": "string"},
                            "task": {"type": "string"},
                            "reasoning": {"type": "string"}
                        },
                        "required": ["agent_name", "task", "reasoning"]
                    }
                }
            },
            "required": ["handoffs"]
        });
        let roster: Vec<String> = self
            .agents
            .iter()
            .map(|a| format!("- {}: {}", a.name, a.description))
            .collect();
        let mut request = LlmRequest::new(self.ctx.default_model.clone(), Vec::new());
        request.messages.push(crate::swarms::types::ChatTurn::system(
            "You are a swarm router boss. Route tasks to the specialized agents best suited by capability. Respond only through the delegate_handoffs function.",
        ));
        request
            .messages
            .push(crate::swarms::types::ChatTurn::user(format!(
                "Available specialists:\n{}\n\nTask: {task}",
                roster.join("\n")
            )));
        let value =
            request_json(self.ctx.llm.as_ref(), &request, "delegate_handoffs", schema).await?;
        let handoffs: Vec<Handoff> = value
            .get("handoffs")
            .and_then(|h| serde_json::from_value(h.clone()).ok())
            .unwrap_or_default();
        if handoffs.is_empty() {
            return Err(SwarmsError::Parse("router produced no handoffs".into()));
        }
        Ok(handoffs)
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::MultiAgentRouter, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let handoffs = self.route_task(task).await?;
        let jobs: Vec<_> = handoffs
            .into_iter()
            .filter(|h| !(self.skip_null_tasks && h.task.trim().is_empty()))
            .map(|handoff| {
                let conversation = conversation.clone();
                let agent = self
                    .agents
                    .iter()
                    .find(|a| a.name == handoff.agent_name)
                    .cloned();
                async move {
                    let agent = agent.ok_or_else(|| {
                        SwarmsError::invalid(format!(
                            "routed to unknown agent '{}'",
                            handoff.agent_name
                        ))
                    })?;
                    let subtask = if handoff.task.trim().is_empty() {
                        task.to_owned()
                    } else {
                        handoff.task.clone()
                    };
                    let answer = agent
                        .run_shared(&conversation, Some(&subtask), None)
                        .await
                        .map_err(|e| SwarmsError::Agent {
                            agent: agent.name.clone(),
                            message: e.to_string(),
                        })?;
                    Ok::<_, SwarmsError>((agent.name.clone(), answer))
                }
            })
            .collect();
        let results = run_bounded(jobs, self.ctx.max_workers).await;
        for result in results {
            let (name, answer) = result?;
            conversation.add(&name, answer, None, None);
        }
        Ok(conversation.format(self.output_type))
    }
}

impl_structure!(MultiAgentRouter, SwarmType::MultiAgentRouter);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::{LlmResponse, ScriptedLlm};
    use crate::swarms::structures::SwarmStructure as _;

    #[tokio::test]
    async fn boss_routes_to_specialists() {
        let llm = Arc::new(ScriptedLlm::new(vec![LlmResponse {
            content: String::new(),
            tool_calls: vec![crate::swarms::llm::LlmToolCall {
                id: "call_1".into(),
                name: "delegate_handoffs".into(),
                arguments: json!({"handoffs": [
                    {"agent_name": "coder", "task": "write the parser", "reasoning": "needs code"},
                    {"agent_name": "writer", "task": "", "reasoning": "no writing needed"}
                ]}),
            }],
            ..Default::default()
        }]));
        let ctx = SwarmContext::new(llm);
        let coder = Arc::new(SwarmAgent::new(
            "coder",
            Arc::new(ScriptedLlm::from_texts(vec!["PARSER-DONE"])),
        ));
        let writer = Arc::new(SwarmAgent::new(
            "writer",
            Arc::new(ScriptedLlm::from_texts(vec!["PROSE"])),
        ));
        let router =
            MultiAgentRouter::new(ctx, "router", vec![coder, writer], OutputType::Str, true)
                .unwrap();
        let out = router.run("build a parser").await.unwrap();
        let rendered = out.as_str().unwrap();
        assert!(rendered.contains("PARSER-DONE"));
        // skip_null_tasks drops the writer handoff (empty task).
        assert!(!rendered.contains("PROSE"));
    }
}
