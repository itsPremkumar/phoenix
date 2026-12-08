use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::Result;
use crate::swarms::llm::{request_json, LlmRequest};
use crate::swarms::structures::agent_rearrange::AgentRearrange;
use crate::swarms::structures::util::MULTI_AGENT_COLLAB_PROMPT_TWO;
use crate::swarms::structures::SwarmStructure;
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::sync::Arc;

pub struct SequentialWorkflow {
    ctx: SwarmContext,
    name: String,
    agents: Vec<Arc<SwarmAgent>>,
    max_loops: usize,
    output_type: OutputType,
    team_awareness: bool,
    drift_detection: bool,
    drift_threshold: f64,
    drift_max_retries: usize,
    conversation: RwLock<Arc<Conversation>>,
}

#[derive(Default)]
pub struct SequentialWorkflowOptions {
    pub name: String,
    pub agents: Vec<Arc<SwarmAgent>>,
    pub max_loops: usize,
    pub output_type: OutputType,
    pub team_awareness: bool,
    pub drift_detection: bool,
    pub drift_threshold: f64,
    pub drift_max_retries: usize,
}

impl SequentialWorkflow {
    pub fn new(ctx: SwarmContext, options: SequentialWorkflowOptions) -> Self {
        let SequentialWorkflowOptions {
            name,
            agents,
            max_loops,
            output_type,
            team_awareness,
            drift_detection,
            drift_threshold,
            drift_max_retries,
        } = options;
        Self {
            ctx,
            name,
            agents,
            max_loops,
            output_type,
            team_awareness,
            drift_detection,
            drift_threshold,
            drift_max_retries,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        }
    }

    pub fn sequential_flow(&self) -> String {
        self.agents
            .iter()
            .map(|a| a.name.clone())
            .collect::<Vec<_>>()
            .join(" -> ")
    }

    fn internal_swarm(&self) -> Result<AgentRearrange> {
        let flow = self.sequential_flow();
        let collab = if self.output_type == OutputType::Dict {
            Some(MULTI_AGENT_COLLAB_PROMPT_TWO.to_owned())
        } else {
            Some(MULTI_AGENT_COLLAB_PROMPT_TWO.to_owned())
        };
        AgentRearrange::new(
            self.ctx.clone(),
            self.name.clone(),
            self.agents.clone(),
            &flow,
            self.max_loops,
            self.output_type,
            self.team_awareness,
            Some(collab.unwrap_or_default()),
        )
    }

    async fn score_drift(&self, task: &str, result: &str) -> Option<f64> {
        let schema = json!({
            "type": "object",
            "properties": {
                "score": {"type": "number", "description": "Drift score between 0.0 and 1.0"}
            },
            "required": ["score"]
        });
        let request = LlmRequest::new(
            self.ctx.default_model.clone(),
            vec![
                crate::swarms::types::ChatTurn::system(
                    "You are a drift-detection judge. Evaluate how well the final output fulfills the original task and call score_drift.",
                ),
                crate::swarms::types::ChatTurn::user(format!(
                    "Original task: {task}\n\nFinal output: {result}"
                )),
            ],
        );
        let value = request_json(self.ctx.llm.as_ref(), &request, "score_drift", schema)
            .await
            .ok()?;
        value.get("score").and_then(|s| s.as_f64())
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        crate::swarms::structures::run_impl_body!(self, task, SwarmType::SequentialWorkflow)
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let swarm = self.internal_swarm()?;
        let mut output = swarm.run(task).await?;
        if self.drift_detection {
            let mut attempts = 0;
            while attempts < self.drift_max_retries {
                let final_text = output
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| output.to_string());
                let Some(score) = self.score_drift(task, &final_text).await else {
                    break;
                };
                if score >= self.drift_threshold {
                    break;
                }
                tracing::warn!(swarm = %self.name, score, threshold = self.drift_threshold, "drift detected; rerunning pipeline");
                output = swarm.run(task).await?;
                attempts += 1;
            }
        }
        *self.conversation.write() = swarm.conversation();
        Ok(output)
    }
}

impl_structure!(SequentialWorkflow, SwarmType::SequentialWorkflow);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;

    #[tokio::test]
    async fn chains_agents_in_order() {
        let make = |name: &str, text: &str| {
            Arc::new(SwarmAgent::new(
                name,
                Arc::new(ScriptedLlm::from_texts(vec![text])),
            ))
        };
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec!["0.9"])));
        let swarm = SequentialWorkflow::new(
            ctx,
            SequentialWorkflowOptions {
                name: "seq".into(),
                agents: vec![make("a", "A"), make("b", "B"), make("c", "C")],
                max_loops: 1,
                output_type: OutputType::Final,
                team_awareness: false,
                drift_detection: false,
                drift_threshold: 0.75,
                drift_max_retries: 3,
            },
        );
        assert_eq!(swarm.sequential_flow(), "a -> b -> c");
        let out = swarm.run("do it").await.unwrap();
        assert_eq!(out, Value::String("C".into()));
    }
}
