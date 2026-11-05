//! `ConcurrentWorkflow` (`swarms/structs/concurrent_workflow.py` port): every
//! agent receives the same task simultaneously; each agent's final answer is
//! recorded under its name. Failures are captured per-agent (`on_error="store"`)
//! or re-raised (`on_error="raise"`).

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::structures::util::run_bounded;
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::Value;
use std::sync::Arc;

/// Failure policy for a concurrently failing agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnError {
    /// Record `"{agent} (failed)"` with the error text (Python default).
    Store,
    /// Re-raise immediately.
    Raise,
}

/// Run many agents on one task at the same time.
pub struct ConcurrentWorkflow {
    ctx: SwarmContext,
    name: String,
    agents: Vec<Arc<SwarmAgent>>,
    max_loops: usize,
    output_type: OutputType,
    on_error: OnError,
    conversation: RwLock<Arc<Conversation>>,
}

impl ConcurrentWorkflow {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        agents: Vec<Arc<SwarmAgent>>,
        max_loops: usize,
        output_type: OutputType,
        on_error: OnError,
    ) -> Self {
        Self {
            ctx,
            name: name.into(),
            agents,
            max_loops,
            output_type,
            on_error,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        }
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::ConcurrentWorkflow, &self.name, task)
            .await;
        let result = self.execute(task, run_id.as_ref()).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str, run_id: Option<&String>) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(
            Some(&format!("{}-Conversation", self.name)),
            None,
            None,
            "User",
            8192,
        ));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();

        for loop_count in 0..self.max_loops {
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
                match result {
                    Ok((name, answer)) => {
                        conversation.add(
                            &if loop_count == 0 {
                                name.clone()
                            } else {
                                format!("{name} (loop {loop_count})")
                            },
                            answer,
                            None,
                            None,
                        );
                        if let Some(run_id) = run_id {
                            self.ctx
                                .record_event(
                                    run_id,
                                    "agent_completed",
                                    &name,
                                    serde_json::json!({"loop": loop_count}),
                                )
                                .await;
                        }
                    }
                    Err(e) => match self.on_error {
                        OnError::Raise => {
                            self.ctx
                                .finish_run(&run_id.map(|r| r.to_owned()), Err(&e))
                                .await;
                            return Err(e);
                        }
                        OnError::Store => {
                            conversation.add(
                                "System",
                                format!("An agent failed: {e}"),
                                Some("error"),
                                None,
                            );
                        }
                    },
                }
            }
        }
        Ok(conversation.format(self.output_type))
    }
}

impl_structure!(ConcurrentWorkflow, SwarmType::ConcurrentWorkflow);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;
    use crate::swarms::structures::SwarmStructure as _;

    #[tokio::test]
    async fn all_agents_answer_the_same_task() {
        let make = |name: &str, text: &str| {
            Arc::new(SwarmAgent::new(
                name,
                Arc::new(ScriptedLlm::from_texts(vec![text])),
            ))
        };
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let swarm = ConcurrentWorkflow::new(
            ctx,
            "fan-out",
            vec![make("a", "A!"), make("b", "B!"), make("c", "C!")],
            1,
            OutputType::List,
            OnError::Store,
        );
        let out = swarm.run("question").await.unwrap();
        let items = out.as_array().unwrap();
        assert_eq!(items.len(), 4); // user task + 3 answers
    }

    #[tokio::test]
    async fn failures_stored_by_default() {
        use crate::swarms::error::SwarmsError;
        use crate::swarms::llm::{LlmRequest, LlmResponse, SwarmLlm};
        use async_trait::async_trait;

        #[derive(Debug)]
        struct FailingLlm;
        #[async_trait]
        impl SwarmLlm for FailingLlm {
            async fn complete(&self, _request: &LlmRequest) -> Result<LlmResponse> {
                Err(SwarmsError::llm("model", "boom"))
            }
        }

        let good = Arc::new(SwarmAgent::new(
            "good",
            Arc::new(ScriptedLlm::from_texts(vec!["ok"])),
        ));
        let bad = Arc::new(SwarmAgent::new("bad", Arc::new(FailingLlm)));
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let swarm = ConcurrentWorkflow::new(
            ctx,
            "mixed",
            vec![good, bad],
            1,
            OutputType::List,
            OnError::Store,
        );
        let out = swarm.run("question").await.unwrap();
        let rendered = out.to_string();
        assert!(rendered.contains("ok"));
        assert!(rendered.contains("An agent failed"));
    }
}
