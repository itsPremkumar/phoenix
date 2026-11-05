//! `AgentRearrange` — the flow-DSL orchestrator (`swarms/structs/agent_rearrange.py` port).
//!
//! A flow string like `"researcher -> analyst, critic -> writer"` declares steps
//! separated by `->` with parallel agents inside a step separated by `,`.
//! Execution: for each loop, steps run in order; parallel steps run concurrently;
//! every agent reads the shared conversation as typed turns and contributes only
//! its final answer.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::structures::util::{run_bounded, MULTI_AGENT_COLLAB_PROMPT};
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::sync::Arc;

/// Parse a flow string into ordered steps of parallel agent groups.
/// `"a -> b, c -> d"` becomes `[["a"], ["b", "c"], ["d"]]`.
pub fn parse_flow(flow: &str) -> Result<Vec<Vec<String>>> {
    let steps: Vec<Vec<String>> = flow
        .split("->")
        .map(|step| {
            step.split(',')
                .map(|name| name.trim().to_owned())
                .filter(|name| !name.is_empty())
                .collect::<Vec<_>>()
        })
        .collect();
    if steps.is_empty() || steps.iter().any(|s| s.is_empty()) {
        return Err(SwarmsError::invalid(format!(
            "invalid flow '{flow}': steps must name at least one agent"
        )));
    }
    Ok(steps)
}

/// An agent-flow orchestrator.
pub struct AgentRearrange {
    ctx: SwarmContext,
    name: String,
    agents: Vec<Arc<SwarmAgent>>,
    flow: String,
    steps: Vec<Vec<String>>,
    max_loops: usize,
    output_type: OutputType,
    team_awareness: bool,
    collab_prompt: Option<String>,
    conversation: RwLock<Arc<Conversation>>,
}

impl AgentRearrange {
    /// Build a rearrange swarm; validates that the flow references known agents.
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        agents: Vec<Arc<SwarmAgent>>,
        flow: &str,
        max_loops: usize,
        output_type: OutputType,
        team_awareness: bool,
        collab_prompt: Option<String>,
    ) -> Result<Self> {
        let steps = parse_flow(flow)?;
        let known: Vec<&str> = agents.iter().map(|a| a.name.as_str()).collect();
        for step in &steps {
            for agent_name in step {
                if !known.contains(&agent_name.as_str()) {
                    return Err(SwarmsError::invalid(format!(
                        "flow references unknown agent '{agent_name}' (known: {known:?})"
                    )));
                }
            }
        }
        if max_loops == 0 {
            return Err(SwarmsError::invalid("max_loops must be at least 1"));
        }
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        Ok(Self {
            ctx,
            name: name.into(),
            agents,
            flow: flow.to_owned(),
            steps,
            max_loops,
            output_type,
            team_awareness,
            collab_prompt,
            conversation: RwLock::new(conversation),
        })
    }

    pub fn flow(&self) -> &str {
        &self.flow
    }

    pub fn steps(&self) -> &[Vec<String>] {
        &self.steps
    }

    /// Human-readable execution plan without invoking any LLM (`explain`).
    pub fn explain(&self) -> String {
        let mut lines = vec![format!("Flow: {}", self.flow)];
        for (idx, step) in self.steps.iter().enumerate() {
            let mode = if step.len() > 1 {
                "parallel"
            } else {
                "sequential"
            };
            lines.push(format!("Step {}: [{}] ({mode})", idx + 1, step.join(", ")));
        }
        lines.join("\n")
    }

    fn find_agent(&self, agent_name: &str) -> Option<Arc<SwarmAgent>> {
        self.agents.iter().find(|a| a.name == agent_name).cloned()
    }

    fn team_awareness_preamble(&self, agent_name: &str) -> Option<String> {
        if !self.team_awareness {
            return None;
        }
        let mut lines = vec![format!("Workflow structure: {}", self.flow)];
        for (idx, step) in self.steps.iter().enumerate() {
            let follows = if idx == 0 {
                "start".to_owned()
            } else {
                self.steps[idx - 1].join(", ")
            };
            let leads_to = if idx + 1 == self.steps.len() {
                "end".to_owned()
            } else {
                self.steps[idx + 1].join(", ")
            };
            lines.push(format!(
                "Step {}: {} (follows: {follows}) (leads to: {leads_to})",
                idx + 1,
                step.join(", ")
            ));
        }
        lines.push(format!("You are '{agent_name}'."));
        Some(lines.join("\n"))
    }

    /// Run one step (sequential or parallel) and record answers in `conversation`.
    async fn run_step(
        &self,
        conversation: &Arc<Conversation>,
        step: &[String],
        run_id: Option<&String>,
    ) -> Result<()> {
        let preamble = self
            .collab_prompt
            .clone()
            .unwrap_or_else(|| MULTI_AGENT_COLLAB_PROMPT.to_owned());
        if step.len() == 1 {
            let agent_name = &step[0];
            let agent = self
                .find_agent(agent_name)
                .ok_or_else(|| SwarmsError::invalid(format!("unknown agent '{agent_name}'")))?;
            let answer = agent
                .run_shared(conversation, None, Some(&preamble))
                .await
                .map_err(|e| SwarmsError::Agent {
                    agent: agent_name.clone(),
                    message: e.to_string(),
                })?;
            conversation.add(agent_name, answer, None, None);
            if let Some(run_id) = run_id {
                self.ctx
                    .record_event(
                        run_id,
                        "agent_completed",
                        agent_name,
                        json!({"step": agent_name}),
                    )
                    .await;
            }
            return Ok(());
        }
        let jobs: Vec<_> = step
            .iter()
            .map(|agent_name| {
                let agent = self.find_agent(agent_name);
                let conversation = conversation.clone();
                let preamble = preamble.clone();
                let agent_name = agent_name.clone();
                async move {
                    let agent = agent.ok_or_else(|| {
                        SwarmsError::invalid(format!("unknown agent '{agent_name}'"))
                    })?;
                    let answer = agent
                        .run_shared(&conversation, None, Some(&preamble))
                        .await
                        .map_err(|e| SwarmsError::Agent {
                            agent: agent_name.clone(),
                            message: e.to_string(),
                        })?;
                    Ok::<_, SwarmsError>((agent_name, answer))
                }
            })
            .collect();
        let results = run_bounded(jobs, self.ctx.max_workers).await;
        for result in results {
            let (agent_name, answer) = result?;
            conversation.add(&agent_name, answer, None, None);
            if let Some(run_id) = run_id {
                self.ctx
                    .record_event(
                        run_id,
                        "agent_completed",
                        &agent_name,
                        json!({"step": agent_name, "parallel": true}),
                    )
                    .await;
            }
        }
        Ok(())
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::AgentRearrange, &self.name, task)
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
        if self.team_awareness {
            conversation.add_system(format!("Team workflow: {}", self.flow));
        }
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();

        for _loop_count in 0..self.max_loops {
            for step in &self.steps {
                self.run_step(&conversation, step, run_id).await?;
            }
        }
        self.ctx
            .record_event(
                run_id.unwrap_or(&String::new()),
                "flow_completed",
                &self.name,
                json!({"loops": self.max_loops, "steps": self.steps.len()}),
            )
            .await;
        Ok(conversation.format(self.output_type))
    }
}

impl_structure!(AgentRearrange, SwarmType::AgentRearrange);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;
    use crate::swarms::structures::SwarmStructure as _;

    fn agent(name: &str, answer: &str) -> Arc<SwarmAgent> {
        Arc::new(SwarmAgent::new(
            name,
            Arc::new(ScriptedLlm::from_texts(vec![answer])),
        ))
    }

    #[test]
    fn flow_parsing() {
        let steps = parse_flow("researcher -> analyst, critic -> writer").unwrap();
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0], vec!["researcher"]);
        assert_eq!(steps[1], vec!["analyst", "critic"]);
        assert_eq!(steps[2], vec!["writer"]);
        assert!(parse_flow("a -> ").is_err());
        assert!(parse_flow("").is_err());
    }

    #[tokio::test]
    async fn sequential_flow_runs_in_order() {
        let llm = Arc::new(ScriptedLlm::from_texts(vec![]));
        let ctx = SwarmContext::new(llm);
        let swarm = AgentRearrange::new(
            ctx,
            "pipeline",
            vec![agent("a", "A-out"), agent("b", "B-out")],
            "a -> b",
            1,
            OutputType::Str,
            false,
            None,
        )
        .unwrap();
        assert_eq!(
            swarm.explain(),
            "Flow: a -> b\nStep 1: [a] (sequential)\nStep 2: [b] (sequential)"
        );
        let out = swarm.run("build a thing").await.unwrap();
        assert!(out.as_str().unwrap().contains("B-out"));
        let conv = swarm.conversation();
        let roles: Vec<String> = conv.messages().iter().map(|m| m.role.clone()).collect();
        assert_eq!(roles, vec!["User", "a", "b"]);
    }

    #[tokio::test]
    async fn parallel_step_runs_both_agents() {
        let llm = Arc::new(ScriptedLlm::from_texts(vec![]));
        let ctx = SwarmContext::new(llm);
        let swarm = AgentRearrange::new(
            ctx,
            "parallel-swarm",
            vec![agent("x", "X-out"), agent("y", "Y-out")],
            "x, y",
            1,
            OutputType::List,
            false,
            None,
        )
        .unwrap();
        let out = swarm.run("analyze").await.unwrap();
        let items = out.as_array().unwrap();
        let names: Vec<&str> = items
            .iter()
            .filter_map(|m| m.get("role").and_then(|r| r.as_str()))
            .collect();
        assert!(names.contains(&"x") && names.contains(&"y"));
    }

    #[tokio::test]
    async fn unknown_agent_rejected() {
        let llm = Arc::new(ScriptedLlm::from_texts(vec![]));
        let ctx = SwarmContext::new(llm);
        let result = AgentRearrange::new(
            ctx,
            "bad",
            vec![agent("a", "out")],
            "a -> ghost",
            1,
            OutputType::Str,
            false,
            None,
        );
        assert!(result.is_err());
    }
}
