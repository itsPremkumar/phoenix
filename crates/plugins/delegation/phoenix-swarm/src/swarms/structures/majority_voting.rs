//! `MajorityVoting` (`swarms/structs/majority_voting.py` port): all voter agents
//! run concurrently on the task each loop, then a consensus agent synthesizes a
//! ranked recommendation over the responses.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::structures::util::run_bounded;
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::Value;
use std::sync::Arc;

/// Consensus rubric (CONSENSUS_AGENT_PROMPT, condensed but faithful to the
/// five-part structure: per-agent evaluation → comparison → ranking → consensus).
pub const CONSENSUS_AGENT_PROMPT: &str = "You are the consensus agent. You will receive responses from multiple agents \
to the same task. Produce: (1) a brief evaluation of each agent's response, (2) a comparative analysis, \
(3) a ranked list, and (4) the final consensus/recommendation. Be fair and rigorous.";

/// Concurrent voting with consensus synthesis.
pub struct MajorityVoting {
    ctx: SwarmContext,
    name: String,
    agents: Vec<Arc<SwarmAgent>>,
    consensus_agent: Arc<SwarmAgent>,
    max_loops: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl MajorityVoting {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        agents: Vec<Arc<SwarmAgent>>,
        consensus_agent: Option<Arc<SwarmAgent>>,
        max_loops: usize,
        output_type: OutputType,
    ) -> Result<Self> {
        if agents.is_empty() {
            return Err(SwarmsError::invalid(
                "MajorityVoting requires at least one voter agent",
            ));
        }
        let consensus = consensus_agent.unwrap_or_else(|| {
            Arc::new(
                SwarmAgent::builder("Consensus-Agent", ctx.llm.clone())
                    .description("Ranks and synthesizes voter responses")
                    .system_prompt(CONSENSUS_AGENT_PROMPT)
                    .output_type(OutputType::Final)
                    .build(),
            )
        });
        Ok(Self {
            ctx,
            name: name.into(),
            agents,
            consensus_agent: consensus,
            max_loops: max_loops.max(1),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        })
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::MajorityVoting, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        for loop_count in 0..self.max_loops {
            if loop_count > 0 {
                conversation.add_user(format!(
                    "Previous consensus:\n{}\n\nRefine the analysis further.",
                    conversation.last_agent_content().unwrap_or_default()
                ));
            }
            // Voters run concurrently over the shared transcript.
            let jobs: Vec<_> =
                self.agents
                    .iter()
                    .cloned()
                    .map(|agent| {
                        let conversation = conversation.clone();
                        async move {
                            let answer = agent
                                .run_shared(&conversation, None, None)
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
            // Consensus agent runs after the voters.
            let synthesis = self
                .consensus_agent
                .run_shared(&conversation, None, None)
                .await
                .map_err(|e| SwarmsError::Agent {
                    agent: self.consensus_agent.name.clone(),
                    message: e.to_string(),
                })?;
            conversation.add(&self.consensus_agent.name, synthesis, None, None);
        }
        Ok(conversation.format(self.output_type))
    }
}

impl_structure!(MajorityVoting, SwarmType::MajorityVoting);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;
    use crate::swarms::structures::SwarmStructure as _;

    #[tokio::test]
    async fn voters_then_consensus() {
        let make = |name: &str, text: &str| {
            Arc::new(SwarmAgent::new(
                name,
                Arc::new(ScriptedLlm::from_texts(vec![text])),
            ))
        };
        let consensus = Arc::new(
            SwarmAgent::builder(
                "Consensus-Agent",
                Arc::new(ScriptedLlm::from_texts(vec!["CONSENSUS"])),
            )
            .system_prompt(CONSENSUS_AGENT_PROMPT)
            .build(),
        );
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let swarm = MajorityVoting::new(
            ctx,
            "vote",
            vec![
                make("v1", "vote-A"),
                make("v2", "vote-B"),
                make("v3", "vote-A"),
            ],
            Some(consensus),
            1,
            OutputType::Str,
        )
        .unwrap();
        let out = swarm.run("pick the best answer").await.unwrap();
        assert!(out.as_str().unwrap().ends_with("CONSENSUS"));
        let conv = swarm.conversation();
        let roles: Vec<String> = conv.messages().iter().map(|m| m.role.clone()).collect();
        assert_eq!(roles, vec!["User", "v1", "v2", "v3", "Consensus-Agent"]);
    }
}
