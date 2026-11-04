//! `GroupChat` (`swarms/structs/groupchat.py` port): bid-based speaker selection.
//! Each turn, all agents are concurrently asked (via a forced `respond` tool call)
//! how much they want to speak (score 0-1) and what they would say; the highest
//! adjusted bid above `threshold` wins and posts its message. A lull (no bid over
//! the threshold) ends the chat early.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::llm::{extract_json, LlmRequest};
use crate::swarms::structures::util::run_bounded;
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::Value;
use std::sync::Arc;

/// Decide prompt core (GROUPCHAT_DECIDE_PROMPT, condensed).
const DECIDE_PROMPT: &str = "You are {agent_name}, one participant in a groupchat with: {other_agents}.\n\n\
Decide whether the latest message warrants a response from you. You are not required to speak every turn. \
Prefer contributions that improve accuracy or move the discussion toward a decision.\n\n\
Latest message:\n{message}\n\nRespond with a JSON object: {{\"score\": <0.0-1.0>, \"message\": \"<what you would say, empty string to stay silent>\"}}";

/// Bid-based dynamic group chat.
pub struct GroupChat {
    ctx: SwarmContext,
    name: String,
    agents: Vec<Arc<SwarmAgent>>,
    max_loops: usize,
    threshold: f64,
    recency_penalty: f64,
    recency_window: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

/// One agent's bid.
#[derive(Debug, Clone)]
pub struct Bid {
    pub agent_name: String,
    pub score: f64,
    pub message: String,
}

impl GroupChat {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        agents: Vec<Arc<SwarmAgent>>,
        max_loops: usize,
        threshold: f64,
        recency_penalty: f64,
        recency_window: usize,
        output_type: OutputType,
    ) -> Result<Self> {
        if agents.len() < 2 {
            return Err(SwarmsError::invalid("GroupChat requires at least 2 agents"));
        }
        Ok(Self {
            ctx,
            name: name.into(),
            agents,
            max_loops: max_loops.max(2),
            threshold,
            recency_penalty,
            recency_window: recency_window.max(1),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        })
    }

    /// Ask every agent for a bid concurrently; returns bids in agent order.
    pub async fn collect_bids(
        &self,
        conversation: &Arc<Conversation>,
        _recent_speakers: &[String],
    ) -> Vec<Bid> {
        let latest = conversation
            .messages()
            .last()
            .map(|m| format!("{}: {}", m.role, m.content))
            .unwrap_or_default();
        let names: Vec<String> = self.agents.iter().map(|a| a.name.clone()).collect();
        let jobs: Vec<_> = self
            .agents
            .iter()
            .cloned()
            .map(|agent| {
                let conversation = conversation.clone();
                let latest = latest.clone();
                let others = names
                    .iter()
                    .filter(|n| *n != &agent.name)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                let prompt = DECIDE_PROMPT
                    .replace("{agent_name}", &agent.name)
                    .replace("{other_agents}", &others)
                    .replace("{message}", &latest);
                async move {
                    let request = LlmRequest::new(
                        agent.model_name.clone(),
                        {
                            let mut turns = conversation.messages_for(&agent.name, 0);
                            turns.push(crate::swarms::types::ChatTurn::user(prompt));
                            turns
                        },
                    )
                    .with_temperature(0.0);
                    let response = agent
                        .conversation_request(&request)
                        .await
                        .map_err(|e| SwarmsError::Agent {
                            agent: agent.name.clone(),
                            message: e.to_string(),
                        })?;
                    let (score, message) = parse_bid(&response.content);
                    Ok::<_, SwarmsError>(Bid {
                        agent_name: agent.name.clone(),
                        score: score.clamp(0.0, 1.0),
                        message,
                    })
                }
            })
            .collect();
        let results = run_bounded(jobs, self.ctx.max_workers).await;
        results
            .into_iter()
            .filter_map(|r| r.ok())
            .collect()
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::GroupChat, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let mut recent: Vec<String> = Vec::new();
        for turn in 0..self.max_loops {
            let bids = self.collect_bids(&conversation, &recent).await;
            // Adjust for recency and pick the best bid above the threshold.
            let mut best: Option<&Bid> = None;
            for bid in &bids {
                let adjusted = if recent
                    .iter()
                    .rev()
                    .take(self.recency_window)
                    .any(|s| s == &bid.agent_name)
                {
                    bid.score - self.recency_penalty
                } else {
                    bid.score
                };
                if adjusted < self.threshold {
                    continue;
                }
                if best.map(|b| adjusted > b.score).unwrap_or(true) {
                    best = Some(bid);
                }
            }
            let Some(winner) = best else {
                if turn == 0 {
                    tracing::warn!("groupchat lull on first turn: every agent stayed silent");
                }
                break;
            };
            let speaker = self
                .agents
                .iter()
                .find(|a| a.name == winner.agent_name)
                .ok_or_else(|| SwarmsError::invalid("bid from unknown agent"))?;
            let answer = if winner.message.trim().is_empty() {
                // The agent bid high without drafting text; run a full turn.
                speaker
                    .run_shared(&conversation, None, None)
                    .await
                    .map_err(|e| SwarmsError::Agent {
                        agent: speaker.name.clone(),
                        message: e.to_string(),
                    })?
            } else {
                winner.message.clone()
            };
            conversation.add(&winner.agent_name, answer, None, None);
            recent.push(winner.agent_name.clone());
            if recent.len() > 16 {
                recent.remove(0);
            }
        }
        Ok(conversation.format(self.output_type))
    }
}

/// Parse a bid from model content (`{"score": x, "message": "..."}`).
fn parse_bid(content: &str) -> (f64, String) {
    let Ok(value) = extract_json(content) else {
        return (0.0, String::new());
    };
    let score = value.get("score").and_then(|s| s.as_f64()).unwrap_or(0.0);
    let message = value
        .get("message")
        .and_then(|m| m.as_str())
        .unwrap_or_default()
        .to_owned();
    (score, message)
}

impl_structure!(GroupChat, SwarmType::GroupChat);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::structures::SwarmStructure as _;
    use crate::swarms::llm::{LlmResponse, ScriptedLlm};

    #[tokio::test]
    async fn highest_bid_speaks_and_lull_ends() {
        // a bids 0.9 with a message; b bids 0.1 (silent); then both silent → lull.
        let a = Arc::new(
            SwarmAgent::builder("a", Arc::new(ScriptedLlm::new(vec![
                LlmResponse::text("{\"score\": 0.9, \"message\": \"I propose X\"}"),
                LlmResponse::text("{\"score\": 0.0, \"message\": \"\"}"),
            ])))
            .build(),
        );
        let b = Arc::new(
            SwarmAgent::builder("b", Arc::new(ScriptedLlm::from_texts(vec![
                "{\"score\": 0.1, \"message\": \"\"}",
            ])))
            .build(),
        );
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let chat = GroupChat::new(ctx, "chat", vec![a, b], 5, 0.5, 0.3, 1, OutputType::Str).unwrap();
        let out = chat.run("let's decide something").await.unwrap();
        let rendered = out.as_str().unwrap();
        assert!(rendered.contains("I propose X"));
        let conv = chat.conversation();
        let roles: Vec<String> = conv.messages().iter().map(|m| m.role.clone()).collect();
        assert_eq!(roles, vec!["User", "a"]);
    }
}
