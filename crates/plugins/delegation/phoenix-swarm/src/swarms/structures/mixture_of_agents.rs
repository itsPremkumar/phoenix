//! `MixtureOfAgents` (`swarms/structs/mixture_of_agents.py` port): layerwise
//! aggregation — all workers run on the task per layer, each layer's synthesis
//! feeds the next, and the aggregator produces the final answer.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::structures::util::run_bounded;
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::Value;
use std::sync::Arc;

/// Default aggregator directive (MOA_PROMPT_MAIN equivalent).
pub const AGGREGATOR_SYSTEM_PROMPT: &str = "You are the final aggregator in a Mixture-of-Agents system. \
You will receive responses from several collaborator agents. Synthesize them into one comprehensive, \
accurate, and self-contained final answer. Prioritize correctness, resolve contradictions explicitly, \
and credit distinctive insights from individual collaborators when they add value.";

/// Layerwise mixture-of-agents.
pub struct MixtureOfAgents {
    ctx: SwarmContext,
    name: String,
    workers: Vec<Arc<SwarmAgent>>,
    aggregator: Arc<SwarmAgent>,
    layers: usize,
    max_loops: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl MixtureOfAgents {
    /// `aggregator_agent` overrides the default aggregator (built from
    /// `aggregator_model_name` otherwise — here from `ctx.default_model`).
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        workers: Vec<Arc<SwarmAgent>>,
        aggregator_agent: Option<Arc<SwarmAgent>>,
        layers: usize,
        max_loops: usize,
        output_type: OutputType,
    ) -> Result<Self> {
        if workers.len() < 2 {
            return Err(SwarmsError::invalid(
                "MixtureOfAgents requires at least 3 worker agents (got fewer than 2)",
            ));
        }
        if layers == 0 {
            return Err(SwarmsError::invalid("layers must be at least 1"));
        }
        let aggregator = aggregator_agent.unwrap_or_else(|| {
            Arc::new(
                SwarmAgent::builder("Aggregator", ctx.llm.clone())
                    .description("Mixture-of-Agents aggregator")
                    .system_prompt(AGGREGATOR_SYSTEM_PROMPT)
                    .output_type(OutputType::Final)
                    .build(),
            )
        });
        Ok(Self {
            ctx,
            name: name.into(),
            workers,
            aggregator,
            layers,
            max_loops: max_loops.max(1),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        })
    }

    /// One layer: all workers run, their outputs joined as the next layer's input.
    pub async fn step(
        &self,
        conversation: &Arc<Conversation>,
        task: &str,
        layer: usize,
    ) -> Result<String> {
        let jobs: Vec<_> = self
            .workers
            .iter()
            .cloned()
            .map(|worker| {
                let conversation = conversation.clone();
                let _task = task.to_owned();
                async move {
                    let answer =
                        worker
                            .run_shared(&conversation, None, None)
                            .await
                            .map_err(|e| SwarmsError::Agent {
                                agent: worker.name.clone(),
                                message: e.to_string(),
                            })?;
                    Ok::<_, SwarmsError>((worker.name.clone(), answer))
                }
            })
            .collect();
        let results = run_bounded(jobs, self.ctx.max_workers).await;
        let mut parts = Vec::new();
        for result in results {
            let (name, answer) = result?;
            conversation.add(
                &format!("{name} (layer {}/{})", layer + 1, self.layers),
                answer.clone(),
                None,
                None,
            );
            parts.push(format!("{name}: {answer}"));
        }
        Ok(parts.join("\n\n"))
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::MixtureOfAgents, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        *self.conversation.write() = conversation.clone();
        let mut final_output = String::new();
        for loop_count in 0..self.max_loops {
            conversation.add_user(if loop_count == 0 {
                task.to_owned()
            } else {
                format!(
                    "Previous loop results:\n{final_output}\n\nOriginal task: {task}\n\nRefine and improve the analysis."
                )
            });
            let mut prev_layer_output = String::new();
            for layer in 0..self.layers {
                let worker_input = if layer == 0 {
                    task.to_owned()
                } else {
                    format!(
                        "Original task: {task}\n\nPrevious layer synthesis:\n{prev_layer_output}"
                    )
                };
                conversation.add_user(worker_input.clone());
                prev_layer_output = self.step(&conversation, &worker_input, layer).await?;
            }
            // Aggregator over the whole conversation.
            let answer = self
                .aggregator
                .run_shared(&conversation, None, None)
                .await
                .map_err(|e| SwarmsError::Agent {
                    agent: self.aggregator.name.clone(),
                    message: e.to_string(),
                })?;
            conversation.add(&self.aggregator.name, answer.clone(), None, None);
            final_output = answer;
        }
        Ok(serde_json::json!({ "final": final_output }))
    }
}

impl_structure!(MixtureOfAgents, SwarmType::MixtureOfAgents);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;
    use crate::swarms::structures::SwarmStructure as _;

    #[tokio::test]
    async fn layers_then_aggregator() {
        let make = |name: &str, text: &str| {
            Arc::new(SwarmAgent::new(
                name,
                Arc::new(ScriptedLlm::from_texts(vec![text])),
            ))
        };
        let aggregator = Arc::new(
            SwarmAgent::builder(
                "Aggregator",
                Arc::new(ScriptedLlm::from_texts(vec!["FINAL-SYNTH"])),
            )
            .build(),
        );
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let swarm = MixtureOfAgents::new(
            ctx,
            "moa",
            vec![make("w1", "one"), make("w2", "two"), make("w3", "three")],
            Some(aggregator),
            2,
            1,
            OutputType::Final,
        )
        .unwrap();
        let out = swarm.run("task").await.unwrap();
        assert_eq!(out, serde_json::json!({"final": "FINAL-SYNTH"}));
        let conv = swarm.conversation();
        let roles: Vec<String> = conv.messages().iter().map(|m| m.role.clone()).collect();
        // task + layer1 input + 3 workers + layer2 input + 3 workers + aggregator
        assert_eq!(roles.len(), 10);
        assert!(roles.contains(&"w1 (layer 1/2)".to_owned()));
        assert!(roles.contains(&"w3 (layer 2/2)".to_owned()));
    }
}
