//! `RoundRobinSwarm` (`swarms/structs/round_robin.py` port): deterministic
//! turn-taking — `agents[t % N]` for `t in 0..max_loops * N`; every agent reads
//! the full shared transcript before its turn.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Deterministic round-robin turn-taking.
pub struct RoundRobinSwarm {
    ctx: SwarmContext,
    name: String,
    agents: Vec<Arc<SwarmAgent>>,
    max_loops: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
    index: AtomicU64,
}

impl RoundRobinSwarm {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        agents: Vec<Arc<SwarmAgent>>,
        max_loops: usize,
        output_type: OutputType,
    ) -> Result<Self> {
        if agents.is_empty() {
            return Err(SwarmsError::invalid(
                "RoundRobinSwarm requires at least one agent",
            ));
        }
        if max_loops == 0 {
            return Err(SwarmsError::invalid("max_loops must be at least 1"));
        }
        Ok(Self {
            ctx,
            name: name.into(),
            agents,
            max_loops,
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
            index: AtomicU64::new(0),
        })
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::RoundRobin, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let n = self.agents.len();
        for t in 0..self.max_loops * n {
            let idx = t % n;
            let agent = self.agents[idx].clone();
            let prev = if t == 0 {
                String::from("(you start)")
            } else {
                self.agents[(t + n - 1) % n].name.clone()
            };
            let next = self.agents[(t + 1) % n].name.clone();
            let header = format!(
                "Round-robin turn {}. Previous speaker: {prev}. Next speaker after you: {next}.",
                t + 1
            );
            let answer = agent
                .run_shared(&conversation, None, Some(&header))
                .await
                .map_err(|e| SwarmsError::Agent {
                    agent: agent.name.clone(),
                    message: e.to_string(),
                })?;
            conversation.add(&agent.name, answer, None, None);
            self.index.fetch_add(1, Ordering::Relaxed);
        }
        Ok(conversation.format(self.output_type))
    }

    /// Total turns taken across all runs.
    pub fn turns_taken(&self) -> u64 {
        self.index.load(Ordering::Relaxed)
    }
}

impl_structure!(RoundRobinSwarm, SwarmType::RoundRobin);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;
    use crate::swarms::structures::SwarmStructure as _;

    #[tokio::test]
    async fn deterministic_schedule() {
        let make = |name: &str, text: &str| {
            Arc::new(SwarmAgent::new(
                name,
                Arc::new(ScriptedLlm::from_texts(vec![text])),
            ))
        };
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let swarm = RoundRobinSwarm::new(
            ctx,
            "rr",
            vec![make("a", "A"), make("b", "B")],
            2,
            OutputType::Str,
        )
        .unwrap();
        let out = swarm.run("discuss").await.unwrap();
        // 2 loops * 2 agents = 4 turns: a, b, a, b
        let conv = swarm.conversation();
        let roles: Vec<String> = conv.messages().iter().map(|m| m.role.clone()).collect();
        assert_eq!(roles, vec!["User", "a", "b", "a", "b"]);
        assert_eq!(swarm.turns_taken(), 4);
        assert!(out.as_str().unwrap().contains("B"));
    }
}
