use std::sync::Arc;

use anyhow::{Context, Result};
use phoenix_core::ToolOutput;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

use crate::{JsonRpcError, JsonRpcRequest, JsonRpcResponse};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerRequest {
    pub jsonrpc: String,
    pub id: Value,
    pub method: String,
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

pub struct McpServer {
    id: String,
    tools: Vec<ServerTool>,
    executor: Arc<dyn Fn(String, Value) -> BoxFuture<Result<String>> + Send + Sync>,
}

impl std::fmt::Debug for McpServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpServer")
            .field("id", &self.id)
            .field("tools", &self.tools)
            .finish_non_exhaustive()
    }
}

pub type BoxFuture<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send>>;

impl McpServer {
    pub fn new<F>(id: impl Into<String>, tools: Vec<ServerTool>, executor: F) -> Self
    where
        F: Fn(String, Value) -> BoxFuture<Result<String>> + Send + Sync + 'static,
    {
        Self {
            id: id.into(),
            tools,
            executor: Arc::new(executor),
        }
    }

    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    #[must_use]
    pub fn tools(&self) -> &[ServerTool] {
        &self.tools
    }

    pub async fn handle(&self, request: &JsonRpcRequest) -> JsonRpcResponse {
        let result = match request.method.as_str() {
            "initialize" => Ok(json!({
                "protocolVersion": "2024-11-05",
                "serverInfo": { "name": self.id, "version": env!("CARGO_PKG_VERSION") },
                "capabilities": { "tools": {} },
            })),
            "tools/list" => Ok(json!({
                "tools": self.tools,
            })),
            "tools/call" => {
                let name = request
                    .params
                    .as_ref()
                    .and_then(|params| params.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let arguments = request
                    .params
                    .as_ref()
                    .and_then(|params| params.get("arguments"))
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                if self.tools.iter().any(|tool| tool.name == name) {
                    let executor = self.executor.clone();
                    match executor(name, arguments).await {
                        Ok(text) => Ok(json!({
                            "content": [{ "type": "text", "text": text }],
                            "isError": false,
                        })),
                        Err(error) => Ok(json!({
                            "content": [{ "type": "text", "text": error.to_string() }],
                            "isError": true,
                        })),
                    }
                } else {
                    Err(format!("unknown tool `{name}`"))
                }
            }
            other => Err(format!("unknown method `{other}`")),
        };
        match result {
            Ok(result) => JsonRpcResponse {
                jsonrpc: "2.0".into(),
                id: request.id.clone(),
                result: Some(result),
                error: None,
            },
            Err(message) => JsonRpcResponse {
                jsonrpc: "2.0".into(),
                id: request.id.clone(),
                result: None,
                error: Some(JsonRpcError {
                    code: -32601,
                    message,
                    data: None,
                }),
            },
        }
    }
}

/// # Errors
///
/// Returns an error when stdin/stdout cannot be read or written, or a request
/// cannot be serialized.
pub async fn serve_stdio(server: McpServer) -> Result<()> {
    let stdin = tokio::io::stdin();
    let mut reader = BufReader::new(stdin).lines();
    let mut stdout = tokio::io::stdout();
    while let Some(line) = reader.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<JsonRpcRequest>(&line) {
            Ok(request) => server.handle(&request).await,
            Err(error) => JsonRpcResponse {
                jsonrpc: "2.0".into(),
                id: Value::Null,
                result: None,
                error: Some(JsonRpcError {
                    code: -32700,
                    message: format!("parse error: {error}"),
                    data: None,
                }),
            },
        };
        let payload = serde_json::to_string(&response)?;
        stdout.write_all(payload.as_bytes()).await?;
        stdout.write_all(b"\n").await?;
        stdout.flush().await?;
    }
    Ok(())
}

/// # Errors
///
/// Returns an error when the child cannot be started or its stdio cannot be
/// used, or when the child exits unsuccessfully.
pub async fn serve_as_child(command: &str, args: &[String]) -> Result<()> {
    use std::process::Stdio;
    use tokio::process::Command;
    let mut child = Command::new(command)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("cannot start `{command}`"))?;
    let mut stdin = child.stdin.take().context("no stdin")?;
    let stdout = child.stdout.take().context("no stdout")?;
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut incoming = BufReader::new(tokio::io::stdin()).lines();
    let (response_tx, response_rx) = oneshot::channel::<()>();
    tokio::spawn(async move {
        while let Ok(Some(line)) = incoming.next_line().await {
            if line.trim().is_empty() {
                continue;
            }
            if stdin.write_all(line.as_bytes()).await.is_err()
                || stdin.write_all(b"\n").await.is_err()
            {
                break;
            }
        }
        let _ = response_tx.send(());
    });
    while let Some(line) = rx.recv().await {
        let mut stdout = std::io::stdout();
        std::io::Write::write_all(&mut stdout, line.as_bytes())?;
        std::io::Write::write_all(&mut stdout, b"\n")?;
    }
    let _ = response_rx.await;
    let status = child.wait().await?;
    if !status.success() {
        anyhow::bail!("the MCP server exited with {status}");
    }
    Ok(())
}

#[must_use]
pub fn server_tools(specs: &[phoenix_core::ToolSpec]) -> Vec<ServerTool> {
    specs
        .iter()
        .map(|spec| ServerTool {
            name: spec.name.clone(),
            description: spec.description.clone(),
            input_schema: spec.input_schema.clone(),
        })
        .collect()
}

#[must_use]
pub fn tool_output_text(output: &ToolOutput) -> String {
    if output.is_error {
        format!("error: {}", output.content)
    } else {
        output.content.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::RiskLevel;

    fn request(method: &str, params: Value) -> JsonRpcRequest {
        JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id: Value::Number(1.into()),
            method: method.into(),
            params: Some(params),
        }
    }

    #[tokio::test]
    async fn the_server_lists_and_calls_its_tools() {
        let tools = vec![ServerTool {
            name: "echo".into(),
            description: "echo the input".into(),
            input_schema: json!({"type": "object"}),
        }];
        let server = McpServer::new("phoenix", tools, |name: String, arguments: Value| {
            Box::pin(async move {
                assert_eq!(name, "echo");
                Ok(arguments["text"].as_str().unwrap_or("").to_string())
            })
        });

        let response = server.handle(&request("initialize", json!({}))).await;
        assert!(response.error.is_none());
        assert_eq!(
            response.result.unwrap()["serverInfo"]["name"],
            Value::String("phoenix".into())
        );

        let response = server.handle(&request("tools/list", json!({}))).await;
        let tools = response.result.unwrap();
        assert_eq!(tools["tools"][0]["name"], "echo");

        let response = server
            .handle(&request(
                "tools/call",
                json!({"name": "echo", "arguments": {"text": "hi"}}),
            ))
            .await;
        let result = response.result.unwrap();
        assert_eq!(result["content"][0]["text"], "hi");
        assert_eq!(result["isError"], false);

        let response = server
            .handle(&request(
                "tools/call",
                json!({"name": "nope", "arguments": {}}),
            ))
            .await;
        assert!(response.error.is_some());
    }

    #[test]
    fn the_server_tool_list_comes_from_the_catalog() {
        let specs = vec![phoenix_core::ToolSpec::new(
            "fs_read",
            "read a file",
            json!({"type": "object"}),
            RiskLevel::ReadOnly,
        )];
        let tools = server_tools(&specs);
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "fs_read");
    }
}
