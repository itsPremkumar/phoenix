//! The subagent tools: plugin-format tool contributions.
//!
//! These implement [`phoenix_plugins::PhoenixTool`] so the plugin host can
//! register them like any other tool: the same policy, approval, timeout and
//! output-bound machinery as every built-in. Two tools ship:
//!
//! - **`delegate_task`** — spawn one child or a batch. The schema is built from
//!   the runtime's registries at construction time, so the model sees exactly
//!   the presets, roles and strategies that are actually available, and the
//!   schema is deterministic for a given configuration (the prompt-cache rule
//!   the delegation core fixes).
//! - **`list_subagents`** — the monitoring surface: live runs, a run's
//!   children, or a run's journal.

use phoenix_core::{RiskLevel, ToolOutput, ToolSource, ToolSpec};
use phoenix_plugins::PhoenixTool;
use serde_json::{json, Value};

use crate::error::SubagentError;
use crate::spawn::SpawnRequest;
use crate::SubagentRuntime;

/// The `delegate_task` tool.
pub struct DelegateTaskTool {
    runtime: std::sync::Arc<SubagentRuntime>,
    spec: ToolSpec,
}

impl DelegateTaskTool {
    /// Build the tool with a schema assembled from the runtime's registries.
    pub fn new(runtime: std::sync::Arc<SubagentRuntime>) -> Self {
        let presets: Vec<String> = runtime.presets().names();
        let roles: Vec<String> = runtime.roles().names();
        let strategies: Vec<String> = runtime.strategies().names();
        let schema = json!({
            "type": "object",
            "properties": {
                "goal": {
                    "type": "string",
                    "description": "What the subagent must achieve. The one required field."
                },
                "context": {
                    "type": "string",
                    "description": "Everything the subagent needs that the goal cannot carry."
                },
                "preset": {
                    "type": "string",
                    "enum": presets,
                    "description": "The named specialist preset to run as."
                },
                "role": {
                    "type": "string",
                    "enum": roles,
                    "description": "The specialist role to run as."
                },
                "strategy": {
                    "type": "string",
                    "enum": strategies,
                    "description": "The execution strategy: delegate (default), transfer, spawn, batch."
                },
                "toolsets": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "Toolsets the subagent is restricted to. Narrowing only."
                },
                "output_schema": {
                    "type": "object",
                    "description": "A JSON schema the subagent's structured result must satisfy."
                },
                "images": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "kind": {"type": "string", "enum": ["url", "base64"]},
                            "data": {"type": "string"},
                            "media_type": {"type": "string"}
                        },
                        "required": ["kind", "data"]
                    },
                    "description": "Images the subagent may consult."
                },
                "group": {
                    "type": "string",
                    "description": "A batch/fan-out group name for related children."
                },
                "max_steps": {
                    "type": "number",
                    "description": "A step ceiling for this run; may only be lower than the default."
                },
                "timeout_secs": {
                    "type": "number",
                    "description": "A wall-clock ceiling in seconds; may only be lower than the default."
                },
                "subgoals": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "With the spawn strategy: independent sub-goals to compose."
                },
                "tasks": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "goal": {"type": "string"},
                            "context": {"type": "string"},
                            "preset": {"type": "string"}
                        },
                        "required": ["goal"]
                    },
                    "description": "With the batch strategy: the tasks to fan out over."
                },
            },
            "required": ["goal"]
        });
        let spec = ToolSpec::new(
            "delegate_task",
            "Spawn a subagent: one goal, or a fan-out of tasks. Collect results with list_subagents.",
            schema,
            RiskLevel::Mutating,
        )
        .with_timeout_ms(30_000)
        .with_max_output_bytes(64 * 1024)
        .with_categories(&["subagents"])
        .with_source(ToolSource::Plugin {
            plugin: crate::RUNTIME_PLUGIN_ID.to_string(),
        })
        .with_idempotent(false);
        Self { runtime, spec }
    }

    /// Parse one tool call into a spawn request.
    pub fn parse_request(arguments: &Value) -> Result<SpawnRequest, SubagentError> {
        let goal = arguments
            .get("goal")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                SubagentError::InvalidRequest("the 'goal' parameter is required".into())
            })?;
        let mut request = SpawnRequest::new(goal);
        if let Some(context) = arguments.get("context").and_then(Value::as_str) {
            request.context = context.to_string();
        }
        request.preset = arguments
            .get("preset")
            .and_then(Value::as_str)
            .map(str::to_string);
        request.role = arguments
            .get("role")
            .and_then(Value::as_str)
            .map(str::to_string);
        request.strategy = arguments
            .get("strategy")
            .and_then(Value::as_str)
            .map(str::to_string);
        if let Some(toolsets) = arguments.get("toolsets").and_then(Value::as_array) {
            request.toolsets = toolsets
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
        }
        request.output_schema = arguments
            .get("output_schema")
            .cloned()
            .filter(Value::is_object);
        if let Some(images) = arguments.get("images").and_then(Value::as_array) {
            request.images = images
                .iter()
                .filter_map(|image| serde_json::from_value(image.clone()).ok())
                .collect();
        }
        request.group = arguments
            .get("group")
            .and_then(Value::as_str)
            .map(str::to_string);
        request.budget.max_steps = arguments.get("max_steps").and_then(Value::as_u64);
        request.budget.timeout_secs = arguments.get("timeout_secs").and_then(Value::as_u64);
        if let Some(subgoals) = arguments.get("subgoals").and_then(Value::as_array) {
            request
                .parameters
                .insert("subgoals".into(), Value::Array(subgoals.clone()));
        }
        if let Some(tasks) = arguments.get("tasks").and_then(Value::as_array) {
            request
                .parameters
                .insert("tasks".into(), Value::Array(tasks.clone()));
        }
        Ok(request)
    }

    /// The spawn message, matching the delegation core's wording so callers
    /// trained on either surface see the same thing.
    fn spawn_message(run_id: &str) -> String {
        format!(
            "Subagent started. Collect its result with run_id `{run_id}` or inspect it with \
             list_subagents."
        )
    }
}

#[async_trait::async_trait]
impl PhoenixTool for DelegateTaskTool {
    fn plugin_id(&self) -> &str {
        crate::RUNTIME_PLUGIN_ID
    }

    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let started = std::time::Instant::now();
        let outcome = self.dispatch(arguments).await;
        let mut output = match outcome {
            Ok((content, structured)) => {
                let mut output = ToolOutput::ok(content);
                output.structured = Some(structured);
                output
            }
            Err(error) => ToolOutput::error(error.to_string()),
        };
        output.duration_ms = started.elapsed().as_millis() as u64;
        output
    }
}

impl DelegateTaskTool {
    async fn dispatch(&self, arguments: &Value) -> Result<(String, Value), SubagentError> {
        // A batch of tasks fans out; a single goal spawns one child.
        if let Some(tasks) = arguments.get("tasks").and_then(Value::as_array) {
            if !tasks.is_empty() {
                return self.dispatch_batch(arguments, tasks).await;
            }
        }
        let request = Self::parse_request(arguments)?;
        let handle = self.runtime.spawn(request).await?;
        let run_id = handle.run_id.to_string();
        let structured = json!({
            "runs": [{ "run_id": run_id, "state": "spawned" }],
        });
        Ok((Self::spawn_message(&run_id), structured))
    }

    async fn dispatch_batch(
        &self,
        arguments: &Value,
        tasks: &[Value],
    ) -> Result<(String, Value), SubagentError> {
        let mut requests = Vec::with_capacity(tasks.len());
        for task in tasks {
            let mut object = task.clone();
            if let Some(context) = arguments.get("context").and_then(Value::as_str) {
                if object.get("context").is_none() {
                    object["context"] = json!(context);
                }
            }
            let mut request = Self::parse_request(&object)?;
            request.owner = arguments
                .get("owner")
                .and_then(Value::as_str)
                .map(str::to_string);
            request.group = arguments
                .get("group")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| request.group.take());
            requests.push(request);
        }
        let handles = self.runtime.spawn_batch(requests).await;
        let mut lines = Vec::with_capacity(handles.len());
        let mut runs = Vec::with_capacity(handles.len());
        for (index, outcome) in handles.into_iter().enumerate() {
            match outcome {
                Ok(handle) => {
                    let run_id = handle.run_id.to_string();
                    lines.push(Self::spawn_message(&run_id));
                    runs.push(json!({ "index": index, "run_id": run_id, "state": "spawned" }));
                }
                Err(error) => {
                    lines.push(format!("task {index}: refused ({error})"));
                    runs.push(json!({ "index": index, "error": error.to_string() }));
                }
            }
        }
        Ok((lines.join("\n"), json!({ "runs": runs })))
    }
}

/// The `list_subagents` tool: the monitoring surface.
pub struct ListSubagentsTool {
    runtime: std::sync::Arc<SubagentRuntime>,
    spec: ToolSpec,
}

impl ListSubagentsTool {
    /// Build the tool over one runtime.
    pub fn new(runtime: std::sync::Arc<SubagentRuntime>) -> Self {
        let spec = ToolSpec::new(
            "list_subagents",
            "Inspect subagent runs: live runs, a run's children, or a run's lifecycle journal.",
            json!({
                "type": "object",
                "properties": {
                    "run_id": {
                        "type": "string",
                        "description": "Inspect this run: its record, children and journal."
                    },
                    "owner": {
                        "type": "string",
                        "description": "List this owner's runs."
                    },
                    "limit": {
                        "type": "number",
                        "description": "How many records to return (default 20, max 100)."
                    }
                }
            }),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(10_000)
        .with_categories(&["subagents"])
        .with_source(ToolSource::Plugin {
            plugin: crate::RUNTIME_PLUGIN_ID.to_string(),
        })
        .with_idempotent(true);
        Self { runtime, spec }
    }
}

#[async_trait::async_trait]
impl PhoenixTool for ListSubagentsTool {
    fn plugin_id(&self) -> &str {
        crate::RUNTIME_PLUGIN_ID
    }

    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let started = std::time::Instant::now();
        let limit = arguments
            .get("limit")
            .and_then(Value::as_u64)
            .map(|value| value.min(100) as usize)
            .unwrap_or(20);
        let mut output = match self.dispatch(arguments, limit).await {
            Ok((content, structured)) => {
                let mut output = ToolOutput::ok(content);
                output.structured = Some(structured);
                output
            }
            Err(error) => ToolOutput::error(error.to_string()),
        };
        output.duration_ms = started.elapsed().as_millis() as u64;
        output
    }
}

impl ListSubagentsTool {
    async fn dispatch(
        &self,
        arguments: &Value,
        limit: usize,
    ) -> Result<(String, Value), SubagentError> {
        if let Some(run_id) = arguments.get("run_id").and_then(Value::as_str) {
            let record = self.runtime.store().get(run_id).await?.ok_or_else(|| {
                SubagentError::InvalidState(run_id.to_string(), "no such run".into())
            })?;
            let children = self
                .runtime
                .list_children_of(run_id, limit)
                .await
                .unwrap_or_default();
            let journal = self.runtime.sink().list(run_id).await?;
            let value = json!({
                "run": record,
                "children": children,
                "journal": journal.iter().map(|entry| json!({
                    "seq": entry.seq,
                    "kind": entry.event.kind(),
                    "at": entry.recorded_at,
                })).collect::<Vec<_>>(),
            });
            return Ok((
                format!(
                    "Run {run_id} is {} ({} children, {} journal entries).",
                    record.state,
                    children.len(),
                    journal.len()
                ),
                value,
            ));
        }
        if let Some(owner) = arguments.get("owner").and_then(Value::as_str) {
            let records = self.runtime.list_by_owner(owner, limit).await?;
            return Ok((
                format!("{} runs for owner {owner}.", records.len()),
                json!({ "runs": records }),
            ));
        }
        let live = self.runtime.list_live().await?;
        let snapshot = self.runtime.snapshot();
        Ok((
            format!(
                "{} live subagent run(s) of a {}-concurrency limit; {} presets, {} roles, {} strategies registered.",
                live.len(),
                snapshot.concurrency_limit,
                snapshot.presets,
                snapshot.roles,
                snapshot.strategies
            ),
            json!({ "live": live, "snapshot": snapshot }),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SubagentsConfig;
    use crate::events::InMemoryEventSink;
    use crate::runtime::test_support::ScriptedExecutor;
    use crate::store::InMemorySubagentStore;
    use std::sync::Arc;

    fn runtime() -> Arc<SubagentRuntime> {
        SubagentRuntime::new(
            SubagentsConfig::default(),
            Arc::new(InMemorySubagentStore::new()),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(ScriptedExecutor::new(vec![], 0)),
        )
        .unwrap()
    }

    #[test]
    fn the_schema_names_only_registered_contributions() {
        let runtime = runtime();
        let tool = DelegateTaskTool::new(runtime.clone());
        let spec = tool.spec();
        assert_eq!(spec.name, "delegate_task");
        assert_eq!(spec.risk, RiskLevel::Mutating);
        let preset_enum = spec.input_schema["properties"]["preset"]["enum"]
            .as_array()
            .unwrap();
        assert!(preset_enum.iter().any(|p| p == "deep-research"));
        assert_eq!(spec.input_schema["required"][0], "goal");

        let lister = ListSubagentsTool::new(runtime);
        assert_eq!(lister.spec().risk, RiskLevel::ReadOnly);
    }

    #[test]
    fn parsing_maps_the_tool_call_onto_the_request() {
        let arguments = json!({
            "goal": "research the fix",
            "context": "the bug is #12",
            "preset": "deep-research",
            "role": "researcher",
            "toolsets": ["fs"],
            "output_schema": {"type": "object"},
            "group": "batch-1",
            "max_steps": 40,
            "timeout_secs": 120,
            "subgoals": ["a", "b"],
        });
        let request = DelegateTaskTool::parse_request(&arguments).unwrap();
        assert_eq!(request.goal, "research the fix");
        assert_eq!(request.preset.as_deref(), Some("deep-research"));
        assert_eq!(request.toolsets, vec!["fs".to_string()]);
        assert_eq!(request.group.as_deref(), Some("batch-1"));
        assert_eq!(request.budget.max_steps, Some(40));
        assert_eq!(request.parameters["subgoals"], json!(["a", "b"]));

        let error = DelegateTaskTool::parse_request(&json!({})).expect_err("a goal is required");
        assert!(error.to_string().contains("'goal'"), "{error}");
    }

    #[tokio::test]
    async fn delegate_spawns_and_reports_the_run_id() {
        let runtime = runtime();
        let tool = DelegateTaskTool::new(runtime.clone());
        let output = tool
            .execute(&json!({"goal": "answer me", "preset": "quick-research"}))
            .await;
        assert!(!output.is_error, "{:?}", output.content);
        let run_id = output.structured.unwrap()["runs"][0]["run_id"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(output.content.contains(&run_id));

        // The spawned run is collectable through the runtime.
        let record = runtime.store().get(&run_id).await.unwrap().unwrap();
        assert_eq!(record.preset.as_deref(), Some("quick-research"));
    }

    #[tokio::test]
    async fn a_batch_spawn_reports_per_slot() {
        let runtime = runtime();
        let tool = DelegateTaskTool::new(runtime);
        let output = tool
            .execute(&json!({
                "goal": "fan out",
                "tasks": [{"goal": "a"}, {"goal": "b"}],
                "group": "g1",
            }))
            .await;
        assert!(!output.is_error);
        let structured = output.structured.unwrap();
        let runs = structured["runs"].as_array().unwrap();
        assert_eq!(runs.len(), 2);
        assert!(runs[0]["run_id"].is_string());
        assert!(output.content.contains("Subagent started"));
    }

    #[tokio::test]
    async fn list_subagents_reports_live_and_per_run_views() {
        let runtime = runtime();
        let delegate = DelegateTaskTool::new(runtime.clone());
        let output = delegate.execute(&json!({"goal": "to inspect"})).await;
        let run_id = output.structured.unwrap()["runs"][0]["run_id"]
            .as_str()
            .unwrap()
            .to_string();

        let lister = ListSubagentsTool::new(runtime);
        let live = lister.execute(&json!({})).await;
        assert!(
            live.content.contains("live subagent run(s)"),
            "{}",
            live.content
        );

        let per_run = lister.execute(&json!({ "run_id": run_id })).await;
        assert!(
            per_run.content.contains("children, "),
            "{}",
            per_run.content
        );

        let missing = lister.execute(&json!({ "run_id": "nope" })).await;
        assert!(missing.is_error);
    }
}
