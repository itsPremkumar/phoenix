//! Protocol-neutral contracts for MCP tasks that outlive one tool call.
//!
//! Drivers adapt a configured remote task protocol to these normalized states.
//! The API/storage layers own durability, leases, polling, cancellation retries,
//! and delivery; a driver only performs one remote operation at a time.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// Normalized task states surfaced to Phoenix clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpTaskStatus {
    /// Submission was accepted; the remote worker has not reported progress.
    Submitted,
    /// The remote worker is executing the task.
    Working,
    /// The remote worker requires user or operator input.
    InputRequired,
    /// The remote worker returned a result.
    Completed,
    /// The remote worker reported a terminal failure.
    Failed,
    /// The remote worker confirmed cancellation.
    Cancelled,
}

impl McpTaskStatus {
    /// Whether this state should continue to be polled.
    pub fn is_pollable(self) -> bool {
        matches!(self, Self::Submitted | Self::Working)
    }

    /// Whether this state ends the remote task lifecycle.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    /// Whether a client should surface this state for attention.
    pub fn needs_attention(self) -> bool {
        self == Self::InputRequired || self.is_terminal()
    }
}

/// One normalized status returned by a task driver.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpTaskSnapshot {
    pub status: McpTaskStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_preview: Option<String>,
    #[serde(default)]
    pub result_truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_artifact: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_required: Option<Value>,
    /// Driver's suggested delay before the next poll. Must be finite and > 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll_after_seconds: Option<f64>,
}

impl McpTaskSnapshot {
    /// Validate invariants shared by every protocol-specific driver.
    pub fn validate(&self) -> Result<(), String> {
        if self.status == McpTaskStatus::InputRequired && self.input_required.is_none() {
            return Err("input_required status requires an input_required payload".into());
        }
        if let Some(delay) = self.poll_after_seconds {
            if !delay.is_finite() || delay <= 0.0 {
                return Err("poll_after_seconds must be a finite positive number".into());
            }
        }
        Ok(())
    }
}

/// The durable identity needed to poll or cancel a remote task after its parent
/// agent run has ended. Implementations must treat `user_id` and `thread_id` as
/// trusted values stamped by Phoenix, never as remote tool arguments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpTaskReference {
    pub local_task_id: String,
    pub user_id: String,
    pub thread_id: String,
    pub server_name: String,
    pub remote_task_id: String,
    #[serde(default)]
    pub driver_data: Value,
}

/// An agent tool's request to start remote work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpTaskSubmitRequest {
    pub user_id: String,
    pub thread_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    pub server_name: String,
    pub task_name: String,
    pub arguments: Value,
    #[serde(default)]
    pub driver_data: Value,
}

/// Remote handle and initial state returned by a successful submission.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpTaskSubmission {
    pub remote_task_id: String,
    pub snapshot: McpTaskSnapshot,
    #[serde(default)]
    pub driver_data: Value,
}

/// Protocol adapter used by the durable task service.
#[async_trait]
pub trait McpTaskDriver: Send + Sync {
    /// Submit remote work and return its stable remote handle.
    async fn submit(&self, request: &McpTaskSubmitRequest) -> Result<McpTaskSubmission, String>;

    /// Read the current status of a persisted remote handle.
    async fn get_status(&self, task: &McpTaskReference) -> Result<McpTaskSnapshot, String>;

    /// Request cancellation and return the remote task's resulting state.
    async fn cancel(&self, task: &McpTaskReference) -> Result<McpTaskSnapshot, String>;
}

/// Process-local registry of protocol-specific task drivers.
///
/// The registry itself contains no task state. Persist task references and
/// snapshots in Phoenix's selected durable database so worker replacement and
/// process restart do not depend on this map.
#[derive(Default, Clone)]
pub struct McpTaskDriverRegistry {
    drivers: Arc<RwLock<HashMap<String, Arc<dyn McpTaskDriver>>>>,
}

impl McpTaskDriverRegistry {
    /// Create an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a driver under a stable, non-empty name.
    pub async fn register(
        &self,
        name: impl Into<String>,
        driver: Arc<dyn McpTaskDriver>,
    ) -> Result<(), String> {
        let name = name.into();
        if name.trim().is_empty() || name.len() > 128 {
            return Err("MCP task driver name must contain 1 to 128 bytes".into());
        }
        let mut drivers = self.drivers.write().await;
        if drivers.contains_key(&name) {
            return Err(format!("MCP task driver `{name}` is already registered"));
        }
        drivers.insert(name, driver);
        Ok(())
    }

    /// Resolve one configured driver.
    pub async fn get(&self, name: &str) -> Option<Arc<dyn McpTaskDriver>> {
        self.drivers.read().await.get(name).cloned()
    }

    /// Return the registered driver names in stable order.
    pub async fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = self.drivers.read().await.keys().cloned().collect();
        names.sort();
        names
    }
}
