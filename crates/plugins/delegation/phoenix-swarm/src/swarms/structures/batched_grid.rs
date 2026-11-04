//! `BatchedGridWorkflow` (`swarms/structs/batched_grid_workflow.py` port):
//! grid execution — `agent[i]` handles `task[i]`, all concurrently, repeated
//! for `max_loops` rounds.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::structures::util::run_bounded;
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::sync::Arc;

/// Grid pairing of agents to tasks.
pub struct BatchedGridWorkflow {
    ctx: SwarmContext,
    name: String,
    agents: Vec<Arc<SwarmAgent>>,
    max_loops: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl BatchedGridWorkflow {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        agents: Vec<Arc<SwarmAgent>>,
        max_loops: usize,
        output_type: OutputType,
    ) -> Result<Self> {
        if agents.is_empty() {
            return Err(SwarmsError::invalid("BatchedGridWorkflow requires at least one agent"));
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
        })
    }

    /// One grid pass: `agent[i]` runs `task[i]`; returns answers in task order.
    pub async fn step(&self, tasks: &[String]) -> Result<Vec<Result<String>>> {
        if tasks.len() > self.agents.len() {
            return Err(SwarmsError::invalid(format!(
                "{} tasks but only {} agents",
                tasks.len(),
                self.agents.len()
            )));
        }
        let conversation = self.conversation.read().clone();
        let jobs: Vec<_> = tasks
            .iter()
            .cloned()
            .zip(self.agents.iter().cloned())
            .map(|(task, agent)| {
                let conversation = conversation.clone();
                async move {
                    agent.run_shared(&conversation, Some(&task), None).await
                }
            })
            .collect();
        let results = run_bounded(jobs, self.ctx.max_workers).await;
        for (task, result) in tasks.iter().zip(results.iter()) {
            if let Ok(answer) = result {
                conversation.add_user(task.clone());
                conversation.add("Grid", answer.clone(), None, None);
            }
        }
        Ok(results)
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::BatchedGridWorkflow, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    /// The string form splits the task on newlines into the per-agent grid.
    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let tasks: Vec<String> = task
            .lines()
            .map(|l| l.trim().to_owned())
            .filter(|l| !l.is_empty())
            .collect();
        if tasks.is_empty() {
            return Err(SwarmsError::invalid(
                "BatchedGridWorkflow expects newline-separated tasks",
            ));
        }
        let mut rounds: Vec<Value> = Vec::new();
        for _loop_count in 0..self.max_loops {
            let results = self.step(&tasks).await?;
            let round: Vec<Value> = results
                .into_iter()
                .enumerate()
                .map(|(idx, result)| match result {
                    Ok(answer) => json!({
                        "agent": self.agents[idx.min(self.agents.len() - 1)].name,
                        "task": tasks[idx],
                        "answer": answer,
                    }),
                    Err(e) => json!({
                        "agent": self.agents[idx.min(self.agents.len() - 1)].name,
                        "task": tasks[idx],
                        "error": e.to_string(),
                    }),
                })
                .collect();
            rounds.push(Value::Array(round));
        }
        Ok(Value::Array(rounds))
    }
}

impl_structure!(BatchedGridWorkflow, SwarmType::BatchedGridWorkflow);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::structures::SwarmStructure as _;
    use crate::swarms::llm::ScriptedLlm;

    #[tokio::test]
    async fn grid_pairs_agents_with_tasks() {
        let make = |name: &str| {
            let answer = format!("{name}-answer");
            Arc::new(SwarmAgent::new(name, Arc::new(ScriptedLlm::from_texts(vec![answer.as_str()]))))
        };
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let swarm = BatchedGridWorkflow::new(
            ctx,
            "grid",
            vec![make("a"), make("b")],
            1,
            OutputType::List,
        )
        .unwrap();
        let out = swarm.run("task one\ntask two").await.unwrap();
        let rounds = out.as_array().unwrap();
        assert_eq!(rounds.len(), 1);
        let cells = rounds[0].as_array().unwrap();
        assert_eq!(cells[0]["agent"], "a");
        assert_eq!(cells[0]["answer"], "a-answer");
        assert_eq!(cells[1]["answer"], "b-answer");
    }
}
