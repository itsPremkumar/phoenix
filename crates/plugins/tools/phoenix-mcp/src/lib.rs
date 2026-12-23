#![forbid(unsafe_code)]

pub mod costs;
pub mod grants;
pub mod guidance;
pub mod server;
pub mod servers;
pub use phoenix_mcp_tasks::tasks;

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{oneshot, Mutex};

#[derive(Debug, Error)]
pub enum McpError {
    #[error("server `{0}` not configured")]
    NotConfigured(String),
    #[error("server `{0}` not running")]
    NotRunning(String),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("timeout")]
    Timeout,
    #[error("server exited: {0}")]
    Exited(String),
    #[error("server `{0}` is not granted to this bot")]
    NotGranted(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerConfig {
    pub id: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: HashMap<String, String>,
    pub enabled: bool,
    pub allowed_tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_costs: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend_limit: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trust: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_tools: Option<tasks::OrdinaryMcpTaskToolset>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    pub id: Value,
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcNotification {
    #[serde(default)]
    pub jsonrpc: String,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub params: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InitializeParams {
    pub protocol_version: String,
    pub capabilities: Value,
    pub client_info: ClientInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientInfo {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InitializeResult {
    pub protocol_version: String,
    pub capabilities: Value,
    pub server_info: ServerInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolsListResult {
    pub tools: Vec<McpTool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpResource {
    pub uri: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourcesListResult {
    #[serde(default)]
    pub resources: Vec<McpResource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpResourceContents {
    #[serde(default)]
    pub contents: Vec<McpResourceContent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpResourceContent {
    #[serde(default)]
    pub uri: String,
    #[serde(default)]
    pub mime_type: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub blob: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotations: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallToolParams {
    pub name: String,
    pub arguments: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressEvent {
    pub progress_token: Value,
    pub progress: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

pub type ProgressSink = tokio::sync::mpsc::UnboundedSender<ProgressEvent>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallToolResult {
    pub content: Vec<ToolContent>,
    pub is_error: bool,
    #[serde(rename = "structuredContent")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_content: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolContent {
    #[serde(rename = "type")]
    pub content_type: String,
    pub text: String,
}

struct PendingRequest {
    sender: oneshot::Sender<Result<Value, McpError>>,
    method: String,
}

impl PendingRequest {
    fn method(&self) -> &str {
        &self.method
    }
}

/// How long a request waits for its response before the call fails.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Owns one pending-map entry and removes it when dropped, so a timed-out,
/// failed, or cancelled call never leaves a dead entry behind.
struct PendingGuard {
    pending: Arc<Mutex<HashMap<Value, PendingRequest>>>,
    id: Value,
    armed: bool,
}

impl PendingGuard {
    async fn register(
        pending: Arc<Mutex<HashMap<Value, PendingRequest>>>,
        id: Value,
        request: PendingRequest,
    ) -> Self {
        pending.lock().await.insert(id.clone(), request);
        Self {
            pending,
            id,
            armed: true,
        }
    }

    /// Remove the entry now; the transport reader may already have removed it.
    async fn finish(mut self) {
        let mut pending = self.pending.lock().await;
        pending.remove(&self.id);
        self.armed = false;
    }
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if let Ok(mut pending) = self.pending.try_lock() {
            pending.remove(&self.id);
            return;
        }
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let pending = self.pending.clone();
        let id = self.id.clone();
        handle.spawn(async move {
            pending.lock().await.remove(&id);
        });
    }
}

/// Fail every call still waiting for a response so its caller sees the
/// transport cause instead of a generic timeout.
async fn fail_pending_requests(pending: &Mutex<HashMap<Value, PendingRequest>>, reason: &str) {
    let drained: Vec<(Value, PendingRequest)> = {
        let mut pending = pending.lock().await;
        pending.drain().collect()
    };
    for (id, request) in drained {
        let method = request.method().to_string();
        if request
            .sender
            .send(Err(McpError::Protocol(format!(
                "the `{method}` call (id {id}) failed: {reason}"
            ))))
            .is_err()
        {
            tracing::debug!(id = %id, method = %method, "the pending MCP caller was already gone");
        }
    }
}

/// Read the server output until it closes. Notifications update shared state
/// and responses resolve their pending call; a transport failure is logged
/// exactly once and fails every pending call instead of leaving it to time out.
async fn run_transport_reader<R>(
    stdout: R,
    pending: Arc<Mutex<HashMap<Value, PendingRequest>>>,
    list_changed: Arc<Mutex<bool>>,
    progress: Arc<Mutex<Option<ProgressSink>>>,
    mut shutdown_rx: oneshot::Receiver<()>,
    server_id: String,
) where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut reader = BufReader::new(stdout).lines();
    loop {
        tokio::select! {
            _ = &mut shutdown_rx => {
                fail_pending_requests(&pending, "the MCP server was shut down").await;
                break;
            }
            line = reader.next_line() => match line {
                Ok(Some(line)) if !line.trim().is_empty() => {
                    handle_transport_line(&line, &pending, &list_changed, &progress).await;
                }
                Ok(Some(_)) => {}
                Ok(None) => {
                    tracing::warn!(
                        server = %server_id,
                        "the MCP server closed its output; failing pending calls"
                    );
                    fail_pending_requests(&pending, "the server closed its output").await;
                    break;
                }
                Err(error) => {
                    tracing::warn!(
                        server = %server_id,
                        %error,
                        "the MCP transport reader failed; failing pending calls"
                    );
                    fail_pending_requests(
                        &pending,
                        &format!("the transport read failed: {error}"),
                    )
                    .await;
                    break;
                }
            },
        }
    }
}

/// Dispatch one JSON-RPC line from the server.
async fn handle_transport_line(
    line: &str,
    pending: &Mutex<HashMap<Value, PendingRequest>>,
    list_changed: &Mutex<bool>,
    progress: &Mutex<Option<ProgressSink>>,
) {
    if let Ok(notification) = serde_json::from_str::<JsonRpcNotification>(line) {
        if notification.method == "notifications/tools/list_changed" {
            *list_changed.lock().await = true;
        }
        if notification.method == "notifications/progress" {
            if let Some(event) = parse_progress(&notification) {
                if let Some(sink) = progress.lock().await.as_ref() {
                    if sink.send(event).is_err() {
                        tracing::debug!("the MCP progress receiver is gone");
                    }
                }
            }
        }
        return;
    }
    if let Ok(response) = serde_json::from_str::<JsonRpcResponse>(line) {
        let mut pending = pending.lock().await;
        if let Some(req) = pending.remove(&response.id) {
            let result = match (response.result, response.error) {
                (Some(result), None) => Ok(result),
                (None, Some(err)) => Err(McpError::Protocol(format!(
                    "{} (code {})",
                    err.message, err.code
                ))),
                _ => Err(McpError::Protocol("invalid response".into())),
            };
            if req.sender.send(result).is_err() {
                tracing::debug!(id = %response.id, "the pending MCP caller was already gone");
            }
        }
    }
}

pub struct McpClient {
    config: McpServerConfig,
    child: Mutex<Child>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    reader_handle: tokio::task::JoinHandle<()>,
    pending: Arc<Mutex<HashMap<Value, PendingRequest>>>,
    next_id: Arc<Mutex<u64>>,
    initialized: Arc<Mutex<bool>>,
    list_changed: Arc<Mutex<bool>>,
    progress: Arc<Mutex<Option<ProgressSink>>>,
    shutdown_tx: std::sync::Mutex<Option<oneshot::Sender<()>>>,
}

impl std::fmt::Debug for McpClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpClient")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl McpClient {
    /// # Errors
    ///
    /// Returns an error when the server is disabled, cannot be started, or
    /// its stdio cannot be taken.
    pub async fn spawn(config: McpServerConfig) -> Result<Self, McpError> {
        if !config.enabled {
            return Err(McpError::NotConfigured(config.id.clone()));
        }
        let mut cmd = Command::new(&config.command);
        cmd.args(&config.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        for (key, value) in &config.env {
            cmd.env(key, value);
        }
        let mut child = cmd.spawn().map_err(McpError::Io)?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| McpError::Protocol("no stdin".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| McpError::Protocol("no stdout".into()))?;

        let pending = Arc::new(Mutex::new(HashMap::<Value, PendingRequest>::new()));
        let next_id = Arc::new(Mutex::new(1u64));
        let initialized = Arc::new(Mutex::new(false));
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let shutdown_tx = std::sync::Mutex::new(Some(shutdown_tx));

        let pending_clone = pending.clone();
        let list_changed = Arc::new(Mutex::new(false));
        let list_changed_clone = list_changed.clone();
        let progress: Arc<Mutex<Option<ProgressSink>>> = Arc::new(Mutex::new(None));
        let progress_clone = progress.clone();
        let server_id = config.id.clone();
        let reader_handle = tokio::spawn(run_transport_reader(
            stdout,
            pending_clone,
            list_changed_clone,
            progress_clone,
            shutdown_rx,
            server_id,
        ));

        let client = Self {
            config,
            child: Mutex::new(child),
            stdin: Arc::new(Mutex::new(Some(stdin))),
            reader_handle,
            pending,
            next_id,
            initialized,
            list_changed,
            progress,
            shutdown_tx,
        };
        client.initialize().await?;
        Ok(client)
    }

    /// # Errors
    ///
    /// Returns an error when the server is not configured.
    pub async fn set_progress_sink(&self, sink: ProgressSink) {
        *self.progress.lock().await = Some(sink);
    }

    pub async fn tools_changed(&self) -> bool {
        *self.list_changed.lock().await
    }

    pub async fn clear_tools_changed(&self) {
        *self.list_changed.lock().await = false;
    }

    async fn next_id(&self) -> Value {
        let mut id = self.next_id.lock().await;
        let current = *id;
        *id += 1;
        Value::Number(current.into())
    }

    async fn send(&self, request: JsonRpcRequest) -> Result<Value, McpError> {
        let line = serde_json::to_string(&request)?;
        let (tx, rx) = oneshot::channel();
        let method = request.method.clone();
        let pending = PendingGuard::register(
            self.pending.clone(),
            request.id,
            PendingRequest {
                sender: tx,
                method: method.clone(),
            },
        )
        .await;
        let write_result = {
            let mut stdin = self.stdin.lock().await;
            match stdin.as_mut() {
                Some(stdin) => write_request(stdin, &line).await,
                None => Err(McpError::NotRunning(self.config.id.clone())),
            }
        };
        if let Err(error) = write_result {
            pending.finish().await;
            return Err(error);
        }
        await_response(pending, rx, &method, REQUEST_TIMEOUT).await
    }

    async fn initialize(&self) -> Result<(), McpError> {
        let id = self.next_id().await;
        let request = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id,
            method: "initialize".into(),
            params: Some(serde_json::to_value(InitializeParams {
                protocol_version: "2024-11-05".into(),
                capabilities: serde_json::json!({}),
                client_info: ClientInfo {
                    name: "phoenix".into(),
                    version: env!("CARGO_PKG_VERSION").into(),
                },
            })?),
        };
        let result = self.send(request).await?;
        let _init: InitializeResult = serde_json::from_value(result)?;
        *self.initialized.lock().await = true;
        Ok(())
    }

    /// # Errors
    ///
    /// Returns an error when the request fails or the response is invalid.
    pub async fn list_tools(&self) -> Result<Vec<McpTool>, McpError> {
        let id = self.next_id().await;
        let request = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id,
            method: "tools/list".into(),
            params: None,
        };
        let result = self.send(request).await?;
        let list: ToolsListResult = serde_json::from_value(result)?;
        Ok(list.tools)
    }

    /// # Errors
    ///
    /// Returns an error when the request fails or the response is invalid.
    pub async fn list_resources(&self) -> Result<Vec<McpResource>, McpError> {
        let id = self.next_id().await;
        let request = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id,
            method: "resources/list".into(),
            params: None,
        };
        let result = self.send(request).await?;
        let list: ResourcesListResult = serde_json::from_value(result)?;
        Ok(list.resources)
    }

    /// # Errors
    ///
    /// Returns an error when the request fails or the response is invalid.
    /// # Errors
    ///
    /// Returns an error when the server is not configured or the resource
    /// cannot be read.
    pub async fn read_resource(&self, uri: &str) -> Result<McpResourceContents, McpError> {
        let id = self.next_id().await;
        let request = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id,
            method: "resources/read".into(),
            params: Some(serde_json::json!({ "uri": uri })),
        };
        let result = self.send(request).await?;
        let contents: McpResourceContents = serde_json::from_value(result)?;
        Ok(contents)
    }

    /// # Errors
    ///
    /// Returns an error when the arguments cannot be serialized, the request
    /// fails or the response is invalid.
    pub async fn call_tool(
        &self,
        name: &str,
        arguments: Value,
    ) -> Result<CallToolResult, McpError> {
        let id = self.next_id().await;
        let meta = if self.progress.lock().await.is_some() {
            Some(serde_json::json!({ "progressToken": id }))
        } else {
            None
        };
        let request = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id,
            method: "tools/call".into(),
            params: Some(serde_json::to_value(CallToolParams {
                name: name.into(),
                arguments,
                meta,
            })?),
        };
        let result = self.send(request).await?;
        Ok(serde_json::from_value(result)?)
    }

    pub async fn shutdown(&self) {
        if let Ok(mut guard) = self.shutdown_tx.lock() {
            if let Some(tx) = guard.take() {
                if tx.send(()).is_err() {
                    tracing::debug!("the MCP shutdown receiver already exited");
                }
            }
        } else {
            tracing::debug!("the MCP shutdown lock was poisoned");
        }
        self.reader_handle.abort();
        self.stdin.lock().await.take();
        if let Err(error) = self.child.lock().await.kill().await {
            tracing::debug!(%error, "the MCP child process could not be killed during shutdown");
        }
    }
}

async fn write_request(stdin: &mut ChildStdin, line: &str) -> Result<(), McpError> {
    stdin.write_all(line.as_bytes()).await?;
    stdin.write_all(b"\n").await?;
    stdin.flush().await?;
    Ok(())
}

/// Wait for the response while owning the pending entry, so the entry is gone
/// whether the call answered, failed, or timed out.
async fn await_response(
    pending: PendingGuard,
    rx: oneshot::Receiver<Result<Value, McpError>>,
    method: &str,
    timeout: Duration,
) -> Result<Value, McpError> {
    let outcome = match tokio::time::timeout(timeout, rx).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(McpError::Protocol("response channel closed".into())),
        Err(_) => Err(McpError::Protocol(format!(
            "the `{method}` call timed out"
        ))),
    };
    pending.finish().await;
    outcome
}

pub struct McpRegistry {
    clients: Arc<Mutex<HashMap<String, Arc<McpClient>>>>,
    configs: Arc<Mutex<HashMap<String, McpServerConfig>>>,
    default_progress: Arc<Mutex<Option<ProgressSink>>>,
    catalog: Arc<Mutex<HashMap<String, Vec<McpTool>>>>,
    stale: Arc<Mutex<HashMap<String, bool>>>,
}

impl std::fmt::Debug for McpRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpRegistry").finish_non_exhaustive()
    }
}

impl McpRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            clients: Arc::new(Mutex::new(HashMap::new())),
            configs: Arc::new(Mutex::new(HashMap::new())),
            default_progress: Arc::new(Mutex::new(None)),
            catalog: Arc::new(Mutex::new(HashMap::new())),
            stale: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub async fn register_config(&self, config: McpServerConfig) {
        self.configs.lock().await.insert(config.id.clone(), config);
    }

    pub async fn configured_servers(&self) -> Vec<McpServerConfig> {
        self.configs.lock().await.values().cloned().collect()
    }

    pub async fn set_default_progress_sink(&self, sink: ProgressSink) {
        *self.default_progress.lock().await = Some(sink.clone());
        for client in self.clients.lock().await.values() {
            client.set_progress_sink(sink.clone()).await;
        }
    }

    /// # Errors
    ///
    /// Returns an error when the server is not configured or cannot be
    /// started.
    pub async fn start(&self, id: &str) -> Result<Arc<McpClient>, McpError> {
        let mut clients = self.clients.lock().await;
        if let Some(client) = clients.get(id) {
            return Ok(client.clone());
        }
        let config = self.configs.lock().await.get(id).cloned();
        let config = config.ok_or_else(|| McpError::NotConfigured(id.into()))?;
        let client = Arc::new(McpClient::spawn(config).await?);
        if let Some(sink) = self.default_progress.lock().await.clone() {
            client.set_progress_sink(sink).await;
        }
        clients.insert(id.into(), client.clone());
        Ok(client)
    }

    /// # Errors
    ///
    /// Returns an error when the server is not configured or its tools cannot
    /// be listed.
    pub async fn tools(&self, id: &str) -> Result<Vec<McpTool>, McpError> {
        let cached = self.catalog.lock().await.get(id).cloned();
        let is_stale = self.stale.lock().await.get(id).copied().unwrap_or(false);
        if let Some(tools) = cached {
            if !is_stale {
                if let Ok(client) = self.start(id).await {
                    if !client.tools_changed().await {
                        return Ok(tools);
                    }
                }
            }
        }
        let client = self.start(id).await?;
        let tools = client.list_tools().await?;
        client.clear_tools_changed().await;
        self.catalog
            .lock()
            .await
            .insert(id.to_string(), tools.clone());
        self.stale.lock().await.insert(id.to_string(), false);
        Ok(tools)
    }

    pub async fn invalidate(&self, id: &str) {
        self.stale.lock().await.insert(id.to_string(), true);
    }

    pub async fn refresh(&self) -> (HashMap<String, Vec<McpTool>>, Vec<String>) {
        let mut catalog = HashMap::new();
        let mut warnings = Vec::new();
        let configs = self
            .configs
            .lock()
            .await
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for config in configs {
            if !config.enabled {
                continue;
            }
            self.stale.lock().await.insert(config.id.clone(), true);
            match self.tools(&config.id).await {
                Ok(tools) => {
                    catalog.insert(config.id.clone(), tools);
                }
                Err(error) => {
                    warnings.push(format!(
                        "mcp server `{}` could not be refreshed: {error}",
                        config.id
                    ));
                    if let Some(previous) = self.catalog.lock().await.get(&config.id).cloned() {
                        catalog.insert(config.id.clone(), previous);
                    }
                }
            }
        }
        (catalog, warnings)
    }

    pub async fn cached_tools(&self) -> HashMap<String, Vec<McpTool>> {
        self.catalog.lock().await.clone()
    }

    /// # Errors
    ///
    /// Returns an error when the server is not configured or its resources
    /// cannot be listed.
    pub async fn resources(&self, id: &str) -> Result<Vec<McpResource>, McpError> {
        let client = self.start(id).await?;
        client.list_resources().await
    }

    /// # Errors
    ///
    /// Returns an error when the server is not configured or the resource
    /// cannot be read.
    pub async fn read_resource(
        &self,
        id: &str,
        uri: &str,
    ) -> Result<McpResourceContents, McpError> {
        let client = self.start(id).await?;
        client.read_resource(uri).await
    }

    /// # Errors
    ///
    /// Returns an error when the server is not configured or the tool call
    /// fails.
    /// # Errors
    ///
    /// Returns an error when the server is not configured or the tool call
    /// fails.
    pub async fn call(
        &self,
        server_id: &str,
        tool_name: &str,
        arguments: Value,
    ) -> Result<CallToolResult, McpError> {
        let client = self.start(server_id).await?;
        client.call_tool(tool_name, arguments).await
    }

    /// # Errors
    ///
    /// Returns an error when the server is not configured.
    pub async fn set_progress_sink(
        &self,
        server_id: &str,
        sink: ProgressSink,
    ) -> Result<(), McpError> {
        let client = self.start(server_id).await?;
        client.set_progress_sink(sink).await;
        Ok(())
    }

    pub async fn list_all_tools(&self) -> HashMap<String, Vec<McpTool>> {
        let mut out = HashMap::new();
        let server_ids: Vec<String> = self.configs.lock().await.keys().cloned().collect();
        for id in server_ids {
            if let Ok(tools) = self.tools(&id).await {
                out.insert(id, tools);
            }
        }
        out
    }

    pub async fn shutdown_all(&self) {
        let clients = self.clients.lock().await;
        for client in clients.values() {
            client.shutdown().await;
        }
    }

    pub async fn reset_cached_sessions(&self) -> (usize, usize) {
        let clients = std::mem::take(&mut *self.clients.lock().await);
        let session_count = clients.len();
        for client in clients.into_values() {
            client.shutdown().await;
        }
        let catalog_count = {
            let mut catalog = self.catalog.lock().await;
            let count = catalog.len();
            catalog.clear();
            count
        };
        self.stale.lock().await.clear();
        (session_count, catalog_count)
    }
}

impl Default for McpRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for McpRegistry {
    fn drop(&mut self) {
        if let Ok(clients) = self.clients.try_lock() {
            for client in clients.values() {
                let sender = client
                    .shutdown_tx
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                if let Some(tx) = sender {
                    let _ = tx.send(());
                }
            }
        }
    }
}

// Bridge the extracted task driver to this crate's MCP registry without
// introducing a dependency cycle (the new crate must not depend on phoenix-mcp).
#[async_trait::async_trait]
impl tasks::McpTaskRegistry for McpRegistry {
    async fn call(
        &self,
        server_id: &str,
        tool_name: &str,
        arguments: Value,
    ) -> Result<tasks::McpTaskCallResult, String> {
        let response = McpRegistry::call(self, server_id, tool_name, arguments)
            .await
            .map_err(|error| error.to_string())?;
        Ok(tasks::McpTaskCallResult {
            content: response
                .content
                .into_iter()
                .map(|item| tasks::McpTaskToolContent {
                    content_type: item.content_type,
                    text: item.text,
                })
                .collect(),
            is_error: response.is_error,
            structured_content: response.structured_content,
        })
    }
}

fn parse_progress(notification: &JsonRpcNotification) -> Option<ProgressEvent> {
    let params = notification.params.as_ref()?;
    let progress_token = params.get("progressToken").cloned()?;
    let progress = params.get("progress").and_then(Value::as_f64)?;
    let total = params
        .get("total")
        .and_then(Value::as_f64)
        .filter(|total| total.is_finite() && *total > 0.0);
    let message = params
        .get("message")
        .and_then(Value::as_str)
        .map(str::to_string);
    Some(ProgressEvent {
        progress_token,
        progress,
        total,
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn the_catalog_is_cached_until_it_is_invalidated() {
        let registry = McpRegistry::new();
        let mut config = McpServerConfig {
            id: "s".into(),
            command: "does-not-exist".into(),
            args: vec![],
            env: HashMap::new(),
            enabled: true,
            allowed_tools: vec![],
            tool_costs: None,
            spend_limit: None,
            cost_unit: None,
            events: None,
            trust: None,
            task_tools: None,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            registry.register_config(config.clone()).await;
            assert!(registry.tools("s").await.is_err());
            assert!(!registry.cached_tools().await.contains_key("s"));
            let (catalog, warnings) = registry.refresh().await;
            assert!(!catalog.contains_key("s"));
            assert_eq!(warnings.len(), 1);
            config.enabled = false;
            registry.register_config(config).await;
        });
    }

    #[tokio::test]
    async fn client_structs_roundtrip() {
        let request = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id: Value::Number(1.into()),
            method: "initialize".into(),
            params: Some(serde_json::json!({})),
        };
        let serialized = serde_json::to_string(&request).unwrap();
        let deserialized: JsonRpcRequest = serde_json::from_str(&serialized).unwrap();
        assert_eq!(deserialized.method, "initialize");
    }

    #[tokio::test]
    async fn list_all_tools_does_not_hold_config_lock_while_starting_clients() {
        let registry = McpRegistry::new();
        registry
            .register_config(McpServerConfig {
                id: "disabled".into(),
                command: "unused".into(),
                args: Vec::new(),
                env: HashMap::new(),
                enabled: false,
                allowed_tools: Vec::new(),
                tool_costs: None,
                spend_limit: None,
                cost_unit: None,
                events: None,
                trust: None,
                task_tools: None,
            })
            .await;

        let tools = tokio::time::timeout(Duration::from_secs(1), registry.list_all_tools())
            .await
            .expect("registry listing must not deadlock on its config lock");
        assert!(tools.is_empty());
    }

    #[tokio::test]
    async fn a_transport_failure_fails_pending_calls_instead_of_leaving_them_to_time_out() {
        let pending = Mutex::new(HashMap::new());
        let (first_tx, first_rx) = oneshot::channel();
        let (second_tx, second_rx) = oneshot::channel();
        pending.lock().await.insert(
            Value::Number(1.into()),
            PendingRequest {
                sender: first_tx,
                method: "tools/list".into(),
            },
        );
        pending.lock().await.insert(
            Value::Number(2.into()),
            PendingRequest {
                sender: second_tx,
                method: "tools/call".into(),
            },
        );

        fail_pending_requests(&pending, "the subprocess stdout closed").await;

        assert!(
            pending.lock().await.is_empty(),
            "the pending map is drained so no caller waits for a dead reader"
        );
        for receiver in [first_rx, second_rx] {
            let error = receiver
                .await
                .expect("the caller receives an error instead of a dropped channel")
                .expect_err("a transport failure is an error");
            assert!(
                error.to_string().contains("the subprocess stdout closed"),
                "the caller sees the transport cause: {error}"
            );
        }
    }

    struct FailingReader;

    impl tokio::io::AsyncRead for FailingReader {
        fn poll_read(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            _buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Err(std::io::Error::other("transport exploded")))
        }
    }

    #[derive(Clone, Default)]
    struct CaptureLogs(Arc<std::sync::Mutex<Vec<(tracing::Level, String)>>>);

    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for CaptureLogs {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _context: tracing_subscriber::layer::Context<'_, S>,
        ) {
            let mut message = String::new();
            event.record(&mut Fields(&mut message));
            if let Ok(mut logs) = self.0.lock() {
                logs.push((*event.metadata().level(), message));
            }
        }
    }

    struct Fields<'a>(&'a mut String);

    impl tracing::field::Visit for Fields<'_> {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            if !self.0.is_empty() {
                self.0.push(' ');
            }
            self.0.push_str(field.name());
            self.0.push('=');
            let rendered = format!("{value:?}");
            self.0.push_str(&rendered);
        }
    }

    fn pending_call(method: &str) -> (PendingRequest, oneshot::Receiver<Result<Value, McpError>>) {
        let (sender, receiver) = oneshot::channel();
        (
            PendingRequest {
                sender,
                method: method.into(),
            },
            receiver,
        )
    }

    #[tokio::test]
    async fn a_finished_call_removes_its_pending_entry() {
        let pending = Arc::new(Mutex::new(HashMap::new()));
        let (request, _response) = pending_call("tools/call");
        let guard = PendingGuard::register(pending.clone(), Value::Number(7.into()), request).await;
        assert_eq!(pending.lock().await.len(), 1);

        guard.finish().await;

        assert!(pending.lock().await.is_empty());
    }

    #[tokio::test]
    async fn a_dropped_call_removes_its_pending_entry() {
        let pending = Arc::new(Mutex::new(HashMap::new()));
        let (request, _response) = pending_call("tools/call");
        let guard = PendingGuard::register(pending.clone(), Value::Number(8.into()), request).await;

        drop(guard);

        assert!(
            pending.lock().await.is_empty(),
            "a cancelled call must not leak its pending entry"
        );
    }

    #[tokio::test]
    async fn a_timed_out_call_removes_its_pending_entry_and_names_its_method() {
        let pending = Arc::new(Mutex::new(HashMap::new()));
        let (request, response) = pending_call("tools/call");
        let guard = PendingGuard::register(pending.clone(), Value::Number(9.into()), request).await;

        let error = await_response(guard, response, "tools/call", Duration::from_millis(10))
            .await
            .expect_err("no response arrives before the timeout");

        assert!(error.to_string().contains("tools/call"), "{error}");
        assert!(error.to_string().contains("timed out"), "{error}");
        assert!(
            pending.lock().await.is_empty(),
            "a timed-out call must not leave a dead entry"
        );
    }

    #[test]
    fn the_reader_fails_pending_calls_and_logs_one_warning_on_a_transport_error() {
        let pending = Arc::new(Mutex::new(HashMap::new()));
        let (request, response) = pending_call("tools/list");
        let logs = CaptureLogs::default();
        let subscriber = tracing_subscriber::registry().with(logs.clone());
        let (_shutdown_tx, shutdown_rx) = oneshot::channel();
        tracing::subscriber::with_default(subscriber, || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a test runtime");
            runtime.block_on(async {
                pending
                    .lock()
                    .await
                    .insert(Value::Number(1.into()), request);
                run_transport_reader(
                    FailingReader,
                    pending.clone(),
                    Arc::new(Mutex::new(false)),
                    Arc::new(Mutex::new(None)),
                    shutdown_rx,
                    "s1".into(),
                )
                .await;
                assert!(pending.lock().await.is_empty());
                let error = response
                    .await
                    .expect("the caller receives an error instead of a dropped channel")
                    .expect_err("a transport failure is an error");
                assert!(error.to_string().contains("transport exploded"), "{error}");
            });
        });
        let warnings: Vec<String> = logs
            .0
            .lock()
            .map(|logs| {
                logs.iter()
                    .filter(|(level, _)| *level == tracing::Level::WARN)
                    .map(|(_, message)| message.clone())
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(warnings.len(), 1, "exactly one warning: {warnings:?}");
        assert!(
            warnings[0].contains("transport exploded"),
            "the warning carries the cause: {}",
            warnings[0]
        );
    }

    #[test]
    fn the_reader_fails_pending_calls_when_the_server_closes_its_output() {
        let pending = Arc::new(Mutex::new(HashMap::new()));
        let (request, response) = pending_call("tools/call");
        let (_shutdown_tx, shutdown_rx) = oneshot::channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a test runtime");
        runtime.block_on(async {
            pending
                .lock()
                .await
                .insert(Value::Number(1.into()), request);
            run_transport_reader(
                tokio::io::empty(),
                pending.clone(),
                Arc::new(Mutex::new(false)),
                Arc::new(Mutex::new(None)),
                shutdown_rx,
                "s1".into(),
            )
            .await;
            assert!(pending.lock().await.is_empty());
            let error = response
                .await
                .expect("the caller receives an error instead of a dropped channel")
                .expect_err("a closed transport is an error");
            assert!(error.to_string().contains("closed its output"), "{error}");
        });
    }
}
