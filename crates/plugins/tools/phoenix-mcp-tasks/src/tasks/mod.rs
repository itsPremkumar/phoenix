use async_trait::async_trait;
use phoenix_storage_surrealdb::McpTaskRow;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;
use tokio::sync::RwLock;

pub mod attribution;
pub mod service;

/// Minimal abstraction over the MCP registry used by [`OrdinaryMcpTaskDriver`].
///
/// `phoenix-mcp` implements this for its own `McpRegistry`. Defining the trait
/// here avoids a dependency cycle: `phoenix-mcp` re-exports this crate's
/// `tasks` module, so this crate must not depend on `phoenix-mcp`.
#[async_trait]
pub trait McpTaskRegistry: Send + Sync {
    async fn call(
        &self,
        server_id: &str,
        tool_name: &str,
        arguments: Value,
    ) -> Result<McpTaskCallResult, String>;
}

/// Minimal view of an MCP tool-call result needed by the task driver.
#[derive(Debug, Clone)]
pub struct McpTaskCallResult {
    pub content: Vec<McpTaskToolContent>,
    pub is_error: bool,
    pub structured_content: Option<Value>,
}

/// Minimal view of an MCP tool content item needed by the task driver.
#[derive(Debug, Clone)]
pub struct McpTaskToolContent {
    pub content_type: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpTaskNotificationRun {
    pub status: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpTaskNotificationDispatchError {
    Permanent(String),
    Retryable(String),
    Capacity(String),
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpTaskStatus {
    Submitted,
    Working,
    InputRequired,
    Completed,
    Failed,
    Cancelled,
}

impl McpTaskStatus {
    #[must_use]
    pub fn is_pollable(self) -> bool {
        matches!(self, Self::Submitted | Self::Working | Self::InputRequired)
    }

    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    #[must_use]
    pub fn needs_attention(self) -> bool {
        self == Self::InputRequired || self.is_terminal()
    }
}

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll_after_seconds: Option<f64>,
}

impl McpTaskSnapshot {
    /// # Errors
    ///
    /// Returns an error when the status and payload disagree or the poll delay
    /// is not a finite positive number.
    pub fn validate(&self) -> Result<(), String> {
        if self.status == McpTaskStatus::InputRequired && self.input_required.is_none() {
            return Err("input_required status requires an input_required payload".into());
        }
        if let Some(delay) = self.poll_after_seconds
            && (!delay.is_finite() || delay <= 0.0)
        {
            return Err("poll_after_seconds must be a finite positive number".into());
        }
        Ok(())
    }
}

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
    /// # Errors
    ///
    /// Returns an error when a required identifier is empty or too long.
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
    /// # Errors
    ///
    /// Returns an error when a required field is empty or too long, or the
    /// arguments are not a JSON object.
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpTaskSubmission {
    pub remote_task_id: String,
    pub snapshot: McpTaskSnapshot,
    #[serde(default)]
    pub driver_data: Value,
}

impl McpTaskSubmission {
    /// # Errors
    ///
    /// Returns an error when the remote task id is invalid or the snapshot does
    /// not validate.
    pub fn validate(&self) -> Result<(), String> {
        if self.remote_task_id.trim().is_empty() || self.remote_task_id.chars().count() > 255 {
            return Err("MCP remote task id must contain 1 to 255 characters".into());
        }
        self.snapshot.validate()
    }
}

#[async_trait]
pub trait McpTaskDriver: Send + Sync {
    async fn submit(&self, request: &McpTaskSubmitRequest) -> Result<McpTaskSubmission, String>;

    async fn get_status(&self, task: &McpTaskReference) -> Result<McpTaskSnapshot, String>;

    async fn cancel(&self, task: &McpTaskReference) -> Result<McpTaskSnapshot, String>;

    fn poll_tool_name(&self) -> Option<String> {
        None
    }

    fn cancel_tool_name(&self) -> Option<String> {
        None
    }

    fn submit_tool_name(&self) -> Option<String> {
        None
    }
}

#[async_trait]
pub trait McpTaskToolCaller: Send + Sync {
    async fn call_json(&self, server: &str, tool: &str, arguments: Value) -> Result<Value, String>;
}

#[derive(Default, Clone)]
pub struct McpTaskDriverRegistry {
    drivers: Arc<RwLock<HashMap<String, Arc<dyn McpTaskDriver>>>>,
}

impl std::fmt::Debug for McpTaskDriverRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpTaskDriverRegistry")
            .finish_non_exhaustive()
    }
}

impl McpTaskDriverRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// # Errors
    ///
    /// Returns an error when the driver name is empty, padded or too long, or
    /// already registered.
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

    pub async fn get(&self, name: &str) -> Option<Arc<dyn McpTaskDriver>> {
        self.drivers.read().await.get(name).cloned()
    }

    pub async fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = self.drivers.read().await.keys().cloned().collect();
        names.sort();
        names
    }

    /// The registered server and submit tool that own `tool_name`, if any.
    ///
    /// Server ids may contain dots, so the name is attributed to the longest
    /// registered id (see [`attribution::attribute_server`]) and only that
    /// server's submit tool may match. A name owned by no registered server is
    /// not a durable task tool.
    pub(crate) async fn submit_target(&self, tool_name: &str) -> Option<(String, String)> {
        let names = self.names().await;
        let (server, _) =
            attribution::attribute_server(tool_name, names.iter().map(String::as_str))?;
        let driver = self.get(server).await?;
        let submit_tool = driver.submit_tool_name()?;
        (format!("mcp.{server}.{submit_tool}") == tool_name)
            .then(|| (server.to_string(), submit_tool))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrdinaryMcpTaskToolset {
    #[serde(rename = "submit_tool")]
    pub submit: String,
    #[serde(rename = "status_tool")]
    pub status: String,
    #[serde(rename = "cancel_tool")]
    pub cancel: String,
}

impl OrdinaryMcpTaskToolset {
    /// # Errors
    ///
    /// Returns an error when a tool name is empty, padded or too long, or the
    /// three names are not distinct.
    pub fn validate(&self) -> Result<(), String> {
        let names = [&self.submit, &self.status, &self.cancel];
        if names.iter().any(|name| {
            let name = name.as_str();
            name.trim().is_empty() || name != name.trim() || name.len() > 256
        }) {
            return Err("MCP task tool names must contain 1 to 256 bytes".into());
        }
        if self.submit == self.status || self.submit == self.cancel || self.status == self.cancel {
            return Err("MCP task submit, status and cancel tools must be distinct".into());
        }
        Ok(())
    }
}

pub struct OrdinaryMcpTaskDriver {
    registry: Arc<dyn McpTaskRegistry>,
    server_name: String,
    tools: OrdinaryMcpTaskToolset,
    caller: Option<Arc<dyn McpTaskToolCaller>>,
}

impl std::fmt::Debug for OrdinaryMcpTaskDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OrdinaryMcpTaskDriver")
            .field("server_name", &self.server_name)
            .field("tools", &self.tools)
            .finish_non_exhaustive()
    }
}

impl OrdinaryMcpTaskDriver {
    /// # Errors
    ///
    /// Returns an error when the toolset is invalid or the server name is
    /// empty, padded or too long.
    pub fn new(
        registry: Arc<dyn McpTaskRegistry>,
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

    #[must_use]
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
        if let Some(code) = payload.error_code.as_deref()
            && code == "task_not_found"
        {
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
        let status = McpTaskStatus::from_str(&payload.status)
            .map_err(|()| format!("unknown remote MCP task status `{}`", payload.status))?;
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
        Some(self.tools.submit.clone())
    }

    fn poll_tool_name(&self) -> Option<String> {
        Some(self.tools.status.clone())
    }

    fn cancel_tool_name(&self) -> Option<String> {
        Some(self.tools.cancel.clone())
    }

    async fn submit(&self, request: &McpTaskSubmitRequest) -> Result<McpTaskSubmission, String> {
        request.validate()?;
        if request.server_name != self.server_name {
            return Err("MCP task request server does not match its registered driver".into());
        }
        let payload = self
            .call_json(&self.tools.submit, request.arguments.clone())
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
                &self.tools.status,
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
                &self.tools.cancel,
                serde_json::json!({"task_id": task.remote_task_id}),
            )
            .await?;
        let status: RawTaskStatus = serde_json::from_value(payload)
            .map_err(|error| format!("MCP cancellation response is invalid: {error}"))?;
        Self::require_task_id(&status.task_id, &task.remote_task_id)?;
        Self::snapshot(status)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        McpTaskDriver, McpTaskDriverRegistry, McpTaskReference, McpTaskSnapshot, McpTaskSubmission,
        McpTaskSubmitRequest, OrdinaryMcpTaskToolset,
    };
    use async_trait::async_trait;
    use std::sync::Arc;

    /// A driver that only announces its submit tool; it never reaches a server.
    struct ProbeDriver {
        submit_tool: Option<String>,
    }

    #[async_trait]
    impl McpTaskDriver for ProbeDriver {
        async fn submit(
            &self,
            _request: &McpTaskSubmitRequest,
        ) -> Result<McpTaskSubmission, String> {
            Err("the probe driver never submits".into())
        }

        async fn get_status(&self, _task: &McpTaskReference) -> Result<McpTaskSnapshot, String> {
            Err("the probe driver has no remote task".into())
        }

        async fn cancel(&self, _task: &McpTaskReference) -> Result<McpTaskSnapshot, String> {
            Err("the probe driver has no remote task".into())
        }

        fn submit_tool_name(&self) -> Option<String> {
            self.submit_tool.clone()
        }
    }

    async fn probe_registry() -> McpTaskDriverRegistry {
        let drivers = McpTaskDriverRegistry::new();
        let github = ProbeDriver {
            submit_tool: Some("com.create_issue".into()),
        };
        let github_com = ProbeDriver {
            submit_tool: Some("create_issue".into()),
        };
        drivers.register("github", Arc::new(github)).await.unwrap();
        drivers
            .register("github.com", Arc::new(github_com))
            .await
            .unwrap();
        drivers
    }

    #[tokio::test]
    async fn a_dotted_server_id_is_attributed_whole_for_task_submission() {
        let drivers = probe_registry().await;

        // Both drivers' flattened names would match `mcp.github.com.create_issue`;
        // the longest server id owns it instead of the first registered prefix.
        assert_eq!(
            drivers.submit_target("mcp.github.com.create_issue").await,
            Some(("github.com".into(), "create_issue".into()))
        );
        // A dot-free server keeps its exact name.
        let plain = McpTaskDriverRegistry::new();
        plain
            .register(
                "alpha",
                Arc::new(ProbeDriver {
                    submit_tool: Some("probe".into()),
                }),
            )
            .await
            .unwrap();
        assert_eq!(
            plain.submit_target("mcp.alpha.probe").await,
            Some(("alpha".into(), "probe".into()))
        );
        // The longest server owns the name even when its submit tool differs.
        assert_eq!(drivers.submit_target("mcp.github.com.comment").await, None);
        assert_eq!(drivers.submit_target("shell_exec").await, None);
    }

    #[test]
    fn the_toolset_keeps_its_wire_field_names() {
        let decoded: OrdinaryMcpTaskToolset = serde_json::from_value(serde_json::json!({
            "submit_tool": "tasks_submit",
            "status_tool": "tasks_status",
            "cancel_tool": "tasks_cancel"
        }))
        .expect("the wire shape must deserialize");
        assert_eq!(decoded.submit, "tasks_submit");
        assert_eq!(decoded.status, "tasks_status");
        assert_eq!(decoded.cancel, "tasks_cancel");

        let encoded = serde_json::to_value(&decoded).expect("the toolset must serialize");
        assert_eq!(encoded["submit_tool"], "tasks_submit");
        assert_eq!(encoded["status_tool"], "tasks_status");
        assert_eq!(encoded["cancel_tool"], "tasks_cancel");
        assert!(encoded.get("submit").is_none());
        assert!(encoded.get("status").is_none());
        assert!(encoded.get("cancel").is_none());
    }
}
