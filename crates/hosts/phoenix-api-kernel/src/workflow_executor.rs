//! The workflow run executor — turns `/api/workflows` run rows into real work.
//!
//! Before this module the runs API was a durable ledger: runs were created,
//! results could be posted per node by a caller, and nothing ever moved a run
//! forward on its own. This executor walks the stored graph
//! (`{nodes: {id → {type, prompt, requires_approval}}, edges}`), executes each
//! node against the REAL tool registry or a real agent turn, records each
//! result as a run event, and drives runs to `completed` / `failed` /
//! `awaiting_approval` / `cancelled`.
//!
//! Honesty rules (the same ones as everywhere else in Phoenix):
//! - a node that cannot run fails the run with a reason — no fabricated
//!   results, no fake "completed";
//! - unknown node types fail the node, naming the type;
//! - an approval node parks the run in `awaiting_approval` until the owner
//!   decides via `POST /runs/{id}/approvals/{node_id}`.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Arc;

use phoenix_agent::AgentRunner;
use phoenix_core::ThreadId;
use phoenix_storage_surrealdb::{
    WorkflowRepository, WorkflowRunEventRow, WorkflowRunRow, WorkflowRunUpdate,
};
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

/// Parse the stored graph into nodes + ordered edges. Accepts the shapes the
/// UI and API produce: nodes as a map, edges as `[{from,to}|{source,target}|[from,to]]`.
fn parse_graph(graph_json: &str) -> (BTreeMap<String, Value>, Vec<(String, String)>) {
    let parsed: Value = serde_json::from_str(graph_json).unwrap_or(Value::Null);
    let mut nodes = BTreeMap::new();
    if let Some(map) = parsed.get("nodes").and_then(Value::as_object) {
        for (key, value) in map {
            nodes.insert(key.clone(), value.clone());
        }
    }
    let mut edges = Vec::new();
    if let Some(list) = parsed.get("edges").and_then(Value::as_array) {
        for edge in list {
            let pair = if let Some(object) = edge.as_object() {
                let from = object
                    .get("from")
                    .or_else(|| object.get("source"))
                    .and_then(Value::as_str);
                let to = object
                    .get("to")
                    .or_else(|| object.get("target"))
                    .and_then(Value::as_str);
                match (from, to) {
                    (Some(from), Some(to)) => Some((from.to_string(), to.to_string())),
                    _ => None,
                }
            } else if let Some(array) = edge.as_array() {
                match (array.first().and_then(Value::as_str), array.get(1).and_then(Value::as_str)) {
                    (Some(from), Some(to)) => Some((from.to_string(), to.to_string())),
                    _ => None,
                }
            } else {
                None
            };
            if let Some(pair) = pair {
                edges.push(pair);
            }
        }
    }
    (nodes, edges)
}

fn node_field(node: &Value, key: &str) -> Option<String> {
    node.get(key).and_then(Value::as_str).map(str::to_string)
}

fn node_requires_approval(node: &Value) -> bool {
    node.get("requires_approval").and_then(Value::as_bool).unwrap_or(false)
        || node.get("type").and_then(Value::as_str) == Some("approval")
}

pub struct WorkflowExecutor {
    workflows: Arc<dyn WorkflowRepository>,
    store: phoenix_storage_surrealdb::Store,
    agent: Arc<AgentRunner>,
    tools: ToolRegistry,
    tokens: std::sync::Mutex<HashMap<String, Arc<CancellationToken>>>,
}

impl WorkflowExecutor {
    pub fn new(
        workflows: Arc<dyn WorkflowRepository>,
        store: phoenix_storage_surrealdb::Store,
        agent: Arc<AgentRunner>,
        tools: ToolRegistry,
    ) -> Self {
        Self {
            workflows,
            store,
            agent,
            tools,
            tokens: std::sync::Mutex::new(HashMap::new()),
        }
    }

    /// Register (or replace) the cancellation token for a run's in-flight work.
    fn token_for(&self, run_id: &str) -> Arc<CancellationToken> {
        let mut tokens = self.tokens.lock().expect("workflow executor tokens");
        tokens
            .entry(run_id.to_string())
            .or_insert_with(|| Arc::new(CancellationToken::new()))
            .clone()
    }

    pub fn cancel(&self, run_id: &str) {
        let mut tokens = self.tokens.lock().expect("workflow executor tokens");
        if let Some(token) = tokens.remove(run_id) {
            token.cancel();
        }
    }

    async fn record_event(&self, run_id: &str, kind: &str, node: Option<&str>, payload: Value) {
        let event = WorkflowRunEventRow {
            id: format!("wre_{}", uuid::Uuid::now_v7().simple()),
            run_id: run_id.to_string(),
            seq: 0,
            kind: kind.to_string(),
            node: node.map(str::to_string),
            message: None,
            payload: payload.to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        if let Err(error) = self.workflows.append_workflow_run_event(&event).await {
            tracing::warn!(%error, run = %run_id, kind = %kind, "could not append a workflow run event");
        }
    }

    /// Execute one node. Returns the node result value, or Err with the reason
    /// the node (and therefore the run) failed.
    async fn execute_node(&self, node_id: &str, node: &Value) -> Result<Value, String> {
        let node_type = node_field(node, "type").unwrap_or_else(|| "unknown".into());
        let prompt = node_field(node, "prompt").unwrap_or_default();
        match node_type.as_str() {
            "tool" => {
                // The prompt carries {tool, input} — anything else is an
                // authoring error and fails honestly.
                let spec: Value = serde_json::from_str(prompt.trim())
                    .map_err(|error| format!("tool node `{node_id}`: prompt is not JSON: {error}"))?;
                let tool = spec
                    .get("tool")
                    .and_then(Value::as_str)
                    .filter(|name| !name.trim().is_empty())
                    .ok_or_else(|| format!("tool node `{node_id}`: prompt must be {{\"tool\": name, \"input\": …}}"))?;
                let input = spec.get("input").cloned().unwrap_or(Value::Null);
                let output = self.tools.execute(tool, &input).await;
                if output.is_error || output.tool_failed {
                    Err(format!(
                        "tool node `{node_id}`: tool `{tool}` failed: {}",
                        output.content
                    ))
                } else {
                    Ok(json!({
                        "tool": tool,
                        "ok": true,
                        "output": output.structured.unwrap_or(Value::String(output.content)),
                    }))
                }
            }
            "task" | "agent" => {
                if prompt.trim().is_empty() {
                    return Err(format!(
                        "agent node `{node_id}`: no prompt — the node cannot run"
                    ));
                }
                let thread_id = ThreadId::new();
                self.store
                    .create_thread(
                        thread_id,
                        Some(&format!("Workflow node {node_id}")),
                        None,
                    )
                    .await
                    .map_err(|error| format!("agent node `{node_id}`: could not create a thread: {error}"))?;
                let message = self
                    .agent
                    .execute_turn(thread_id, &prompt)
                    .await
                    .map_err(|error| format!("agent node `{node_id}`: the turn failed: {error}"))?;
                Ok(json!({"ok": true, "thread_id": thread_id.to_string(), "answer": phoenix_storage_surrealdb::assistants::parts_text(&message.parts)}))
            }
            // Pure structural nodes: nothing to run, they exist so authors can
            // chain edges through them.
            "start" | "end" | "noop" | "pass" => Ok(json!({"ok": true, "type": node_type})),
            other => Err(format!(
                "node `{node_id}`: unknown node type `{other}` — the graph cannot be executed"
            )),
        }
    }

    /// Walk the run's graph from its current position, executing every ready
    /// node until the run reaches a terminal state, parks on an approval, or
    /// is cancelled. Returns the final state.
    pub async fn advance_run(&self, run_id: &str) -> String {
        let token = self.token_for(run_id);
        let Some(run) = self
            .workflows
            .get_workflow_run(run_id)
            .await
            .ok()
            .flatten()
        else {
            return "not_found".to_string();
        };
        if matches!(run.state.as_str(), "completed" | "failed" | "cancelled") {
            return run.state;
        }
        let Some(workflow) = self
            .workflows
            .get_workflow(&run.workflow_id)
            .await
            .ok()
            .flatten()
        else {
            self.fail_run(&run, "the workflow definition no longer exists")
                .await;
            return "failed".to_string();
        };

        let (nodes, edges) = parse_graph(&workflow.graph);
        if nodes.is_empty() {
            self.fail_run(&run, "the workflow graph has no nodes")
                .await;
            return "failed".to_string();
        }

        let mut results: Value =
            serde_json::from_str(&run.results).unwrap_or_else(|_| json!({}));
        let mut state = run.state.clone();
        let iteration_cap = nodes.len() * 2 + 4;
        let node_ids: Vec<String> = nodes.keys().cloned().collect();
        let done = |node_id: &str, results: &Value| results.get(node_id).is_some();

        for _ in 0..iteration_cap {
            if token.is_cancelled() {
                state = "cancelled".to_string();
                self.workflows
                    .update_workflow_run(WorkflowRunUpdate {
                        id: run_id,
                        state: Some("cancelled"),
                        ended_at: Some(Some(&chrono::Utc::now().to_rfc3339())),
                        ..Default::default()
                    })
                    .await
                    .ok();
                self.record_event(run_id, "run.cancelled", None, json!({"reason": "executor cancelled"})).await;
                return state;
            }
            // The first node with every dependency satisfied and no result yet.
            let ready = node_ids.iter().find(|node_id| {
                !done(node_id, &results)
                    && edges
                        .iter()
                        .filter(|(_, to)| to.as_str() == node_id.as_str())
                        .all(|(from, _)| done(from, &results))
            });
            let Some(node_id) = ready else {
                // Nothing ready: either everything ran, or a dependency can
                // never be satisfied from the recorded results.
                let all_done = node_ids.iter().all(|node_id| done(node_id, &results));
                if all_done {
                    state = "completed".to_string();
                    let now = chrono::Utc::now().to_rfc3339();
                    self.workflows
                        .update_workflow_run(WorkflowRunUpdate {
                            id: run_id,
                            state: Some("completed"),
                            ended_at: Some(Some(&now)),
                            ..Default::default()
                        })
                        .await
                        .ok();
                    self.record_event(run_id, "run.completed", None, json!({"nodes": nodes.len()})).await;
                    return state;
                }
                // Park on the first unmet node that wants an approval.
                let blocked: Vec<&String> = node_ids
                    .iter()
                    .filter(|node_id| !done(node_id, &results))
                    .collect();
                let awaiting = blocked
                    .iter()
                    .find(|node_id| nodes.get(**node_id).is_some_and(node_requires_approval));
                if let Some(node_id) = awaiting {
                    state = "awaiting_approval".to_string();
                    self.workflows
                        .update_workflow_run(WorkflowRunUpdate {
                            id: run_id,
                            state: Some("awaiting_approval"),
                            current_node: Some(node_id.as_str()),
                            ..Default::default()
                        })
                        .await
                        .ok();
                    self.record_event(
                        run_id,
                        "run.awaiting_approval",
                        Some(node_id.as_str()),
                        json!({"note": "the owner must approve this node before the run continues"}),
                    ).await;
                    return state;
                }
                // A cycle or an edge from a node that produced no result.
                let detail = blocked
                    .iter()
                    .map(|node_id| node_id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                self.fail_run(
                    &run,
                    &format!("no runnable node and these are unmet: {detail}"),
                )
                .await;
                return "failed".to_string();
            };

            let node = nodes.get(node_id).cloned().unwrap_or(Value::Null);
            if node_requires_approval(&node) {
                state = "awaiting_approval".to_string();
                self.workflows
                    .update_workflow_run(WorkflowRunUpdate {
                        id: run_id,
                        state: Some("awaiting_approval"),
                        current_node: Some(node_id.as_str()),
                        ..Default::default()
                    })
                    .await
                    .ok();
                self.record_event(
                    run_id,
                    "run.awaiting_approval",
                    Some(node_id.as_str()),
                    json!({"note": "the owner must approve this node before the run continues"}),
                ).await;
                return state;
            }

            match self.execute_node(node_id, &node).await {
                Ok(result) => {
                    if let Some(map) = results.as_object_mut() {
                        map.insert(node_id.clone(), result.clone());
                    }
                    self.workflows
                        .update_workflow_run(WorkflowRunUpdate {
                            id: run_id,
                            state: Some("running"),
                            current_node: Some(node_id.as_str()),
                            results: Some(&results.to_string()),
                            ..Default::default()
                        })
                        .await
                        .ok();
                    self.record_event(run_id, "node.completed", Some(node_id.as_str()), json!({"result": result})).await;
                }
                Err(reason) => {
                    if let Some(map) = results.as_object_mut() {
                        map.insert(node_id.clone(), json!({"ok": false, "error": reason}));
                    }
                    self.fail_run_with(
                        &run,
                        &results,
                        Some(node_id.as_str()),
                        &reason,
                    )
                    .await;
                    return "failed".to_string();
                }
            }
        }
        // The cap exists to make authoring mistakes (a self-referential edge
        // that keeps producing "ready" nodes) terminate honestly.
        self.fail_run(&run, "the graph did not settle within its node budget (a cycle?)")
            .await;
        "failed".to_string()
    }

    async fn fail_run(&self, run: &WorkflowRunRow, reason: &str) {
        self.fail_run_with(run, &serde_json::from_str(&run.results).unwrap_or_else(|_| json!({})), run.current_node.as_deref(), reason)
            .await;
    }

    async fn fail_run_with(
        &self,
        run: &WorkflowRunRow,
        results: &Value,
        node: Option<&str>,
        reason: &str,
    ) {
        let now = chrono::Utc::now().to_rfc3339();
        self.workflows
            .update_workflow_run(WorkflowRunUpdate {
                id: &run.id,
                state: Some("failed"),
                current_node: node,
                results: Some(&results.to_string()),
                error: Some(Some(reason)),
                ended_at: Some(Some(&now)),
                ..Default::default()
            })
            .await
            .ok();
        self.record_event(run.id.as_str(), "run.failed", node, json!({"error": reason})).await;
    }
}

/// Fire-and-forget advance: every mutating endpoint that can unblock a run
/// kicks the executor. A panic mid-advance leaves the run mid-state (results
/// are persisted per node), and `resume` re-enters cleanly.
pub fn spawn_advance(executor: &Arc<WorkflowExecutor>, run_id: &str) {
    let executor = executor.clone();
    let run_id = run_id.to_string();
    tokio::spawn(async move {
        let state = executor.advance_run(&run_id).await;
        tracing::info!(run = %run_id, state = %state, "workflow executor advance finished");
    });
}
