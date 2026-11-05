//! `GraphWorkflow` (`swarms/structs/graph_workflow.py` port, core semantics):
//! typed nodes (agents) wired by directed edges; compilation validates DAG-ness
//! and precomputes topological layers; execution runs each layer concurrently,
//! every node receiving its predecessors' outputs as typed context, with
//! multi-loop refinement seeding entry points from the previous iteration.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::structures::util::run_bounded;
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const PREDECESSOR_INSTRUCTION: &str = "Instructions: Please carefully review the work done by your predecessor agents above. \
Acknowledge their contributions, verify their findings, and build upon their work. If you agree with their analysis, \
say so and expand on it. If you disagree or find gaps, explain why and provide corrections or improvements. \
Your goal is to collaborate and create a comprehensive response that builds on all previous work.";

const ITERATION_INSTRUCTION: &str =
    "Instructions: This is iteration {n} of the workflow. Review the outputs from the \
previous iteration above. Refine, correct, or expand the analysis where needed.";

/// A workflow node wrapping one agent.
#[derive(Clone)]
pub struct GraphNode {
    pub id: String,
    pub agent: Arc<SwarmAgent>,
}

/// DAG workflow over agents.
pub struct GraphWorkflow {
    ctx: SwarmContext,
    name: String,
    nodes: Vec<GraphNode>,
    edges: BTreeMap<String, BTreeSet<String>>,
    max_loops: usize,
    max_parallel_nodes: Option<usize>,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
    compiled: RwLock<Option<Vec<Vec<String>>>>,
}

impl GraphWorkflow {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        max_loops: usize,
        max_parallel_nodes: Option<usize>,
        output_type: OutputType,
    ) -> Self {
        Self {
            ctx,
            name: name.into(),
            nodes: Vec::new(),
            edges: BTreeMap::new(),
            max_loops: max_loops.max(1),
            max_parallel_nodes,
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
            compiled: RwLock::new(None),
        }
    }

    /// Add an agent node (deduplicated by agent name).
    pub fn add_node(&mut self, agent: Arc<SwarmAgent>) -> &mut Self {
        if !self.nodes.iter().any(|n| n.agent.name == agent.name) {
            self.nodes.push(GraphNode {
                id: agent.name.clone(),
                agent,
            });
        }
        self
    }

    /// Add a directed edge source → target.
    pub fn add_edge(&mut self, source: &str, target: &str) -> Result<&mut Self> {
        if !self.nodes.iter().any(|n| n.id == source) {
            return Err(SwarmsError::invalid(format!("unknown node '{source}'")));
        }
        if !self.nodes.iter().any(|n| n.id == target) {
            return Err(SwarmsError::invalid(format!("unknown node '{target}'")));
        }
        self.edges
            .entry(source.to_owned())
            .or_default()
            .insert(target.to_owned());
        Ok(self)
    }

    /// Convenience: a full mesh between two layers (`add_parallel_chain`).
    pub fn add_parallel_chain(&mut self, sources: &[&str], targets: &[&str]) -> Result<&mut Self> {
        for source in sources {
            for target in targets {
                self.add_edge(source, target)?;
            }
        }
        Ok(self)
    }

    pub fn node_ids(&self) -> Vec<String> {
        self.nodes.iter().map(|n| n.id.clone()).collect()
    }

    fn node(&self, id: &str) -> Option<&GraphNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Validate DAG-ness and compute topological layers (Kahn), cached in
    /// `compiled` (`compile()`).
    pub fn compile(&self) -> Result<Vec<Vec<String>>> {
        if let Some(layers) = self.compiled.read().as_ref() {
            return Ok(layers.clone());
        }
        let mut indegree: BTreeMap<&str, usize> =
            self.nodes.iter().map(|n| (n.id.as_str(), 0usize)).collect();
        for targets in self.edges.values() {
            for target in targets {
                *indegree.get_mut(target.as_str()).unwrap() += 1;
            }
        }
        let mut remaining: BTreeSet<&str> = self.nodes.iter().map(|n| n.id.as_str()).collect();
        let mut layers: Vec<Vec<String>> = Vec::new();
        while !remaining.is_empty() {
            let layer: Vec<String> = remaining
                .iter()
                .filter(|id| indegree[**id] == 0)
                .map(|id| id.to_string())
                .collect();
            if layer.is_empty() {
                return Err(SwarmsError::invalid(
                    "workflow graph contains a cycle; only DAGs are supported",
                ));
            }
            for id in &layer {
                remaining.remove(id.as_str());
                if let Some(targets) = self.edges.get(id.as_str()) {
                    for target in targets {
                        *indegree.get_mut(target.as_str()).unwrap() -= 1;
                    }
                }
            }
            layers.push(layer);
        }
        *self.compiled.write() = Some(layers.clone());
        Ok(layers)
    }

    pub fn entry_points(&self) -> Vec<String> {
        self.compile()
            .unwrap_or_default()
            .first()
            .cloned()
            .unwrap_or_default()
    }

    pub fn end_points(&self) -> Vec<String> {
        self.compile()
            .unwrap_or_default()
            .last()
            .cloned()
            .unwrap_or_default()
    }

    fn predecessors(&self, id: &str) -> Vec<String> {
        self.edges
            .iter()
            .filter(|(_, targets)| targets.contains(id))
            .map(|(source, _)| source.clone())
            .collect()
    }

    /// Build the node prompt from the task, predecessor outputs, and loop state.
    fn build_prompt(
        &self,
        id: &str,
        task: &str,
        prev_outputs: &BTreeMap<String, String>,
        layer_index: usize,
        loop_count: usize,
    ) -> String {
        let mut prompt = format!("{task}\n\nYou are starting the workflow analysis. Please provide your best comprehensive response to this task.");
        if layer_index > 0 {
            let predecessors = self.predecessors(id);
            if !predecessors.is_empty() {
                let mut parts = vec![format!("Task: {task}")];
                for pred in predecessors {
                    if let Some(output) = prev_outputs.get(&pred) {
                        parts.push(format!("Output from {pred}:\n{output}"));
                    }
                }
                parts.push(PREDECESSOR_INSTRUCTION.to_owned());
                prompt = parts.join("\n\n");
            }
        } else if loop_count > 0 {
            let mut parts = Vec::new();
            for (node_id, output) in prev_outputs {
                parts.push(format!("{node_id} (previous iteration): {output}"));
            }
            parts.push(ITERATION_INSTRUCTION.replace("{n}", &(loop_count + 1).to_string()));
            prompt = parts.join("\n\n");
        }
        prompt
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::GraphWorkflow, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let layers = self.compile()?;
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let mut results: BTreeMap<String, Value> = BTreeMap::new();
        for loop_count in 0..self.max_loops {
            let mut prev_outputs: BTreeMap<String, String> = if loop_count == 0 {
                BTreeMap::new()
            } else {
                self.end_points()
                    .iter()
                    .filter_map(|id| {
                        results
                            .get(id)
                            .and_then(|v| v.as_str().map(|s| (id.clone(), s.to_owned())))
                    })
                    .collect()
            };
            for (layer_index, layer) in layers.iter().enumerate() {
                let workers: usize = self
                    .max_parallel_nodes
                    .unwrap_or(layer.len())
                    .max(1)
                    .min(layer.len().max(1));
                let jobs: Vec<_> = layer
                    .iter()
                    .cloned()
                    .map(|id| {
                        let conversation = conversation.clone();
                        let prompt =
                            self.build_prompt(&id, task, &prev_outputs, layer_index, loop_count);
                        let agent = self.node(&id).map(|n| n.agent.clone());
                        async move {
                            let agent = agent.ok_or_else(|| {
                                SwarmsError::invalid(format!("unknown node '{id}'"))
                            })?;
                            let answer = agent
                                .run_shared(&conversation, Some(&prompt), None)
                                .await
                                .map_err(|e| SwarmsError::Agent {
                                    agent: agent.name.clone(),
                                    message: e.to_string(),
                                })?;
                            Ok::<_, SwarmsError>((id, answer))
                        }
                    })
                    .collect();
                let outputs = run_bounded(jobs, workers).await;
                for output in outputs {
                    let (id, answer) = output?;
                    conversation.add(&id, answer.clone(), None, None);
                    prev_outputs.insert(id.clone(), answer.clone());
                    let key = if loop_count + 1 == self.max_loops {
                        id
                    } else {
                        format!("{id}_loop_{}", loop_count + 1)
                    };
                    results.insert(key, Value::String(answer));
                }
            }
        }
        Ok(Value::Object(
            results
                .into_iter()
                .collect::<serde_json::Map<String, Value>>(),
        ))
    }
}

impl_structure!(GraphWorkflow, SwarmType::GraphWorkflow);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;
    use crate::swarms::structures::SwarmStructure as _;

    fn agent(name: &str, text: &str) -> Arc<SwarmAgent> {
        Arc::new(SwarmAgent::new(
            name,
            Arc::new(ScriptedLlm::from_texts(vec![text])),
        ))
    }

    #[tokio::test]
    async fn layered_dag_execution() {
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let mut workflow = GraphWorkflow::new(ctx, "graph", 1, None, OutputType::Str);
        workflow.add_node(agent("entry", "E-OUT"));
        workflow.add_node(agent("mid", "M-OUT"));
        workflow.add_node(agent("final", "F-OUT"));
        workflow.add_edge("entry", "mid").unwrap();
        workflow.add_edge("mid", "final").unwrap();
        let layers = workflow.compile().unwrap();
        assert_eq!(layers, vec![vec!["entry"], vec!["mid"], vec!["final"]]);
        assert_eq!(workflow.entry_points(), vec!["entry"]);
        assert_eq!(workflow.end_points(), vec!["final"]);
        let out = workflow.run("analyze").await.unwrap();
        assert_eq!(out["final"], "F-OUT");
        let conv = workflow.conversation();
        let roles: Vec<String> = conv.messages().iter().map(|m| m.role.clone()).collect();
        assert_eq!(roles, vec!["User", "entry", "mid", "final"]);
    }

    #[tokio::test]
    async fn cycles_rejected() {
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let mut workflow = GraphWorkflow::new(ctx, "cyclic", 1, None, OutputType::Str);
        workflow.add_node(agent("a", "x"));
        workflow.add_node(agent("b", "y"));
        workflow.add_edge("a", "b").unwrap();
        workflow.add_edge("b", "a").unwrap();
        assert!(workflow.compile().is_err());
    }

    #[tokio::test]
    async fn parallel_layer_runs_both() {
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let mut workflow = GraphWorkflow::new(ctx, "diamond", 1, None, OutputType::Str);
        workflow.add_node(agent("in", "I"));
        workflow.add_node(agent("l", "L"));
        workflow.add_node(agent("r", "R"));
        workflow.add_node(agent("out", "O"));
        workflow.add_edge("in", "l").unwrap();
        workflow.add_edge("in", "r").unwrap();
        workflow.add_edge("l", "out").unwrap();
        workflow.add_edge("r", "out").unwrap();
        let layers = workflow.compile().unwrap();
        assert_eq!(layers[1].len(), 2);
        workflow.run("task").await.unwrap();
        let conv = workflow.conversation();
        let roles: Vec<String> = conv.messages().iter().map(|m| m.role.clone()).collect();
        assert_eq!(roles.len(), 5);
    }
}
