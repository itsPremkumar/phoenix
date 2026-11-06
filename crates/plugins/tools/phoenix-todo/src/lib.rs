//! Session todo list (phoenix.todo).
//!
//! The model owns one whole-list snapshot per session. A write replaces the
//! previous list, so entries carry no identity: a short imperative line and a
//! three-state lifecycle are the entire vocabulary. State is process-local in
//! this crate; the durable mirror is the todo/write session event the host
//! appends, which is what replay and the UI read.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSource, ToolSpec};
use phoenix_plugin_sdk::{
    PhoenixPlugin, PhoenixTool, PhoenixToolContext, PluginCategory, PluginContext, PluginManifest,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

/// The tool name.
pub const TODO_WRITE_TOOL: &str = "todo_write";
/// The service name.
pub const TODO_SERVICE: &str = "todo.store";
/// The scope key used when the host supplies no thread identity.
pub const UNBOUND_SCOPE: &str = "session:unbound";
/// The most entries one snapshot may hold.
pub const MAX_ITEMS: usize = 50;
/// The longest permitted entry line, in characters.
pub const MAX_CONTENT_CHARS: usize = 160;

/// Lifecycle state of one entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    /// Not started.
    Pending,
    /// Being worked now. Parallel work may mark several.
    InProgress,
    /// Done.
    Completed,
}

/// One list entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItem {
    /// A short imperative line.
    pub content: String,
    /// Lifecycle state.
    pub status: TodoStatus,
}

/// Why a write was refused.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TodoError {
    /// The list was empty or too long.
    #[error("a todo list must hold between 1 and {MAX_ITEMS} entries")]
    Count,
    /// An entry line was empty or too long.
    #[error("todo entry {index} must be 1..={MAX_CONTENT_CHARS} characters")]
    Content {
        /// Zero-based position in the submitted list.
        index: usize,
    },
}

/// The per-session store. Process-local; the durable record is the event.
#[derive(Debug, Default)]
pub struct TodoStore {
    lists: Mutex<HashMap<String, Vec<TodoItem>>>,
}

impl TodoStore {
    /// Build an empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replace one session list and return the stored snapshot.
    pub fn replace(
        &self,
        scope: impl Into<String>,
        items: Vec<TodoItem>,
    ) -> Result<Vec<TodoItem>, TodoError> {
        if items.is_empty() || items.len() > MAX_ITEMS {
            return Err(TodoError::Count);
        }
        for (index, item) in items.iter().enumerate() {
            let trimmed = item.content.trim();
            if trimmed.is_empty() || trimmed.chars().count() > MAX_CONTENT_CHARS {
                return Err(TodoError::Content { index });
            }
        }
        let items: Vec<TodoItem> = items
            .into_iter()
            .map(|item| TodoItem {
                content: item.content.trim().to_string(),
                status: item.status,
            })
            .collect();
        let mut lists = self.lists.lock().unwrap_or_else(|error| error.into_inner());
        lists.insert(scope.into(), items.clone());
        Ok(items)
    }

    /// Read one session list.
    pub fn get(&self, scope: &str) -> Vec<TodoItem> {
        self.lists
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(scope)
            .cloned()
            .unwrap_or_default()
    }

    /// Forget one session list.
    pub fn clear(&self, scope: &str) {
        self.lists
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(scope);
    }
}

/// Counts for the structured result and the UI header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoCounts {
    /// Entries not started.
    pub pending: usize,
    /// Entries in progress.
    pub in_progress: usize,
    /// Entries completed.
    pub completed: usize,
}

impl TodoCounts {
    /// Count a snapshot.
    pub fn of(items: &[TodoItem]) -> Self {
        let mut counts = Self {
            pending: 0,
            in_progress: 0,
            completed: 0,
        };
        for item in items {
            match item.status {
                TodoStatus::Pending => counts.pending += 1,
                TodoStatus::InProgress => counts.in_progress += 1,
                TodoStatus::Completed => counts.completed += 1,
            }
        }
        counts
    }
}

fn render(items: &[TodoItem]) -> String {
    let mut out = String::from("Todo list\n");
    for item in items {
        let marker = match item.status {
            TodoStatus::Pending => "[ ]",
            TodoStatus::InProgress => "[~]",
            TodoStatus::Completed => "[x]",
        };
        out.push_str(marker);
        out.push(' ');
        out.push_str(&item.content);
        out.push('\n');
    }
    out
}

/// The model-facing tool.
pub struct TodoWriteTool {
    store: Arc<TodoStore>,
}

impl TodoWriteTool {
    /// Build the tool over the shared store.
    pub fn new(store: Arc<TodoStore>) -> Self {
        Self { store }
    }

    fn spec() -> ToolSpec {
        ToolSpec::new(
            TODO_WRITE_TOOL,
            "Replace this session's todo list and show the checklist. Use it to plan multi-step work: one short imperative line per task, status pending, in_progress or completed. The whole list is replaced on every call.",
            json!({
                "type": "object",
                "properties": {
                    "todos": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": MAX_ITEMS,
                        "items": {
                            "type": "object",
                            "properties": {
                                "content": {
                                    "type": "string",
                                    "minLength": 1,
                                    "maxLength": MAX_CONTENT_CHARS
                                },
                                "status": {
                                    "type": "string",
                                    "enum": ["pending", "in_progress", "completed"]
                                }
                            },
                            "required": ["content", "status"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["todos"],
                "additionalProperties": false
            }),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(10_000)
        .with_max_output_bytes(64 * 1024)
        .with_categories(&["planning", "session"])
        .with_idempotent(true)
        .with_source(ToolSource::Plugin {
            plugin: TodoPlugin::ID.to_string(),
        })
    }

    /// The scope key for one invocation. Identity comes from the host, never arguments.
    pub fn scope_for(context: &PhoenixToolContext) -> String {
        context
            .thread_id
            .map(|thread| thread.to_string())
            .unwrap_or_else(|| UNBOUND_SCOPE.to_string())
    }
}

#[async_trait]
impl PhoenixTool for TodoWriteTool {
    fn plugin_id(&self) -> &str {
        TodoPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        Self::spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        self.execute_with_context(arguments, &PhoenixToolContext::default())
            .await
    }

    async fn execute_with_context(
        &self,
        arguments: &Value,
        context: &PhoenixToolContext,
    ) -> ToolOutput {
        let Some(raw_items) = arguments.get("todos").and_then(Value::as_array) else {
            return ToolOutput::error("todos must be an array of {content, status} entries");
        };
        let mut items = Vec::with_capacity(raw_items.len());
        for raw in raw_items {
            let Some(content) = raw.get("content").and_then(Value::as_str) else {
                return ToolOutput::error("every todo needs a string content");
            };
            let status = match raw.get("status").and_then(Value::as_str) {
                Some("pending") => TodoStatus::Pending,
                Some("in_progress") => TodoStatus::InProgress,
                Some("completed") => TodoStatus::Completed,
                _ => {
                    return ToolOutput::error(
                        "status must be one of pending, in_progress, completed",
                    )
                }
            };
            items.push(TodoItem {
                content: content.to_string(),
                status,
            });
        }
        let scope = Self::scope_for(context);
        match self.store.replace(scope, items) {
            Ok(stored) => {
                let counts = TodoCounts::of(&stored);
                ToolOutput::ok(render(&stored)).with_structured(json!({
                    "todos": stored,
                    "counts": counts,
                }))
            }
            Err(error) => ToolOutput::error(error.to_string()),
        }
    }
}

/// The plugin (phoenix.todo).
pub struct TodoPlugin {
    manifest: PluginManifest,
    store: Arc<TodoStore>,
}

impl TodoPlugin {
    /// The plugin identity.
    pub const ID: &'static str = "phoenix.todo";

    /// Build the plugin.
    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "todo"));
        manifest
            .capabilities
            .extend(["session.todo".to_string(), "tool.todo_write".to_string()]);
        manifest.requested_permissions.extend([
            "services.register".to_string(),
            "tools.register".to_string(),
        ]);
        Self {
            manifest,
            store: Arc::new(TodoStore::new()),
        }
    }

    /// The shared store, for host-side readers.
    pub fn store(&self) -> Arc<TodoStore> {
        self.store.clone()
    }
}

impl Default for TodoPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PhoenixPlugin for TodoPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(TODO_SERVICE, self.store.clone())
            .map_err(|error| error.to_string())?;
        context
            .register_tool(Arc::new(TodoWriteTool::new(self.store.clone())))
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn tool() -> (Arc<TodoStore>, TodoWriteTool) {
        let store = Arc::new(TodoStore::new());
        let tool = TodoWriteTool::new(store.clone());
        (store, tool)
    }

    #[tokio::test]
    async fn writing_replaces_the_whole_list() {
        let (store, tool) = tool();
        let first = json!({"todos": [
            {"content": "read the file", "status": "completed"},
            {"content": "patch it", "status": "in_progress"}
        ]});
        let output = tool.execute(&first).await;
        assert!(!output.is_error);
        assert!(output.content.contains("[x] read the file"));
        let second = json!({"todos": [{"content": "ship it", "status": "pending"}]});
        tool.execute(&second).await;
        assert_eq!(store.get(UNBOUND_SCOPE).len(), 1);
    }

    #[tokio::test]
    async fn invalid_status_and_empty_lists_are_refused() {
        let (_store, tool) = tool();
        let bad_status = json!({"todos": [{"content": "x", "status": "done"}]});
        assert!(tool.execute(&bad_status).await.is_error);
        let empty = json!({"todos": []});
        assert!(tool.execute(&empty).await.is_error);
    }

    #[tokio::test]
    async fn long_entries_are_refused_with_the_index() {
        let (_store, tool) = tool();
        let long = "x".repeat(MAX_CONTENT_CHARS + 1);
        let arguments = json!({"todos": [{"content": long, "status": "pending"}]});
        let output = tool.execute(&arguments).await;
        assert!(output.is_error);
        assert!(output.content.contains("todo entry 0"));
    }

    #[tokio::test]
    async fn the_scope_comes_from_the_host_identity() {
        let (store, tool) = tool();
        let context = PhoenixToolContext {
            thread_id: Some(phoenix_core::ThreadId::new()),
            ..PhoenixToolContext::default()
        };
        tool.execute_with_context(
            &json!({"todos": [{"content": "a", "status": "pending"}]}),
            &context,
        )
        .await;
        let scope = TodoWriteTool::scope_for(&context);
        assert_eq!(store.get(&scope).len(), 1);
        assert_ne!(scope, UNBOUND_SCOPE);
    }

    #[tokio::test]
    async fn the_plugin_registers_tool_and_service() {
        let plugin = TodoPlugin::new();
        let mut grants = BTreeSet::new();
        grants.insert("services.register".to_string());
        grants.insert("tools.register".to_string());
        let context = PluginContext::for_test(TodoPlugin::ID, grants);
        plugin.activate(context.clone()).await.unwrap();
        assert!(context.tool_names().contains(&TODO_WRITE_TOOL.to_string()));
        assert!(plugin.store().get(UNBOUND_SCOPE).is_empty());
    }
}
