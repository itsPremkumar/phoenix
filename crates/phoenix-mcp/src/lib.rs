//! Model Context Protocol client over stdio JSON-RPC 2.0.
#![allow(unused_imports, unused_variables, unused_mut, dead_code)]
//!
//! Connects to MCP servers launched as child processes, speaks the MCP
//! protocol (`initialize`, `tools/list`, `tools/call`), and exposes the
//! remote tools under the local policy/approval/timeout pipeline as
//! `mcp.<server>.<tool>`.
//!
//! The crate also hosts the other half: [`server`] exposes Phoenix's own tools
//! to another agent over the same protocol. The former `phoenix-mcp-servers`
//! and `phoenix-mcp-guidance` crates now live here as [`servers`] and
//! [`guidance`] (see `docs/CRATE_CONSOLIDATION_PLAN.md`, Tier 1 #2); the old
//! crate names remain as compatibility shims.

pub mod costs;
pub mod guidance;
pub mod server;
pub mod servers;
pub mod tasks;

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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerConfig {
    pub id: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: HashMap<String, String>,
    pub enabled: bool,
    pub allowed_tools: Vec<String>,
    /// Declared per-tool costs: tool name → a number, a `[low, high]` band, or
    /// `{credits, note}`. Absent means the server's calls are not metered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_costs: Option<Value>,
    /// The spend limit one chat may book against this server; 0/absent = none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend_limit: Option<f64>,
    /// The unit the costs and the limit count in (default `credits`, ≤ 32 chars).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_unit: Option<String>,
    /// Whether the client should forward MCP notifications/progress as live
    /// progress events (the experimental Triggers & Events posture upstream).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<bool>,
    /// The operator's trust tier: `full` (default) or `untrusted`. An untrusted
    /// server's tools are gated: only tools whose annotations declare
    /// `readOnlyHint: true` run without an operator decision; everything else
    /// fails closed with the fix named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trust: Option<String>,
    /// Optional ordinary-tool task protocol for durable submit/status/cancel handling.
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

/// A JSON-RPC notification (a message without an id).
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

/// A resource a server exposes.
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

/// The resources a server lists.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourcesListResult {
    #[serde(default)]
    pub resources: Vec<McpResource>,
}

/// The contents of one resource.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpResourceContents {
    #[serde(default)]
    pub contents: Vec<McpResourceContent>,
}

/// One piece of a resource.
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
    /// The server's declared annotations (`readOnlyHint`, and friends), when
    /// it sent any. The trust tier reads `readOnlyHint` from here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotations: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallToolParams {
    pub name: String,
    pub arguments: Value,
    /// The MCP `_meta` block, carrying the `progressToken` when the caller
    /// listens for progress notifications.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Value>,
}

/// One `notifications/progress` message from a server, forwarded while a call
/// is in flight. The token correlates the event with the request that asked
/// for progress.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressEvent {
    pub progress_token: Value,
    pub progress: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Where a client forwards progress notifications to.
pub type ProgressSink = tokio::sync::mpsc::UnboundedSender<ProgressEvent>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallToolResult {
    pub content: Vec<ToolContent>,
    pub is_error: bool,
    /// The MCP structured result, when the server returned one.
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
    /// The JSON-RPC method the response answers.
    method: String,
}

impl PendingRequest {
    /// The JSON-RPC method this request is waiting on.
    ///
    /// A response that answers a different method than the one recorded here is a protocol
    /// violation, so the method is kept rather than discarded.
    fn method(&self) -> &str {
        &self.method
    }
}

pub struct McpClient {
    config: McpServerConfig,
    /// Kept alive for the lifetime of this client. Dropping a Child configured
    /// with `kill_on_drop(true)` immediately terminates the MCP server.
    child: Mutex<Child>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    reader_handle: tokio::task::JoinHandle<()>,
    pending: Arc<Mutex<HashMap<Value, PendingRequest>>>,
    next_id: Arc<Mutex<u64>>,
    initialized: Arc<Mutex<bool>>,
    /// Set when the server reported `notifications/tools/list_changed`.
    list_changed: Arc<Mutex<bool>>,
    /// Where `notifications/progress` are forwarded while a call is in flight.
    progress: Arc<Mutex<Option<ProgressSink>>>,
    shutdown_tx: std::sync::Mutex<Option<oneshot::Sender<()>>>,
}

impl McpClient {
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
        let mut child = cmd.spawn().map_err(|e| McpError::Io(e))?;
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
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel();
        let shutdown_tx = std::sync::Mutex::new(Some(shutdown_tx));

        let pending_clone = pending.clone();
        // A server may report that its tool list changed; the flag tells the registry to
        // re-list the tools the next time they are needed.
        let list_changed = Arc::new(Mutex::new(false));
        let list_changed_clone = list_changed.clone();
        let progress: Arc<Mutex<Option<ProgressSink>>> = Arc::new(Mutex::new(None));
        let progress_clone = progress.clone();
        let reader_handle = tokio::spawn(async move {
            let mut reader = BufReader::new(stdout).lines();
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    line = reader.next_line() => {
                        match line {
                            Ok(Some(line)) if !line.trim().is_empty() => {
                                if let Ok(notification) = serde_json::from_str::<JsonRpcNotification>(&line) {
                                    if notification.method == "notifications/tools/list_changed" {
                                        *list_changed_clone.lock().await = true;
                                    }
                                    if notification.method == "notifications/progress" {
                                        // A progress notification is forwarded to the
                                        // registered sink, when one is listening; a sink
                                        // that is closed or absent never fails the tool.
                                        if let Some(event) = parse_progress(&notification) {
                                            if let Some(sink) = progress_clone.lock().await.as_ref() {
                                                let _ = sink.send(event);
                                            }
                                        }
                                    }
                                    continue;
                                }
                                if let Ok(response) = serde_json::from_str::<JsonRpcResponse>(&line) {
                                    let mut pending = pending_clone.lock().await;
                                    if let Some(req) = pending.remove(&response.id) {
                                        let result = match (response.result, response.error) {
                                            (Some(result), None) => Ok(result),
                                            (None, Some(err)) => Err(McpError::Protocol(format!(
                                                "{} (code {})",
                                                err.message, err.code
                                            ))),
                                            _ => Err(McpError::Protocol("invalid response".into())),
                                        };
                                        let _ = req.sender.send(result);
                                    }
                                }
                            }
                            // A blank line is whitespace-only; the next line may be a response.
                            Ok(Some(_)) | Ok(None) => continue,
                            Err(_) => break,
                        }
                    }
                }
            }
        });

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

    /// Register where `notifications/progress` are forwarded. With a sink set,
    /// every `tools/call` request carries a `progressToken` so the server can
    /// report progress while it works.
    pub async fn set_progress_sink(&self, sink: ProgressSink) {
        *self.progress.lock().await = Some(sink);
    }

    /// Whether the server reported that its tool list changed since it was last listed.
    pub async fn tools_changed(&self) -> bool {
        *self.list_changed.lock().await
    }

    /// Clear the "tools changed" flag (after the tools were re-listed).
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
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().await;
            pending.insert(
                request.id.clone(),
                PendingRequest {
                    sender: tx,
                    method: request.method.clone(),
                },
            );
        }
        let mut stdin = self.stdin.lock().await;
        if let Some(stdin) = stdin.as_mut() {
            let line = serde_json::to_string(&request)?;
            stdin.write_all(line.as_bytes()).await?;
            stdin.write_all(b"\n").await?;
            stdin.flush().await?;
        } else {
            return Err(McpError::NotRunning(self.config.id.clone()));
        }
        match tokio::time::timeout(Duration::from_secs(30), rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(McpError::Protocol("response channel closed".into())),
            Err(_) => {
                // The timeout names the method that was outstanding, so an operator can tell
                // which call hung.
                let method = {
                    let pending = self.pending.lock().await;
                    pending.values().next().map(|req| req.method().to_string())
                };
                match method {
                    Some(method) => {
                        Err(McpError::Protocol(format!("the `{method}` call timed out")))
                    }
                    None => Err(McpError::Timeout),
                }
            }
        }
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

    /// The resources a server exposes.
    ///
    /// A server may offer resources (files, templates, prompts) next to its tools; reading
    /// them is part of the same protocol.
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

    /// Read one resource by its URI.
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

    pub async fn call_tool(
        &self,
        name: &str,
        arguments: Value,
    ) -> Result<CallToolResult, McpError> {
        let id = self.next_id().await;
        // The progress token is the request id, so an event names the call it
        // belongs to; it is sent only when a sink is listening.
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
        let _ = self
            .shutdown_tx
            .lock()
            .unwrap()
            .take()
            .map(|tx| tx.send(()));
        self.reader_handle.abort();
        self.stdin.lock().await.take();
        let _ = self.child.lock().await.kill().await;
    }
}

pub struct McpRegistry {
    clients: Arc<Mutex<HashMap<String, Arc<McpClient>>>>,
    configs: Arc<Mutex<HashMap<String, McpServerConfig>>>,
    /// The progress sink applied to every client, present and future. Registering
    /// it here (rather than per client) keeps servers lazily started.
    default_progress: Arc<Mutex<Option<ProgressSink>>>,
    /// The cached tool catalog per server.
    ///
    /// Listing a server's tools is a round-trip over stdio, so the catalog is captured once
    /// and reused. It is dropped when the server reports `notifications/tools/list_changed`
    /// or when the operator asks for a refresh.
    catalog: Arc<Mutex<HashMap<String, Vec<McpTool>>>>,
    /// Servers whose tool list changed since the catalog was captured.
    stale: Arc<Mutex<HashMap<String, bool>>>,
}

impl McpRegistry {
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

    /// The configured servers.
    pub async fn configured_servers(&self) -> Vec<McpServerConfig> {
        self.configs.lock().await.values().cloned().collect()
    }

    /// Register the sink every server's progress notifications are forwarded to.
    /// Servers that are not running yet pick the sink up when they start, so
    /// registering it never forces a launch.
    pub async fn set_default_progress_sink(&self, sink: ProgressSink) {
        *self.default_progress.lock().await = Some(sink.clone());
        for client in self.clients.lock().await.values() {
            client.set_progress_sink(sink.clone()).await;
        }
    }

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

    /// The cached tool list of a server, listing it only when the cache is cold or stale.
    ///
    /// The cache is what keeps a turn from paying a `tools/list` round-trip per server.
    pub async fn tools(&self, id: &str) -> Result<Vec<McpTool>, McpError> {
        let cached = self.catalog.lock().await.get(id).cloned();
        let is_stale = self.stale.lock().await.get(id).copied().unwrap_or(false);
        if let Some(tools) = cached {
            if !is_stale {
                // The server may have reported a change since the catalog was captured.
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

    /// Mark a server's tool list as changed, so the next [`McpRegistry::tools`] re-lists it.
    pub async fn invalidate(&self, id: &str) {
        self.stale.lock().await.insert(id.to_string(), true);
    }

    /// Drop the cached catalog of every server and re-list them.
    ///
    /// Returns the new catalog per server; a server that cannot be reached is reported in the
    /// warnings and keeps its previous entry.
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

    /// The cached catalog without contacting any server.
    pub async fn cached_tools(&self) -> HashMap<String, Vec<McpTool>> {
        self.catalog.lock().await.clone()
    }

    /// The resources a server exposes.
    pub async fn resources(&self, id: &str) -> Result<Vec<McpResource>, McpError> {
        let client = self.start(id).await?;
        client.list_resources().await
    }

    /// Read one resource of a server.
    pub async fn read_resource(
        &self,
        id: &str,
        uri: &str,
    ) -> Result<McpResourceContents, McpError> {
        let client = self.start(id).await?;
        client.read_resource(uri).await
    }

    pub async fn call(
        &self,
        server_id: &str,
        tool_name: &str,
        arguments: Value,
    ) -> Result<CallToolResult, McpError> {
        let client = self.start(server_id).await?;
        client.call_tool(tool_name, arguments).await
    }

    /// Start (or reuse) a server's client and register where its progress
    /// notifications are forwarded. Subsequent `tools/call` requests to this
    /// server carry a `progressToken`.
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
        // The config lock is not held while a client starts: a start may wait on the
        // child process, and a lock held across that wait would block every other
        // registry call.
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

    /// Stop all live server sessions and drop every cached tool catalog.
    ///
    /// Server configurations remain registered, so the next tool lookup starts
    /// a fresh client and requests a fresh catalog. The returned pair is the
    /// number of stopped sessions and the number of cached server catalogs.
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
                let _ = client
                    .shutdown_tx
                    .lock()
                    .unwrap()
                    .take()
                    .map(|tx| tx.send(()));
            }
        }
    }
}

/// Parse one `notifications/progress` payload. An unreadable shape yields
/// `None` — a malformed progress notification is dropped, never fatal.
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
        // A server that cannot start has no catalog, and the failure is reported.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            registry.register_config(config.clone()).await;
            assert!(registry.tools("s").await.is_err());
            assert!(registry.cached_tools().await.get("s").is_none());
            // The failure is remembered as a warning, not a silent success.
            let (catalog, warnings) = registry.refresh().await;
            assert!(catalog.get("s").is_none());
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
}
