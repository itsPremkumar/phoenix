//! Shared helpers for structures: concurrency, roster rendering, typed-context
//! extraction, and the collaboration prompts.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::Result;
use crate::swarms::types::ChatTurn;
use std::sync::Arc;

/// Multi-agent collaboration preamble injected by structures that opt in
/// (`MULTI_AGENT_COLLAB_PROMPT`).
pub const MULTI_AGENT_COLLAB_PROMPT: &str = "You are working in a multi-agent system. Follow these principles: \
(1) Interpret the task carefully and do only the part assigned to you. \
(2) Build on what other agents have already contributed instead of repeating it. \
(3) Verify claims you rely on from other agents and flag disagreements explicitly. \
(4) Keep your contribution focused and clear so the next agent can build on it.";

/// Secondary collaboration preamble (`MULTI_AGENT_COLLAB_PROMPT_TWO`) used by
/// SwarmRouter's `multi_agent_collab_prompt`.
pub const MULTI_AGENT_COLLAB_PROMPT_TWO: &str = "In this multi-agent collaboration: be concise, stay in your role, \
reference prior contributions by agent name, and when the task is complete produce a definitive, self-contained answer.";

/// Extract an agent's final answer from the shared conversation (`agent_answer`).
pub fn agent_answer(conversation: &Conversation) -> String {
    conversation.last_agent_content().unwrap_or_default()
}

/// Markdown roster of agents (`get_agents_info` / `list_all_agents`).
pub fn roster(agents: &[Arc<SwarmAgent>]) -> String {
    let mut lines = vec!["| Agent Name | Description |".to_owned(), "| --- | --- |".to_owned()];
    for agent in agents {
        let description = if agent.description.is_empty() {
            "specialist worker".to_owned()
        } else {
            agent.description.clone()
        };
        lines.push(format!("| {} | {} |", agent.name, description));
    }
    lines.join("\n")
}

/// Run async jobs with bounded concurrency, preserving input order, capturing
/// per-slot errors (`run_agents_concurrently` semantics without thread pools).
pub async fn run_bounded<T, F>(jobs: Vec<F>, max_workers: usize) -> Vec<Result<T>>
where
    F: std::future::Future<Output = Result<T>>,
{
    use futures_util::StreamExt;
    futures_util::stream::iter(jobs)
        .buffered(max_workers.max(1))
        .collect::<Vec<_>>()
        .await
}

/// Render typed shared context plus the newest user turn for one agent
/// (`split_last_turn`): used by structures that drive agents manually.
pub fn context_turns(conversation: &Conversation, for_agent: &str) -> (Vec<ChatTurn>, String) {
    let turns = conversation.messages_for(for_agent, 0);
    let newest_task = conversation
        .messages()
        .iter()
        .rev()
        .find(|m| m.role == conversation.user_name())
        .map(|m| m.content.clone())
        .unwrap_or_default();
    (turns, newest_task)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;

    #[tokio::test]
    async fn bounded_run_preserves_order() {
        let jobs: Vec<std::pin::Pin<Box<dyn std::future::Future<Output = Result<u32>> + Send>>> =
            (0..5u32)
                .map(|i| {
                    Box::pin(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(
                            10 - i as u64,
                        ))
                        .await;
                        Ok(i)
                    }) as std::pin::Pin<Box<dyn std::future::Future<Output = Result<u32>> + Send>>
                })
                .collect();
        let results = run_bounded(jobs, 8).await;
        let values: Vec<u32> = results.into_iter().map(|r| r.unwrap()).collect();
        assert_eq!(values, vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn roster_renders_markdown() {
        let agent = SwarmAgent::new(
            "alpha",
            Arc::new(ScriptedLlm::from_texts(vec!["x"])),
        );
        let text = roster(&[std::sync::Arc::new(agent)]);
        assert!(text.contains("| alpha |"));
    }
}
