//! Subagent control plane (phoenix.subagent.control).
//!
//! Delegation creates children; control is a different job. This crate owns the
//! visible roster, the delivery queue, and interruption. A child id is stable, a
//! stopped child refuses new messages, and every tool answers with the current
//! record rather than an optimistic verdict.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use phoenix_core::{RiskLevel, ToolOutput, ToolSource, ToolSpec};
use phoenix_plugin_sdk::{
    PhoenixPlugin, PhoenixTool, PluginCategory, PluginContext, PluginManifest,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

/// The service name.
pub const CATALOG_SERVICE: &str = "subagents.catalog";
/// The list tool.
pub const LIST_TOOL: &str = "list_agents";
/// The send tool.
pub const SEND_TOOL: &str = "send_message";
/// The interrupt tool.
pub const INTERRUPT_TOOL: &str = "interrupt_agent";

/// An agent identity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AgentId(String);

impl AgentId {
    /// Mint an id.
    pub fn mint() -> Self {
        let hex: String = uuid::Uuid::new_v4()
            .simple()
            .to_string()
            .chars()
            .take(12)
            .collect();
        Self(format!("agent-{hex}"))
    }

    /// As a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for AgentId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// What a child is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    /// Working on a turn.
    Running,
    /// Finished a turn and is available for follow-up.
    Idle,
    /// Not currently working; a message starts a new turn.
    Inactive,
    /// Permanently stopped; it accepts nothing further.
    Stopped,
}

impl AgentStatus {
    /// Whether a message may be delivered.
    pub fn accepts_messages(self) -> bool {
        !matches!(self, Self::Stopped)
    }
}

/// One child as a caller sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentRecord {
    /// Child id.
    pub id: String,
    /// Short label.
    pub label: String,
    /// Parent id, when the child was spawned by another child.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Current state.
    pub status: AgentStatus,
    /// Creation time.
    pub created_at_ms: u64,
    /// Last state change.
    pub last_activity_ms: u64,
    /// Messages waiting.
    pub queued_messages: usize,
}

/// One queued message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentMessage {
    /// Message id.
    pub id: String,
    /// Sender, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Text.
    pub text: String,
    /// Queue time.
    pub queued_at_ms: u64,
}

/// Why a control operation failed.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ControlError {
    /// No child owns that id.
    #[error("agent {0} is unknown")]
    Unknown(String),
    /// The child is stopped.
    #[error("agent {0} is stopped and accepts no further messages")]
    Stopped(String),
    /// The message was empty.
    #[error("message text is empty")]
    Empty,
}

#[derive(Debug)]
struct Entry {
    record: AgentRecord,
    inbox: VecDeque<AgentMessage>,
}

/// The roster and delivery queue.
#[derive(Debug, Default)]
pub struct AgentCatalog {
    entries: Mutex<BTreeMap<String, Entry>>,
}

impl AgentCatalog {
    /// Build an empty catalog.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a child and return its id.
    pub fn register(&self, label: impl Into<String>, parent: Option<&str>) -> AgentId {
        let id = AgentId::mint();
        let now = now_ms();
        let record = AgentRecord {
            id: id.to_string(),
            label: label.into(),
            parent: parent.map(str::to_string),
            status: AgentStatus::Running,
            created_at_ms: now,
            last_activity_ms: now,
            queued_messages: 0,
        };
        self.entries
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(
                id.to_string(),
                Entry {
                    record,
                    inbox: VecDeque::new(),
                },
            );
        id
    }

    /// Change a child's state.
    pub fn set_status(&self, id: &str, status: AgentStatus) -> Result<AgentRecord, ControlError> {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let entry = entries
            .get_mut(id)
            .ok_or_else(|| ControlError::Unknown(id.to_string()))?;
        if entry.record.status == AgentStatus::Stopped {
            return Err(ControlError::Stopped(id.to_string()));
        }
        entry.record.status = status;
        entry.record.last_activity_ms = now_ms();
        Ok(entry.record.clone())
    }

    /// One child.
    pub fn record(&self, id: &str) -> Result<AgentRecord, ControlError> {
        let entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        entries
            .get(id)
            .map(|entry| entry.record.clone())
            .ok_or_else(|| ControlError::Unknown(id.to_string()))
    }

    /// Children of one parent, or the roots when parent is None.
    pub fn children(&self, parent: Option<&str>) -> Vec<AgentRecord> {
        let entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut records: Vec<AgentRecord> = entries
            .values()
            .filter(|entry| entry.record.parent.as_deref() == parent)
            .map(|entry| entry.record.clone())
            .collect();
        records.sort_by_key(|record| record.created_at_ms);
        records
    }

    /// Every descendant of one child, breadth first.
    pub fn descendants(&self, id: &str) -> Vec<AgentRecord> {
        let entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut out = Vec::new();
        let mut frontier = vec![id.to_string()];
        while let Some(current) = frontier.pop() {
            for entry in entries.values() {
                if entry.record.parent.as_deref() == Some(current.as_str()) {
                    out.push(entry.record.clone());
                    frontier.push(entry.record.id.clone());
                }
            }
        }
        out
    }

    /// Queue a message for a child.
    pub fn send(&self, id: &str, from: Option<&str>, text: &str) -> Result<(), ControlError> {
        if text.trim().is_empty() {
            return Err(ControlError::Empty);
        }
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let entry = entries
            .get_mut(id)
            .ok_or_else(|| ControlError::Unknown(id.to_string()))?;
        if !entry.record.status.accepts_messages() {
            return Err(ControlError::Stopped(id.to_string()));
        }
        entry.inbox.push_back(AgentMessage {
            id: format!("msg-{}", entry.inbox.len() + 1),
            from: from.map(str::to_string),
            text: text.to_string(),
            queued_at_ms: now_ms(),
        });
        entry.record.queued_messages = entry.inbox.len();
        entry.record.last_activity_ms = now_ms();
        Ok(())
    }

    /// Drain a child's queued messages.
    pub fn drain(&self, id: &str) -> Result<Vec<AgentMessage>, ControlError> {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let entry = entries
            .get_mut(id)
            .ok_or_else(|| ControlError::Unknown(id.to_string()))?;
        let drained: Vec<AgentMessage> = entry.inbox.drain(..).collect();
        entry.record.queued_messages = 0;
        Ok(drained)
    }

    /// Ask a child to stop working. It becomes inactive, not stopped.
    pub fn interrupt(&self, id: &str) -> Result<AgentRecord, ControlError> {
        self.set_status(id, AgentStatus::Inactive)
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

/// The list tool.
pub struct ListAgentsTool {
    catalog: std::sync::Arc<AgentCatalog>,
}

impl ListAgentsTool {
    /// Build the tool.
    pub fn new(catalog: std::sync::Arc<AgentCatalog>) -> Self {
        Self { catalog }
    }

    fn spec() -> ToolSpec {
        ToolSpec::new(
            LIST_TOOL,
            "List delegated agents: the roots, or the children of one agent when parent is given.",
            json!({
                "type": "object",
                "properties": {"parent": {"type": "string"}},
                "additionalProperties": false
            }),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(10_000)
        .with_categories(&["agents"])
        .with_idempotent(true)
        .with_source(ToolSource::Plugin {
            plugin: SubagentControlPlugin::ID.to_string(),
        })
    }
}

#[async_trait::async_trait]
impl PhoenixTool for ListAgentsTool {
    fn plugin_id(&self) -> &str {
        SubagentControlPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        Self::spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let parent = arguments.get("parent").and_then(Value::as_str);
        let agents = self.catalog.children(parent);
        let mut content = format!("{} agent(s)", agents.len());
        for agent in &agents {
            content.push_str(&format!(
                "\n- {} [{}] {} ({} queued)",
                agent.id,
                agent.label,
                agent.status_word(),
                agent.queued_messages
            ));
        }
        ToolOutput::ok(content)
            .with_structured(serde_json::to_value(&agents).unwrap_or(Value::Null))
    }
}

impl AgentStatus {
    fn word(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Idle => "idle",
            Self::Inactive => "inactive",
            Self::Stopped => "stopped",
        }
    }
}

impl AgentRecord {
    fn status_word(&self) -> &'static str {
        self.status.word()
    }
}

/// The send tool.
pub struct SendMessageTool {
    catalog: std::sync::Arc<AgentCatalog>,
}

impl SendMessageTool {
    /// Build the tool.
    pub fn new(catalog: std::sync::Arc<AgentCatalog>) -> Self {
        Self { catalog }
    }

    fn spec() -> ToolSpec {
        ToolSpec::new(
            SEND_TOOL,
            "Send a message to a delegated agent. An idle or inactive agent starts a new turn with it; a stopped agent refuses it.",
            json!({
                "type": "object",
                "properties": {
                    "agent_id": {"type": "string"},
                    "message": {"type": "string", "minLength": 1}
                },
                "required": ["agent_id", "message"],
                "additionalProperties": false
            }),
            RiskLevel::Mutating,
        )
        .with_timeout_ms(10_000)
        .with_categories(&["agents"])
        .with_idempotent(false)
        .with_source(ToolSource::Plugin {
            plugin: SubagentControlPlugin::ID.to_string(),
        })
    }
}

#[async_trait::async_trait]
impl PhoenixTool for SendMessageTool {
    fn plugin_id(&self) -> &str {
        SubagentControlPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        Self::spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let Some(agent_id) = arguments.get("agent_id").and_then(Value::as_str) else {
            return ToolOutput::error("agent_id is required");
        };
        let Some(message) = arguments.get("message").and_then(Value::as_str) else {
            return ToolOutput::error("message is required");
        };
        match self.catalog.send(agent_id, None, message) {
            Ok(()) => ToolOutput::ok(format!("message queued for {agent_id}")),
            Err(error) => ToolOutput::error(error.to_string()),
        }
    }
}

/// The interrupt tool.
pub struct InterruptAgentTool {
    catalog: std::sync::Arc<AgentCatalog>,
}

impl InterruptAgentTool {
    /// Build the tool.
    pub fn new(catalog: std::sync::Arc<AgentCatalog>) -> Self {
        Self { catalog }
    }

    fn spec() -> ToolSpec {
        ToolSpec::new(
            INTERRUPT_TOOL,
            "Stop an agent's current work. The agent becomes inactive and can still receive a follow-up message.",
            json!({
                "type": "object",
                "properties": {"agent_id": {"type": "string"}},
                "required": ["agent_id"],
                "additionalProperties": false
            }),
            RiskLevel::Mutating,
        )
        .with_timeout_ms(10_000)
        .with_categories(&["agents"])
        .with_idempotent(false)
        .with_source(ToolSource::Plugin {
            plugin: SubagentControlPlugin::ID.to_string(),
        })
    }
}

#[async_trait::async_trait]
impl PhoenixTool for InterruptAgentTool {
    fn plugin_id(&self) -> &str {
        SubagentControlPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        Self::spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let Some(agent_id) = arguments.get("agent_id").and_then(Value::as_str) else {
            return ToolOutput::error("agent_id is required");
        };
        match self.catalog.interrupt(agent_id) {
            Ok(record) => ToolOutput::ok(format!("{} is {}", record.id, record.status_word()))
                .with_structured(serde_json::to_value(&record).unwrap_or(Value::Null)),
            Err(error) => ToolOutput::error(error.to_string()),
        }
    }
}

/// The plugin (phoenix.subagent.control).
pub struct SubagentControlPlugin {
    manifest: PluginManifest,
    catalog: std::sync::Arc<AgentCatalog>,
}

impl SubagentControlPlugin {
    /// The plugin identity.
    pub const ID: &'static str = "phoenix.subagent.control";

    /// Build the plugin.
    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("delegation", "control"));
        manifest.capabilities.extend([
            "subagent.roster".to_string(),
            "subagent.message".to_string(),
            "subagent.interrupt".to_string(),
        ]);
        manifest.requested_permissions.extend([
            "services.register".to_string(),
            "tools.register".to_string(),
        ]);
        Self {
            manifest,
            catalog: std::sync::Arc::new(AgentCatalog::new()),
        }
    }

    /// The shared catalog.
    pub fn catalog(&self) -> std::sync::Arc<AgentCatalog> {
        self.catalog.clone()
    }
}

impl Default for SubagentControlPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for SubagentControlPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(CATALOG_SERVICE, self.catalog.clone())
            .map_err(|error| error.to_string())?;
        context
            .register_tool(std::sync::Arc::new(ListAgentsTool::new(
                self.catalog.clone(),
            )))
            .map_err(|error| error.to_string())?;
        context
            .register_tool(std::sync::Arc::new(SendMessageTool::new(
                self.catalog.clone(),
            )))
            .map_err(|error| error.to_string())?;
        context
            .register_tool(std::sync::Arc::new(InterruptAgentTool::new(
                self.catalog.clone(),
            )))
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn children_are_scoped_to_their_parent() {
        let catalog = AgentCatalog::new();
        let root = catalog.register("planner", None);
        let child = catalog.register("worker", Some(root.as_str()));
        assert_eq!(catalog.children(None).len(), 1);
        assert_eq!(catalog.children(Some(root.as_str())).len(), 1);
        assert_eq!(catalog.descendants(root.as_str()).len(), 1);
        assert_eq!(
            catalog.children(Some(root.as_str()))[0].id,
            child.to_string()
        );
    }

    #[test]
    fn messages_queue_and_drain() {
        let catalog = AgentCatalog::new();
        let agent = catalog.register("worker", None);
        catalog.send(agent.as_str(), None, "hello").unwrap();
        catalog.send(agent.as_str(), None, "again").unwrap();
        assert_eq!(catalog.record(agent.as_str()).unwrap().queued_messages, 2);
        let drained = catalog.drain(agent.as_str()).unwrap();
        assert_eq!(drained.len(), 2);
        assert_eq!(catalog.record(agent.as_str()).unwrap().queued_messages, 0);
    }

    #[test]
    fn a_stopped_agent_refuses_messages_and_status_changes() {
        let catalog = AgentCatalog::new();
        let agent = catalog.register("worker", None);
        catalog
            .set_status(agent.as_str(), AgentStatus::Stopped)
            .unwrap();
        assert!(matches!(
            catalog.send(agent.as_str(), None, "x"),
            Err(ControlError::Stopped(_))
        ));
        assert!(matches!(
            catalog.set_status(agent.as_str(), AgentStatus::Idle),
            Err(ControlError::Stopped(_))
        ));
    }

    #[test]
    fn an_interrupt_makes_the_child_inactive_not_stopped() {
        let catalog = AgentCatalog::new();
        let agent = catalog.register("worker", None);
        let record = catalog.interrupt(agent.as_str()).unwrap();
        assert_eq!(record.status, AgentStatus::Inactive);
        assert!(catalog.send(agent.as_str(), None, "follow up").is_ok());
    }

    #[test]
    fn empty_messages_are_refused() {
        let catalog = AgentCatalog::new();
        let agent = catalog.register("worker", None);
        assert!(matches!(
            catalog.send(agent.as_str(), None, "   "),
            Err(ControlError::Empty)
        ));
    }

    #[tokio::test]
    async fn the_plugin_registers_its_tools() {
        let plugin = SubagentControlPlugin::new();
        let mut grants = std::collections::BTreeSet::new();
        grants.insert("services.register".to_string());
        grants.insert("tools.register".to_string());
        let context = PluginContext::for_test(SubagentControlPlugin::ID, grants);
        plugin.activate(context.clone()).await.unwrap();
        let names = context.tool_names();
        for tool in [LIST_TOOL, SEND_TOOL, INTERRUPT_TOOL] {
            assert!(names.contains(&tool.to_string()), "{tool}");
        }
    }

    #[tokio::test]
    async fn an_unknown_agent_is_reported_by_the_tool() {
        let catalog = std::sync::Arc::new(AgentCatalog::new());
        let tool = SendMessageTool::new(catalog);
        let output = tool
            .execute(&json!({"agent_id": "agent-missing", "message": "hi"}))
            .await;
        assert!(output.is_error);
    }
}
