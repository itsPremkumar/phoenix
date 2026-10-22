//! Model Context Protocol client over stdio JSON-RPC 2.0.
//!
//! Connects to MCP servers launched as child processes, speaks the MCP
//! protocol (`initialize`, `tools/list`, `tools/call`), and exposes the
//! remote tools under the local policy/approval/timeout pipeline as
//! `mcp.<server>.<tool>`.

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
pub struct McpTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallToolParams {
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallToolResult {
    pub content: Vec<ToolContent>,
    pub is_error: bool,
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

pub struct McpClient {
    config: McpServerConfig,
    child: Mutex<Child>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    reader_handle: tokio::task::JoinHandle<()>,
    pending: Arc<Mutex<HashMap<Value, PendingRequest>>>,
    next_id: Arc<Mutex<u64>>,
    initialized: Arc<Mutex<bool>>,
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
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel();
        let shutdown_tx = std::sync::Mutex::new(Some(shutdown_tx));

        let pending_clone = pending.clone();
        let server_id = config.id.clone();
        let reader_handle = tokio::spawn(async move {
            let mut reader = BufReader::new(stdout).lines();
            let exit_reason = loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break "MCP client shut down".to_string(),
                    line = reader.next_line() => {
                        match line {
                            Ok(Some(line)) if !line.trim().is_empty() => {
                                let value = match serde_json::from_str::<Value>(&line) {
                                    Ok(value) => value,
                                    Err(error) => {
                                        break format!("invalid JSON-RPC response: {error}");
                                    }
                                };
                                // Server notifications have no id and need no response here.
                                let Some(id) = value.get("id").cloned() else {
                                    continue;
                                };
                                let response = match serde_json::from_value::<JsonRpcResponse>(value) {
                                    Ok(response) => response,
                                    Err(error) => {
                                        if let Some(request) = pending_clone.lock().await.remove(&id) {
                                            let _ = request.sender.send(Err(McpError::Protocol(format!(
                                                "invalid response to {}: {error}", request.method
                                            ))));
                                        }
                                        continue;
                                    }
                                };
                                let mut pending = pending_clone.lock().await;
                                if let Some(request) = pending.remove(&response.id) {
                                    let result = match (response.result, response.error) {
                                        (Some(result), None) => Ok(result),
                                        (None, Some(error)) => Err(McpError::Protocol(format!(
                                            "{} failed: {} (code {})",
                                            request.method, error.message, error.code
                                        ))),
                                        _ => Err(McpError::Protocol(format!(
                                            "invalid response to {}", request.method
                                        ))),
                                    };
                                    let _ = request.sender.send(result);
                                }
                            }
                            Ok(Some(_)) => {} // Empty or whitespace-only line.
                            Ok(None) => break "server closed its output stream".to_string(),
                            Err(error) => break format!("cannot read server output: {error}"),
                        }
                    }
                }
            };
            let failure = format!("{server_id}: {exit_reason}");
            for (_, request) in pending_clone.lock().await.drain() {
                let _ = request.sender.send(Err(McpError::Exited(failure.clone())));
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
            shutdown_tx,
        };
        client.initialize().await?;
        Ok(client)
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
        let write_result = if let Some(stdin) = stdin.as_mut() {
            async {
                let line = serde_json::to_string(&request)?;
                stdin.write_all(line.as_bytes()).await?;
                stdin.write_all(b"\n").await?;
                stdin.flush().await?;
                Ok::<(), McpError>(())
            }
            .await
        } else {
            Err(McpError::NotRunning(self.config.id.clone()))
        };
        drop(stdin);
        if let Err(error) = write_result {
            self.pending.lock().await.remove(&request.id);
            return Err(error);
        }
        match tokio::time::timeout(Duration::from_secs(30), rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(McpError::Protocol("response channel closed".into())),
            Err(_) => {
                self.pending.lock().await.remove(&request.id);
                Err(McpError::Timeout)
            }
        }
    }

    async fn send_notification(&self, method: &str) -> Result<(), McpError> {
        let line = serde_json::to_vec(&serde_json::json!({
            "jsonrpc": "2.0",
            "method": method,
        }))?;
        let mut stdin = self.stdin.lock().await;
        let Some(stdin) = stdin.as_mut() else {
            return Err(McpError::NotRunning(self.config.id.clone()));
        };
        stdin.write_all(&line).await?;
        stdin.write_all(b"\n").await?;
        stdin.flush().await?;
        Ok(())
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
        self.send_notification("notifications/initialized").await?;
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

    pub async fn call_tool(
        &self,
        name: &str,
        arguments: Value,
    ) -> Result<CallToolResult, McpError> {
        let id = self.next_id().await;
        let request = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id,
            method: "tools/call".into(),
            params: Some(serde_json::to_value(CallToolParams {
                name: name.into(),
                arguments,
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
        let mut child = self.child.lock().await;
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

pub struct McpRegistry {
    clients: Arc<Mutex<HashMap<String, Arc<McpClient>>>>,
    configs: Arc<Mutex<HashMap<String, McpServerConfig>>>,
}

impl McpRegistry {
    pub fn new() -> Self {
        Self {
            clients: Arc::new(Mutex::new(HashMap::new())),
            configs: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub async fn register_config(&self, config: McpServerConfig) {
        self.configs.lock().await.insert(config.id.clone(), config);
    }

    /// The configured servers.
    pub async fn configured_servers(&self) -> Vec<McpServerConfig> {
        self.configs.lock().await.values().cloned().collect()
    }

    pub async fn start(&self, id: &str) -> Result<Arc<McpClient>, McpError> {
        let mut clients = self.clients.lock().await;
        if let Some(client) = clients.get(id) {
            return Ok(client.clone());
        }
        let config = self.configs.lock().await.get(id).cloned();
        let config = config.ok_or_else(|| McpError::NotConfigured(id.into()))?;
        let client = Arc::new(McpClient::spawn(config).await?);
        clients.insert(id.into(), client.clone());
        Ok(client)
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

    pub async fn list_all_tools(&self) -> HashMap<String, Vec<McpTool>> {
        let mut out = HashMap::new();
        let server_ids: Vec<String> = self.configs.lock().await.keys().cloned().collect();
        for id in server_ids {
            if let Ok(client) = self.start(&id).await {
                if let Ok(tools) = client.list_tools().await {
                    out.insert(id, tools);
                }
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

#[cfg(test)]
mod tests {
    use super::*;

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
            })
            .await;

        let tools = tokio::time::timeout(Duration::from_secs(1), registry.list_all_tools())
            .await
            .expect("registry listing must not deadlock on its config lock");
        assert!(tools.is_empty());
    }
}
