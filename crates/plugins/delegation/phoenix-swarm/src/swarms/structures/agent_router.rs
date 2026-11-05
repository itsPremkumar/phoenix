//! `AgentRouter` (`swarms/structs/agent_router.py` port): similarity-based agent
//! selection. The Python class embeds the task and each agent's profile and runs
//! the best agent by cosine similarity; this port scores keyword overlap first
//! and upgrades to embedding cosine similarity when an embedding backend is wired.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::Value;
use std::sync::Arc;

/// Embedding function contract for similarity routing.
pub type EmbedFn = Arc<dyn Fn(&str) -> Vec<f32> + Send + Sync>;

/// Routes each task to the most similar agent.
pub struct AgentRouter {
    ctx: SwarmContext,
    name: String,
    agents: Vec<Arc<SwarmAgent>>,
    n_agents: usize,
    embedding_model: String,
    embeddings: Option<EmbedFn>,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl AgentRouter {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        agents: Vec<Arc<SwarmAgent>>,
        n_agents: usize,
        embedding_model: impl Into<String>,
        embeddings: Option<EmbedFn>,
        output_type: OutputType,
    ) -> Result<Self> {
        if agents.is_empty() {
            return Err(SwarmsError::invalid("AgentRouter requires agents"));
        }
        Ok(Self {
            ctx,
            name: name.into(),
            agents,
            n_agents: n_agents.max(1),
            embedding_model: embedding_model.into(),
            embeddings,
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        })
    }

    /// Pick the best agent for the task (embedding cosine when available,
    /// keyword overlap otherwise).
    pub fn find_best_agent(&self, task: &str) -> Arc<SwarmAgent> {
        let task_terms: Vec<String> = tokenize(task);
        let mut best: Option<(f64, &Arc<SwarmAgent>)> = None;
        for agent in &self.agents {
            let profile = format!("{} {}", agent.name, agent.description);
            let score = if let Some(embeddings) = &self.embeddings {
                let a = embeddings(task);
                let b = embeddings(&profile);
                cosine(&a, &b) as f64
            } else {
                let profile_terms: Vec<String> = tokenize(&profile);
                let hits = task_terms
                    .iter()
                    .filter(|t| profile_terms.iter().any(|p| p.contains(t.as_str())))
                    .count();
                hits as f64 / task_terms.len().max(1) as f64
            };
            if best.map(|(s, _)| score > s).unwrap_or(true) {
                best = Some((score, agent));
            }
        }
        best.map(|(_, agent)| agent.clone())
            .unwrap_or_else(|| self.agents[0].clone())
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::AgentRouter, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let mut answers = Vec::new();
        for _ in 0..self.n_agents {
            let agent = self.find_best_agent(task);
            let answer = agent
                .run_shared(&conversation, None, None)
                .await
                .map_err(|e| SwarmsError::Agent {
                    agent: agent.name.clone(),
                    message: e.to_string(),
                })?;
            conversation.add(&agent.name, answer.clone(), None, None);
            answers.push(answer);
        }
        Ok(match self.output_type {
            OutputType::Final => answers
                .pop()
                .map(Value::String)
                .unwrap_or(Value::String(String::new())),
            _ => conversation.format(self.output_type),
        })
    }

    pub fn embedding_model(&self) -> &str {
        &self.embedding_model
    }
}

fn tokenize(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| c.is_whitespace() || c == ',' || c == '.')
        .filter(|t| t.len() > 2)
        .map(str::to_owned)
        .collect()
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let norm_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm_a == 0.0 || norm_b == 0.0 {
        0.0
    } else {
        dot / (norm_a * norm_b)
    }
}

impl_structure!(AgentRouter, SwarmType::AgentRouter);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;
    use crate::swarms::structures::SwarmStructure as _;

    #[tokio::test]
    async fn keyword_routing_picks_matching_agent() {
        let make = |name: &str, desc: &str, text: &str| {
            Arc::new(
                SwarmAgent::builder(name, Arc::new(ScriptedLlm::from_texts(vec![text])))
                    .description(desc)
                    .build(),
            )
        };
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let router = AgentRouter::new(
            ctx,
            "agent-router",
            vec![
                make("math-guy", "solves equations and algebra problems", "MATH"),
                make("code-guy", "writes and debugs source code", "CODE"),
            ],
            1,
            "text-embedding-ada-002",
            None,
            OutputType::Final,
        )
        .unwrap();
        let best = router.find_best_agent("fix this failing unit test in my code");
        assert_eq!(best.name, "code-guy");
        let out = router.run("debug my code").await.unwrap();
        assert_eq!(out, Value::String("CODE".into()));
    }
}
