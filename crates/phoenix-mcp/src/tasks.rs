//! Protocol-neutral contracts for MCP tasks that outlive one tool call.
//!
//! Drivers adapt a configured remote task protocol to these normalized states.
//! The API/storage layers own durability, leases, polling, cancellation retries,
//! and delivery; a driver only performs one remote operation at a time.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;
use tokio::sync::RwLock;
use phoenix_storage_surrealdb::McpTaskRow;

pub mod service;

/// Observed terminal and non-terminal status of a Phoenix notification run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpTaskNotificationRun {
    pub status: String,
    pub error: Option<String>,
}

/// Admission result for a terminal MCP-task notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpTaskNotificationDispatchError {
    /// A permanent contract/authorization problem that cannot succeed on retry.
    Permanent(String),
    /// The service is temporarily unable to admit the Agent run.
    Retryable(String),
    /// Run capacity is temporarily exhausted; defer without spending an attempt.
    Capacity(String),
}

/// Phoenix host adapter for launching and observing notification Agent runs.
#[async_trait]
pub trait McpTaskNotificationRuntime: Send + Sync {
    async fn dispatch(
        &self,
        task: &McpTaskRow,
        dispatch_attempt: u32,
    ) -> Result<String, McpTaskNotificationDispatchError>;

    async fn observe(
        &self,
        owner_id: &str,
        run_id: &str,
    ) -> Result<Option<McpTaskNotificationRun>, String>;
}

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
        matches!(self, Self::Submitted | Self::Working | Self::InputRequired)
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

impl McpTaskReference {
    /// Reject malformed persisted identities before a driver can make a remote call.
    pub fn validate(&self) -> Result<(), String> {
        for (field, value, limit) in [
            ("local_task_id", self.local_task_id.as_str(), 256),
            ("user_id", self.user_id.as_str(), 256),
            ("thread_id", self.thread_id.as_str(), 256),
            ("server_name", self.server_name.as_str(), 256),
            ("remote_task_id", self.remote_task_id.as_str(), 1024),
        ] {
            if value.trim().is_empty() || value.len() > limit {
                return Err(format!("MCP task {field} must contain 1 to {limit} bytes"));
            }
        }
        Ok(())
    }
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

impl McpTaskSubmitRequest {
    /// Validate the identity and payload before a driver performs remote work.
    pub fn validate(&self) -> Result<(), String> {
        for (field, value, limit) in [
            ("user_id", self.user_id.as_str(), 256),
            ("thread_id", self.thread_id.as_str(), 256),
            ("server_name", self.server_name.as_str(), 256),
            ("task_name", self.task_name.as_str(), 256),
        ] {
            if value.trim().is_empty() || value.len() > limit {
                return Err(format!("MCP task {field} must contain 1 to {limit} bytes"));
            }
        }
        if !self.arguments.is_object() {
            return Err("MCP task arguments must be a JSON object".into());
        }
        Ok(())
    }
}

/// Remote handle and initial state returned by a successful submission.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpTaskSubmission {
    pub remote_task_id: String,
    pub snapshot: McpTaskSnapshot,
    #[serde(default)]
    pub driver_data: Value,
}

impl McpTaskSubmission {
    /// Validate the remote handle and initial state before persistence.
    pub fn validate(&self) -> Result<(), String> {
        if self.remote_task_id.trim().is_empty() || self.remote_task_id.chars().count() > 255 {
            return Err("MCP remote task id must contain 1 to 255 characters".into());
        }
        self.snapshot.validate()
    }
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

    /// Configured remote status tool name, when the driver uses ordinary MCP tools.
    fn poll_tool_name(&self) -> Option<String> {
        None
    }

    /// Configured remote cancel tool name, when cancellation is supported.
    fn cancel_tool_name(&self) -> Option<String> {
        None
    }

    /// Configured remote submit tool name, when the driver exposes one.
    fn submit_tool_name(&self) -> Option<String> {
        None
    }
}

/// Host-controlled caller for ordinary MCP task tools.
///
/// Phoenix supplies this through its normal MCP policy and metering path; task drivers must
/// not create an alternate client path that bypasses those controls.
#[async_trait]
pub trait McpTaskToolCaller: Send + Sync {
    async fn call_json(&self, server: &str, tool: &str, arguments: Value) -> Result<Value, String>;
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
        if name.trim().is_empty() || name != name.trim() || name.len() > 128 {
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

/// The ordinary MCP task-tool contract: one tool to submit work and two tools
/// that accept `{ "task_id": "..." }` for status and cancellation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrdinaryMcpTaskToolset {
    pub submit_tool: String,
    pub status_tool: String,
    pub cancel_tool: String,
}

impl OrdinaryMcpTaskToolset {
    /// Validate configured names before the task capability is advertised.
    pub fn validate(&self) -> Result<(), String> {
        let names = [&self.submit_tool, &self.status_tool, &self.cancel_tool];
        if names.iter().any(|name| {
            let name = name.as_str();
            name.trim().is_empty() || name != name.trim() || name.len() > 256
        }) {
            return Err("MCP task tool names must contain 1 to 256 bytes".into());
        }
        if self.submit_tool == self.status_tool
            || self.submit_tool == self.cancel_tool
            || self.status_tool == self.cancel_tool
        {
            return Err("MCP task submit, status and cancel tools must be distinct".into());
        }
        Ok(())
    }
}

/// Adapter for servers that expose task submit/status/cancel as ordinary MCP
/// tools rather than using an experimental transport-level task protocol.
pub struct OrdinaryMcpTaskDriver {
    registry: Arc<super::McpRegistry>,
    server_name: String,
    tools: OrdinaryMcpTaskToolset,
    caller: Option<Arc<dyn McpTaskToolCaller>>,
}

impl OrdinaryMcpTaskDriver {
    /// Bind one configured three-tool contract to a running MCP registry.
    pub fn new(
        registry: Arc<super::McpRegistry>,
        server_name: impl Into<String>,
        tools: OrdinaryMcpTaskToolset,
    ) -> Result<Self, String> {
        tools.validate()?;
        let server_name = server_name.into();
        if server_name.trim().is_empty()
            || server_name != server_name.trim()
            || server_name.len() > 256
        {
            return Err("MCP task server name must contain 1 to 256 bytes".into());
        }
        Ok(Self {
            registry,
            server_name,
            tools,
            caller: None,
        })
    }

    /// Route task tools through the host's trust, spend and audit controls.
    pub fn with_caller(mut self, caller: Arc<dyn McpTaskToolCaller>) -> Self {
        self.caller = Some(caller);
        self
    }

    async fn call_json(&self, tool: &str, arguments: Value) -> Result<Value, String> {
        if let Some(caller) = self.caller.as_ref() {
            return caller.call_json(&self.server_name, tool, arguments).await;
        }
        let response = self
            .registry
            .call(&self.server_name, tool, arguments)
            .await
            .map_err(|error| format!("MCP task tool `{tool}` failed: {error}"))?;
        if response.is_error {
            let message = response
                .content
                .iter()
                .map(|content| content.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            return Err(format!(
                "MCP task tool `{tool}` returned an error: {message}"
            ));
        }
        if let Some(value) = response.structured_content {
            return Ok(value);
        }
        let text = response
            .content
            .iter()
            .find(|content| content.content_type == "text")
            .map(|content| content.text.as_str())
            .ok_or_else(|| {
                format!("MCP task tool `{tool}` returned no structured or text result")
            })?;
        serde_json::from_str(text).map_err(|error| {
            format!("MCP task tool `{tool}` did not return a JSON object: {error}")
        })
    }

    fn snapshot(payload: RawTaskStatus) -> Result<McpTaskSnapshot, String> {
        if let Some(code) = payload.error_code.as_deref() {
            if code == "task_not_found" {
                return Ok(McpTaskSnapshot {
                    status: McpTaskStatus::Failed,
                    result: None,
                    result_preview: None,
                    result_truncated: false,
                    result_artifact: None,
                    error: payload
                        .error
                        .or_else(|| Some("Remote MCP task was not found".into())),
                    input_required: None,
                    poll_after_seconds: None,
                });
            }
        }
        let status = McpTaskStatus::from_str(&payload.status)
            .map_err(|_| format!("unknown remote MCP task status `{}`", payload.status))?;
        let snapshot = McpTaskSnapshot {
            status,
            result: payload.result,
            result_preview: payload.result_preview,
            result_truncated: payload.result_truncated,
            result_artifact: payload.result_artifact,
            error: payload.error,
            input_required: payload.input_required,
            poll_after_seconds: payload.poll_after_seconds,
        };
        snapshot.validate()?;
        Ok(snapshot)
    }

    fn require_task_id(actual: &str, expected: &str) -> Result<(), String> {
        if actual == expected {
            Ok(())
        } else {
            Err("MCP task response did not match the persisted remote task identifier".into())
        }
    }
}

#[derive(Debug, Deserialize)]
struct RawTaskSubmission {
    task_id: String,
}

#[derive(Debug, Deserialize)]
struct RawTaskStatus {
    task_id: String,
    status: String,
    #[serde(default)]
    result: Option<Value>,
    #[serde(default)]
    result_preview: Option<String>,
    #[serde(default)]
    result_truncated: bool,
    #[serde(default)]
    result_artifact: Option<Value>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_code: Option<String>,
    #[serde(default)]
    input_required: Option<Value>,
    #[serde(default)]
    poll_after_seconds: Option<f64>,
}

impl FromStr for McpTaskStatus {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "submitted" => Ok(Self::Submitted),
            "working" => Ok(Self::Working),
            "input_required" => Ok(Self::InputRequired),
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            "cancelled" => Ok(Self::Cancelled),
            _ => Err(()),
        }
    }
}

#[async_trait]
impl McpTaskDriver for OrdinaryMcpTaskDriver {
    fn submit_tool_name(&self) -> Option<String> {
        Some(self.tools.submit_tool.clone())
    }

    fn poll_tool_name(&self) -> Option<String> {
        Some(self.tools.status_tool.clone())
    }

    fn cancel_tool_name(&self) -> Option<String> {
        Some(self.tools.cancel_tool.clone())
    }

    async fn submit(&self, request: &McpTaskSubmitRequest) -> Result<McpTaskSubmission, String> {
        request.validate()?;
        if request.server_name != self.server_name {
            return Err("MCP task request server does not match its registered driver".into());
        }
        let payload = self
            .call_json(&self.tools.submit_tool, request.arguments.clone())
            .await?;
        let submitted: RawTaskSubmission = serde_json::from_value(payload)
            .map_err(|error| format!("MCP submit response is invalid: {error}"))?;
        let submission = McpTaskSubmission {
            remote_task_id: submitted.task_id,
            snapshot: McpTaskSnapshot {
                status: McpTaskStatus::Submitted,
                result: None,
                result_preview: None,
                result_truncated: false,
                result_artifact: None,
                error: None,
                input_required: None,
                poll_after_seconds: None,
            },
            driver_data: request.driver_data.clone(),
        };
        submission.validate()?;
        Ok(submission)
    }

    async fn get_status(&self, task: &McpTaskReference) -> Result<McpTaskSnapshot, String> {
        task.validate()?;
        if task.server_name != self.server_name {
            return Err("MCP task reference server does not match its registered driver".into());
        }
        let payload = self
            .call_json(
                &self.tools.status_tool,
                serde_json::json!({"task_id": task.remote_task_id}),
            )
            .await?;
        let status: RawTaskStatus = serde_json::from_value(payload)
            .map_err(|error| format!("MCP status response is invalid: {error}"))?;
        Self::require_task_id(&status.task_id, &task.remote_task_id)?;
        Self::snapshot(status)
    }

    async fn cancel(&self, task: &McpTaskReference) -> Result<McpTaskSnapshot, String> {
        task.validate()?;
        if task.server_name != self.server_name {
            return Err("MCP task reference server does not match its registered driver".into());
        }
        let payload = self
            .call_json(
                &self.tools.cancel_tool,
                serde_json::json!({"task_id": task.remote_task_id}),
            )
            .await?;
        let status: RawTaskStatus = serde_json::from_value(payload)
            .map_err(|error| format!("MCP cancellation response is invalid: {error}"))?;
        Self::require_task_id(&status.task_id, &task.remote_task_id)?;
        Self::snapshot(status)
    }
}
