//! Phoenix Tool Bindings for Graph Engineering.
//!
//! Exposes typed tools implementing `PhoenixTool` for agent swarms and planners:
//! - `GraphQueryTool`: Staged hybrid GraphRAG, PPR associative recall, PCST extraction
//! - `GraphIngestTool`: Ingestion with AST chunking, entity extraction, and provenance
//! - `GraphComputeTool`: In-process analytics (CPM, cycles, impact propagation, shortest paths)
//! - `GraphOfThoughtsTool`: Non-linear deliberation (branch, merge, critique, prune)
//! - `GraphProactiveTool`: Changefeed inspection and contradiction review

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugin_sdk::PhoenixTool;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::RwLock;

use crate::compute::InProcessGraph;
use crate::got::ThoughtGraph;
use crate::service::GraphEngine;
use crate::types::{GraphIngest, GraphQuery, SearchMode};
use phoenix_storage_surrealdb::GraphScope;

fn json_output(val: Value) -> ToolOutput {
    ToolOutput {
        content: serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string()),
        structured: Some(val),
        is_error: false,
        tool_failed: false,
        truncated: false,
        duration_ms: 0,
    }
}

/// 1. Graph Query & Retrieval Tool
pub struct GraphQueryTool {
    engine: Arc<GraphEngine>,
    spec: ToolSpec,
}

impl GraphQueryTool {
    pub fn new(engine: Arc<GraphEngine>) -> Self {
        let spec = ToolSpec::new(
            "graph_query",
            "Queries the knowledge graph using Hybrid GraphRAG, PPR associative memory, or local/global search.",
            json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "The search or reasoning query" },
                    "mode": {
                        "type": "string",
                        "enum": ["local", "global", "drift", "ppr"],
                        "description": "Retrieval mode: local (entities/edges), global (community map-reduce), drift (hybrid walk), ppr (associative Personalized PageRank)"
                    },
                    "workspace": { "type": "string", "description": "Workspace identifier (defaults to 'default')" }
                },
                "required": ["query"]
            }),
            RiskLevel::ReadOnly,
        );
        Self { engine, spec }
    }
}

#[async_trait]
impl PhoenixTool for GraphQueryTool {
    fn plugin_id(&self) -> &str {
        "phoenix.graph.engine"
    }

    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let query_str = match arguments.get("query").and_then(|v| v.as_str()) {
            Some(q) => q,
            None => return ToolOutput::error("Missing required argument: query"),
        };

        let mode = match arguments.get("mode").and_then(|v| v.as_str()) {
            Some("global") => SearchMode::Global,
            Some("drift") => SearchMode::Drift,
            Some("ppr") => SearchMode::Ppr,
            _ => SearchMode::Local,
        };

        let workspace = arguments
            .get("workspace")
            .and_then(|v| v.as_str())
            .unwrap_or("default");

        let scope = GraphScope {
            owner_id: "system".into(),
            workspace: workspace.to_string(),
        };

        let query = GraphQuery {
            query: query_str.to_string(),
            mode,
            ..Default::default()
        };

        match self.engine.query(&scope, query).await {
            Ok(bundle) => {
                let context = crate::search::render_context(&bundle);
                json_output(json!({
                    "trace": bundle.trace,
                    "entities_count": bundle.entities.len(),
                    "relations_count": bundle.relations.len(),
                    "context_text": context,
                }))
            }
            Err(e) => ToolOutput::error(format!("Graph retrieval failed: {e}")),
        }
    }
}

/// 2. Graph Ingestion Tool
pub struct GraphIngestTool {
    engine: Arc<GraphEngine>,
    spec: ToolSpec,
}

impl GraphIngestTool {
    pub fn new(engine: Arc<GraphEngine>) -> Self {
        let spec = ToolSpec::new(
            "graph_ingest",
            "Ingests a document or source text into the knowledge graph with provenance tracking.",
            json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "Document text content" },
                    "title": { "type": "string", "description": "Human-readable title" },
                    "source_kind": { "type": "string", "description": "Type of source: file, web, note, git" },
                    "source_ref": { "type": "string", "description": "URI, URL, or path reference" },
                    "workspace": { "type": "string", "description": "Target workspace" }
                },
                "required": ["text", "title"]
            }),
            RiskLevel::Mutating,
        );
        Self { engine, spec }
    }
}

#[async_trait]
impl PhoenixTool for GraphIngestTool {
    fn plugin_id(&self) -> &str {
        "phoenix.graph.engine"
    }

    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let text = match arguments.get("text").and_then(|v| v.as_str()) {
            Some(t) => t,
            None => return ToolOutput::error("Missing required argument: text"),
        };
        let title = match arguments.get("title").and_then(|v| v.as_str()) {
            Some(t) => t,
            None => return ToolOutput::error("Missing required argument: title"),
        };
        let source_kind = arguments
            .get("source_kind")
            .and_then(|v| v.as_str())
            .unwrap_or("text");
        let source_ref = arguments
            .get("source_ref")
            .and_then(|v| v.as_str())
            .map(String::from);
        let workspace = arguments
            .get("workspace")
            .and_then(|v| v.as_str())
            .unwrap_or("default");

        let scope = GraphScope {
            owner_id: "system".into(),
            workspace: workspace.to_string(),
        };

        let ingest = GraphIngest {
            text: text.to_string(),
            title: title.to_string(),
            source_kind: source_kind.to_string(),
            source_ref,
        };

        match self.engine.ingest(&scope, ingest).await {
            Ok(report) => json_output(json!(report)),
            Err(e) => ToolOutput::error(format!("Graph ingestion failed: {e}")),
        }
    }
}

/// 3. In-Process Graph Compute Tool
pub struct GraphComputeTool {
    spec: ToolSpec,
}

impl Default for GraphComputeTool {
    fn default() -> Self {
        Self::new()
    }
}

impl GraphComputeTool {
    pub fn new() -> Self {
        let spec = ToolSpec::new(
            "graph_compute",
            "Executes in-memory graph algorithms: cycle detection, topological sort, Dijkstra shortest path, CPM schedule analysis, and impact propagation.",
            json!({
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["cycle_check", "topological_sort", "shortest_path", "cpm_analysis", "impact_propagation"],
                        "description": "The algorithm operation to perform"
                    },
                    "nodes": {
                        "type": "array",
                        "description": "List of graph nodes: [{id, label, duration_seconds}]",
                        "items": { "type": "object" }
                    },
                    "edges": {
                        "type": "array",
                        "description": "List of directed edges: [{source, target, weight}]",
                        "items": { "type": "object" }
                    },
                    "start_node": { "type": "string", "description": "Required for shortest_path and impact_propagation" },
                    "target_node": { "type": "string", "description": "Required for shortest_path" }
                },
                "required": ["operation", "nodes", "edges"]
            }),
            RiskLevel::ReadOnly,
        );
        Self { spec }
    }
}

#[async_trait]
impl PhoenixTool for GraphComputeTool {
    fn plugin_id(&self) -> &str {
        "phoenix.graph.engine"
    }

    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let op = match arguments.get("operation").and_then(|v| v.as_str()) {
            Some(o) => o,
            None => return ToolOutput::error("Missing argument: operation"),
        };

        let mut graph = InProcessGraph::new();

        if let Some(nodes) = arguments.get("nodes").and_then(|v| v.as_array()) {
            for n in nodes {
                let id = n.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let label = n.get("label").and_then(|v| v.as_str()).unwrap_or(id);
                let duration = n
                    .get("duration_seconds")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                graph.add_node(id, label, "node", 1.0, duration);
            }
        }

        if let Some(edges) = arguments.get("edges").and_then(|v| v.as_array()) {
            for e in edges {
                let s = e.get("source").and_then(|v| v.as_str()).unwrap_or("");
                let t = e.get("target").and_then(|v| v.as_str()).unwrap_or("");
                let w = e.get("weight").and_then(|v| v.as_f64()).unwrap_or(1.0);
                graph.add_edge(s, t, "edge", w);
            }
        }

        match op {
            "cycle_check" => {
                let (has_cycle, cycles) = graph.detect_cycles();
                json_output(json!({ "has_cycle": has_cycle, "cycles": cycles }))
            }
            "topological_sort" => match graph.topological_sort() {
                Ok(order) => json_output(json!({ "topological_order": order })),
                Err(e) => ToolOutput::error(e),
            },
            "shortest_path" => {
                let start = arguments
                    .get("start_node")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let target = arguments
                    .get("target_node")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                match graph.shortest_path(start, target) {
                    Some((cost, path)) => json_output(json!({ "cost": cost, "path": path })),
                    None => ToolOutput::error("No path found between specified nodes"),
                }
            }
            "cpm_analysis" => match graph.critical_path_analysis() {
                Ok(cpm) => json_output(json!(cpm)),
                Err(e) => ToolOutput::error(e),
            },
            "impact_propagation" => {
                let seed = arguments
                    .get("start_node")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let impacted = graph.impact_propagation(seed, 4);
                json_output(json!({ "impacted_nodes": impacted }))
            }
            other => ToolOutput::error(format!("Unknown compute operation: {other}")),
        }
    }
}

/// 4. Graph of Thoughts Deliberation Tool
pub struct GraphOfThoughtsTool {
    state: Arc<RwLock<ThoughtGraph>>,
    spec: ToolSpec,
}

impl GraphOfThoughtsTool {
    pub fn new(goal_id: &str) -> Self {
        let spec = ToolSpec::new(
            "graph_of_thoughts",
            "Controls non-linear Graph of Thoughts (GoT) deliberation: branching hypotheses, thought merging, feedback loops, and branch pruning.",
            json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["create_root", "branch", "merge", "feedback_loop", "prune", "top_thoughts"],
                        "description": "GoT operation to perform"
                    },
                    "content": { "type": "string", "description": "Thought content or hypothesis" },
                    "parent_id": { "type": "string", "description": "Parent thought ID for branching or critique" },
                    "parent_ids": { "type": "array", "items": { "type": "string" }, "description": "List of parent IDs for merging" },
                    "critique": { "type": "string", "description": "Critique explanation for feedback loop" },
                    "score": { "type": "number", "description": "Validation score (0.0 to 1.0)" }
                },
                "required": ["action"]
            }),
            RiskLevel::ReadOnly,
        );
        Self {
            state: Arc::new(RwLock::new(ThoughtGraph::new(goal_id))),
            spec,
        }
    }
}

#[async_trait]
impl PhoenixTool for GraphOfThoughtsTool {
    fn plugin_id(&self) -> &str {
        "phoenix.graph.engine"
    }

    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let action = match arguments.get("action").and_then(|v| v.as_str()) {
            Some(a) => a,
            None => return ToolOutput::error("Missing argument: action"),
        };

        let mut got = self.state.write().await;

        match action {
            "create_root" => {
                let content = arguments
                    .get("content")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let root_id = got.create_root(content);
                json_output(json!({ "root_thought_id": root_id }))
            }
            "branch" => {
                let parent_id = arguments
                    .get("parent_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let content = arguments
                    .get("content")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let score = arguments
                    .get("score")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.8);
                match got.branch_thought(parent_id, content, score) {
                    Ok(id) => json_output(json!({ "branch_thought_id": id })),
                    Err(e) => ToolOutput::error(e),
                }
            }
            "merge" => {
                let parent_ids = match arguments.get("parent_ids").and_then(|v| v.as_array()) {
                    Some(arr) => arr
                        .iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect(),
                    None => return ToolOutput::error("Missing parent_ids array for merge"),
                };
                let content = arguments
                    .get("content")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let score = arguments
                    .get("score")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.9);
                match got.merge_thoughts(parent_ids, content, score) {
                    Ok(id) => json_output(json!({ "merged_thought_id": id })),
                    Err(e) => ToolOutput::error(e),
                }
            }
            "feedback_loop" => {
                let target_id = arguments
                    .get("parent_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let critique = arguments
                    .get("critique")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let content = arguments
                    .get("content")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let score = arguments
                    .get("score")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.95);
                match got.feedback_loop(target_id, critique, content, score) {
                    Ok(id) => json_output(json!({ "refined_thought_id": id })),
                    Err(e) => ToolOutput::error(e),
                }
            }
            "prune" => {
                let thought_id = arguments
                    .get("parent_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                got.prune_branch(thought_id);
                json_output(json!({ "pruned": thought_id }))
            }
            "top_thoughts" => {
                let top = got.top_active_thoughts();
                json_output(json!({ "top_thoughts": top }))
            }
            other => ToolOutput::error(format!("Unknown GoT action: {other}")),
        }
    }
}
