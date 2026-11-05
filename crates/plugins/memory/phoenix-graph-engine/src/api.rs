//! HTTP & WebSocket Management Endpoints for Phoenix Graph Explorer & Canvas.
//!
//! Provides backend endpoints for:
//! - Interactive Graph Explorer (Neighborhood expansion, entity details, paths)
//! - Workflow Canvas (DAG status, CPM critical path, worker leases)
//! - Proactive Inbox (Contradiction alerts, dependency unblocks, drift reports)
//! - Graph of Thoughts (Visualization of branching, merging, and critique loops)

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::RwLock;

use crate::compute::InProcessGraph;
use crate::drift_watcher::{DriftReport, SourceDriftWatcher};
use crate::got::ThoughtGraph;
use crate::proactive::{ChangefeedEvent, ProactiveChangefeedWatcher, ProactiveSuggestion};
use crate::service::GraphEngine;
use crate::workflow_dag::DurableWorkflowManager;
use phoenix_storage_surrealdb::GraphScope;

#[derive(Serialize)]
pub struct NeighborhoodResponse {
    pub center_entity_id: String,
    pub nodes: Vec<Value>,
    pub edges: Vec<Value>,
    pub max_depth: u8,
}

#[derive(Serialize)]
pub struct ProactiveInboxResponse {
    pub pending_suggestions: Vec<ProactiveSuggestion>,
    pub total_count: usize,
    pub requires_action_count: usize,
}

pub struct GraphPanelApi {
    engine: Arc<GraphEngine>,
    proactive_watcher: Arc<RwLock<ProactiveChangefeedWatcher>>,
    drift_watcher: Arc<RwLock<SourceDriftWatcher>>,
    workflow_mgr: Arc<RwLock<DurableWorkflowManager>>,
    got_graphs: Arc<RwLock<std::collections::HashMap<String, ThoughtGraph>>>,
}

impl GraphPanelApi {
    pub fn new(engine: Arc<GraphEngine>) -> Self {
        Self {
            engine,
            proactive_watcher: Arc::new(RwLock::new(ProactiveChangefeedWatcher::new(0))),
            drift_watcher: Arc::new(RwLock::new(SourceDriftWatcher::new())),
            workflow_mgr: Arc::new(RwLock::new(DurableWorkflowManager::new())),
            got_graphs: Arc::new(RwLock::new(std::collections::HashMap::new())),
        }
    }

    /// 1. Graph Explorer: Expands neighborhood around an entity
    pub async fn get_neighborhood(
        &self,
        workspace: &str,
        entity_id: &str,
        max_depth: u8,
    ) -> Result<Value, String> {
        let scope = GraphScope {
            owner_id: "system".to_string(),
            workspace: workspace.to_string(),
        };

        let detail = self
            .engine
            .entity_detail(&scope, entity_id)
            .await
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Entity {entity_id} not found"))?;

        let mut nodes = Vec::new();
        let mut edges = Vec::new();

        nodes.push(json!({
            "id": detail.entity.entity_id,
            "name": detail.entity.name,
            "type": detail.entity.entity_type,
            "degree": detail.entity.degree,
            "pagerank": detail.entity.pagerank,
            "description": detail.entity.description,
        }));

        for rel in &detail.relations {
            let other_id = if rel.from_entity == entity_id {
                &rel.to_entity
            } else {
                &rel.from_entity
            };

            nodes.push(json!({
                "id": other_id,
                "name": if other_id == &rel.to_entity { &rel.to_name } else { &rel.from_name },
                "type": "Entity",
            }));

            edges.push(json!({
                "source": rel.from_entity,
                "target": rel.to_entity,
                "predicate": rel.predicate,
                "fact": rel.fact,
                "confidence": rel.score,
            }));
        }

        let resp = NeighborhoodResponse {
            center_entity_id: entity_id.to_string(),
            nodes,
            edges,
            max_depth,
        };

        Ok(serde_json::to_value(resp).unwrap_or_default())
    }

    /// 2. Workflow Canvas: Evaluates Critical Path Method (CPM)
    pub async fn get_cpm_schedule(
        &self,
        task_nodes: Value,
        task_edges: Value,
    ) -> Result<Value, String> {
        let mut graph = InProcessGraph::new();

        if let Some(nodes) = task_nodes.as_array() {
            for n in nodes {
                let id = n.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let label = n.get("title").and_then(|v| v.as_str()).unwrap_or(id);
                let duration = n
                    .get("duration_seconds")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(60);
                graph.add_node(id, label, "task", 1.0, duration);
            }
        }

        if let Some(edges) = task_edges.as_array() {
            for e in edges {
                let s = e.get("from").and_then(|v| v.as_str()).unwrap_or("");
                let t = e.get("to").and_then(|v| v.as_str()).unwrap_or("");
                graph.add_edge(s, t, "depends_on", 1.0);
            }
        }

        let cpm = graph.critical_path_analysis().map_err(|e| e.to_string())?;
        Ok(json!(cpm))
    }

    /// 3. Proactive Inbox: Surfaces contradiction alerts & unblocked tasks
    pub async fn get_proactive_inbox(&self) -> Result<Value, String> {
        let watcher = self.proactive_watcher.read().await;
        let pending = watcher.pending_suggestions();

        let req_action = pending.iter().filter(|s| s.requires_human_approval).count();

        let resp = ProactiveInboxResponse {
            pending_suggestions: pending.to_vec(),
            total_count: pending.len(),
            requires_action_count: req_action,
        };

        Ok(serde_json::to_value(resp).unwrap_or_default())
    }

    /// 4. Source Drift Check
    pub async fn check_source_drift(
        &self,
        source_id: &str,
        current_hash: Option<&str>,
    ) -> Result<Value, String> {
        let mut watcher = self.drift_watcher.write().await;
        let report = watcher.check_drift(source_id, current_hash);
        Ok(json!(report))
    }

    /// 5. Graph of Thoughts: Visualizes deliberation graph
    pub async fn get_thought_graph(&self, goal_id: &str) -> Result<Value, String> {
        let graphs = self.got_graphs.read().await;
        if let Some(graph) = graphs.get(goal_id) {
            Ok(json!(graph))
        } else {
            Err(format!("No ThoughtGraph found for goal {goal_id}"))
        }
    }
}
