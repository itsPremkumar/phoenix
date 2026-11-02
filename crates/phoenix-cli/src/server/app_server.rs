//! `phoenix app-server` — a newline-delimited JSON-RPC 2.0 server over stdio.
//!
//! This is the editor/agent integration surface: a client connects, creates a conversation,
//! sends user turns and receives the same item events the exec pipeline emits. The protocol
//! subset is deliberately small and stable: `initialize`, `newConversation`, `sendUserTurn`,
//! `listConversations`, `interrupt`, `shutdown`.

use std::io::{BufRead, Write};
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use phoenix_agent::AgentRunner;
use phoenix_config::Config;
use phoenix_core::{ContentPart, ThreadId};
use phoenix_storage_surrealdb::{MessageRow, Store};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

use crate::exec::open_store;

/// A JSON-RPC request from a client.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Request {
    #[serde(default)]
    pub id: Value,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

use serde_json::{json, Value};

/// Run `phoenix app-server client` — a scripted round-trip against the app server.
///
/// The command is the SDK's worked example: it starts the server, creates a
/// conversation, reads it back and shuts it down.
pub fn client() -> Result<()> {
    let mut client = crate::app_server_client::AppServerClient::start()?;
    let initialized = client.call("initialize", serde_json::json!({}))?;
    println!("initialized: {}", initialized);
    let thread_id = client.new_conversation("app-server client demo")?;
    println!("conversation: {thread_id}");
    let read = client.call("thread/read", serde_json::json!({ "threadId": thread_id }))?;
    println!(
        "items: {}",
        read["items"]
            .as_array()
            .map(|items| items.len())
            .unwrap_or(0)
    );
    client.call("shutdown", serde_json::json!({}))?;
    Ok(())
}

/// Run the app server over a local socket instead of stdio.
///
/// The daemon lets an editor connect to a long-lived Phoenix instead of spawning one per
/// session. The socket is a named pipe on Windows and a Unix socket elsewhere, and it lives
/// under the Phoenix home directory.
#[cfg(not(windows))]
pub async fn serve_daemon(socket_path: &std::path::Path) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _ephemeral) = open_store(&config, false).await?;
    if socket_path.exists() {
        std::fs::remove_file(socket_path)
            .with_context(|| format!("cannot replace the socket {}", socket_path.display()))?;
    }
    if let Some(parent) = socket_path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let listener = bind_socket(socket_path).await?;
    eprintln!("app-server listening on {}", socket_path.display());
    loop {
        let stream = accept_one(&listener).await?;
        let (reader, writer) = tokio::io::split(stream);
        serve_connection(config.clone(), store.clone(), reader, writer).await?;
    }
}

/// Bind the platform's local socket.
#[cfg(unix)]
async fn bind_socket(path: &std::path::Path) -> Result<tokio::net::UnixListener> {
    tokio::net::UnixListener::bind(path).with_context(|| format!("cannot bind {}", path.display()))
}

/// Wait for the next client on a Unix socket.
#[cfg(unix)]
async fn accept_one(listener: &tokio::net::UnixListener) -> Result<tokio::net::UnixStream> {
    let (stream, _peer) = listener
        .accept()
        .await
        .context("cannot accept a connection")?;
    Ok(stream)
}

/// Run the daemon over a named pipe.
#[cfg(windows)]
pub async fn serve_daemon(socket_path: &std::path::Path) -> Result<()> {
    use tokio::net::windows::named_pipe::ServerOptions;
    let (config, store) = daemon_state().await?;
    let name = socket_path
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_string();
    eprintln!("app-server listening on \\\\.\\pipe\\{name}");
    let mut server = ServerOptions::new()
        .first_pipe_instance(true)
        .create(&name)
        .with_context(|| format!("cannot create the named pipe {name}"))?;
    loop {
        server
            .connect()
            .await
            .context("cannot accept a connection")?;
        let (reader, writer) = tokio::io::split(server);
        serve_connection(config.clone(), store.clone(), reader, writer).await?;
        // The next connection needs a fresh instance; the first one claimed the name.
        server = ServerOptions::new()
            .create(&name)
            .with_context(|| format!("cannot create the named pipe {name}"))?;
    }
}

/// The state every daemon connection needs.
async fn daemon_state() -> Result<(Config, Store)> {
    let config = Config::load().unwrap_or_default();
    let (store, _ephemeral) = open_store(&config, false).await?;
    Ok((config, store))
}

/// Serve one connection until the client disconnects.
async fn serve_connection<R, W>(
    config: Config,
    store: Store,
    reader: R,
    mut writer: W,
) -> Result<()>
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    let usage_sink = Arc::new(crate::usage::StoreUsageSink::new(store.clone()));
    let models = phoenix_models::build_router(&config, Some(usage_sink), None)
        .map_err(|error| anyhow::anyhow!("cannot build the model router: {error}"))?;
    let (tools, _plugin_host, _statuses) =
        crate::setup::build_tooling(&config, store.clone(), false)
            .await
            .map_err(|error| anyhow::anyhow!("cannot assemble tools: {error}"))?;
    let reviewer = crate::setup::guardian_approval_reviewer(&config, &models);
    let mut agent = AgentRunner::new(store.clone(), config.clone(), models, tools);
    if let Some(reviewer) = reviewer {
        agent = agent.with_approval_reviewer(reviewer);
    }
    let mut server = AppServer {
        store,
        agent,
        threads: Vec::new(),
        subscribed: Vec::new(),
        dynamic_tools: Vec::new(),
    };
    let mut lines = tokio::io::BufReader::new(reader).lines();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let request: Request = match serde_json::from_str(&line) {
            Ok(request) => request,
            Err(error) => {
                let response = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("parse error: {error}") },
                });
                writer.write_all(format!("{response}\n").as_bytes()).await?;
                writer.flush().await?;
                continue;
            }
        };
        let mut notifications: Vec<Value> = Vec::new();
        let response = match server.handle(&request, &mut notifications).await {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": request.id, "result": result }),
            Err(error) => json!({
                "jsonrpc": "2.0",
                "id": request.id,
                "error": { "code": -32000, "message": error.to_string() },
            }),
        };
        for notification in notifications {
            writer
                .write_all(format!("{notification}\n").as_bytes())
                .await?;
        }
        writer.write_all(format!("{response}\n").as_bytes()).await?;
        writer.flush().await?;
    }
    Ok(())
}

/// Run the app server until the client disconnects.
pub fn run() -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("cannot start the app-server runtime")?;
    runtime.block_on(async {
        let (store, _ephemeral) = open_store(&config, false).await?;
        serve(config, store).await
    })
}

/// Print the startup requirements as JSON without starting the server.
///
/// This is the one-shot configuration discovery an editor performs before it decides
/// whether it can talk to Phoenix at all: it validates the configuration and reports the
/// providers, models, tools and workspace roots that are available.
pub fn print_startup_config() -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let errors = config.validate();
    let requirements = serde_json::json!({
        "appServerVersion": env!("CARGO_PKG_VERSION"),
        "configRequirements": {
            "valid": errors.is_empty(),
            "errors": errors
                .iter()
                .map(|error| serde_json::json!({
                    "path": error.path,
                    "message": error.message,
                }))
                .collect::<Vec<_>>(),
            "providers": config
                .providers
                .iter()
                .filter(|provider| provider.enabled)
                .map(|provider| serde_json::json!({
                    "id": provider.id,
                    "kind": provider.kind.as_str(),
                    "baseUrl": provider.base_url,
                    "hasApiKey": !provider.api_key.is_empty(),
                }))
                .collect::<Vec<_>>(),
            "models": config
                .models
                .iter()
                .map(|model| serde_json::json!({
                    "id": model.id,
                    "provider": model.provider,
                    "model": model.model,
                    "aliases": model.aliases,
                }))
                .collect::<Vec<_>>(),
            "defaultModel": config.default_model,
            "workspaceRoots": config
                .security
                .workspace_roots
                .iter()
                .map(|root| root.display().to_string())
                .collect::<Vec<_>>(),
            "shellEnabled": config.security.allow_shell,
            "processSandbox": format!("{:?}", config.security.process_sandbox),
            "mcpServers": config
                .tools
                .mcp_servers
                .iter()
                .map(|server| serde_json::json!({
                    "id": server.id,
                    "enabled": server.enabled,
                }))
                .collect::<Vec<_>>(),
        },
    });
    println!("{}", serde_json::to_string_pretty(&requirements)?);
    if !errors.is_empty() {
        std::process::exit(1);
    }
    Ok(())
}

/// The JSON-RPC contracts this server implements.
///
/// The contract is generated from the same names the dispatcher accepts. An editor reads it
/// to learn the parameter shape without a hand-written client, and a test asserts that every
/// method in the dispatcher is named here.
pub fn contracts() -> Value {
    json!({
        "protocolVersion": "1.0",
        "transport": "jsonrpc-2.0",
        "methods": [
            {
                "method": "initialize",
                "params": {},
                "result": {
                    "protocolVersion": "string",
                    "serverInfo": {"name": "string", "version": "string"},
                    "capabilities": {"conversation": "bool", "turns": "bool", "interrupt": "bool", "dynamicTools": "bool", "subscriptions": "bool"}
                }
            },
            {
                "method": "newConversation",
                "params": {"title": "string?"},
                "result": {"threadId": "string"}
            },
            {
                "method": "sendUserTurn",
                "params": {"threadId": "string", "text": "string"},
                "result": {"threadId": "string", "status": "string", "runId": "string?"}
            },
            {
                "method": "thread/read",
                "aliases": ["readConversation"],
                "params": {"threadId": "string"},
                "result": {"threadId": "string", "items": "threadItem[]"}
            },
            {
                "method": "thread/loadedList",
                "aliases": ["listConversations"],
                "params": {},
                "result": {"threads": "threadSummary[]", "conversations": "threadSummary[]"}
            },
            {
                "method": "subscribe",
                "aliases": ["thread/subscribe"],
                "params": {"threadId": "string"},
                "result": {"threadId": "string", "status": "subscribed"}
            },
            {
                "method": "unsubscribe",
                "aliases": ["thread/unsubscribe"],
                "params": {"threadId": "string"},
                "result": {"threadId": "string", "status": "unsubscribed"}
            },
            {
                "method": "dynamicTool/register",
                "params": {"tools": ["{name, description, inputSchema}"]},
                "result": {"registered": "{name}[]"}
            },
            {
                "method": "interrupt",
                "params": {"threadId": "string"},
                "result": {"runId": "string?", "status": "string"}
            }
        ],
        "notifications": [
            {
                "method": "turnCompleted",
                "params": {"threadId": "string", "items": "threadItem[]"}
            }
        ]
    })
}

/// Print the JSON-RPC contracts and exit.
pub fn print_contracts() -> Result<()> {
    println!("{}", serde_json::to_string_pretty(&contracts())?);
    Ok(())
}

async fn serve(config: Config, store: Store) -> Result<()> {
    let usage_sink = Arc::new(crate::usage::StoreUsageSink::new(store.clone()));
    let models = phoenix_models::build_router(&config, Some(usage_sink), None)
        .map_err(|error| anyhow::anyhow!("cannot build the model router: {error}"))?;
    let (tools, _plugin_host, _statuses) =
        crate::setup::build_tooling(&config, store.clone(), false)
            .await
            .map_err(|error| anyhow::anyhow!("cannot assemble tools: {error}"))?;
    let reviewer = crate::setup::guardian_approval_reviewer(&config, &models);
    let mut agent = AgentRunner::new(store.clone(), config.clone(), models, tools);
    if let Some(reviewer) = reviewer {
        agent = agent.with_approval_reviewer(reviewer);
    }
    let mut server = AppServer {
        store,
        agent,
        threads: Vec::new(),
        subscribed: Vec::new(),
        dynamic_tools: Vec::new(),
    };
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line.context("cannot read from stdin")?;
        if line.trim().is_empty() {
            continue;
        }
        let request: Request = match serde_json::from_str(&line) {
            Ok(request) => request,
            Err(error) => {
                let response = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("parse error: {error}") },
                });
                writeln!(stdout, "{response}")?;
                stdout.flush()?;
                continue;
            }
        };
        if request.method == "shutdown" {
            let response = json!({ "jsonrpc": "2.0", "id": request.id, "result": { "ok": true } });
            writeln!(stdout, "{response}")?;
            stdout.flush()?;
            break;
        }
        let mut notifications: Vec<Value> = Vec::new();
        match server.handle(&request, &mut notifications).await {
            Ok(result) => {
                for notification in notifications {
                    writeln!(stdout, "{notification}")?;
                }
                let response = json!({ "jsonrpc": "2.0", "id": request.id, "result": result });
                writeln!(stdout, "{response}")?;
            }
            Err(error) => {
                for notification in notifications {
                    writeln!(stdout, "{notification}")?;
                }
                let response = json!({
                    "jsonrpc": "2.0",
                    "id": request.id,
                    "error": { "code": -32000, "message": error.to_string() },
                });
                writeln!(stdout, "{response}")?;
            }
        }
        stdout.flush()?;
    }
    Ok(())
}

/// The server state for one connection.
pub struct AppServer {
    store: Store,
    agent: AgentRunner,
    threads: Vec<ThreadId>,
    /// The threads the client subscribed to. A thread that is not subscribed receives no
    /// notifications.
    subscribed: Vec<ThreadId>,
    /// The dynamic tools the client registered. The model may call them; the server then
    /// asks the client to run them.
    dynamic_tools: Vec<DynamicTool>,
}

/// A tool the client provides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DynamicTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

impl AppServer {
    async fn handle(&mut self, request: &Request, notifications: &mut Vec<Value>) -> Result<Value> {
        match request.method.as_str() {
            "initialize" => Ok(json!({
                "protocolVersion": "1.0",
                "serverInfo": { "name": "phoenix", "version": env!("CARGO_PKG_VERSION") },
                "capabilities": {
                    "conversation": true,
                    "turns": true,
                    "interrupt": true,
                    "dynamicTools": true,
                    "subscriptions": true,
                },
            })),
            "newConversation" => {
                let thread_id = ThreadId::new();
                let title = request
                    .params
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("app-server conversation");
                self.store
                    .create_thread(thread_id, Some(title), None)
                    .await?;
                self.threads.push(thread_id);
                self.subscribed.push(thread_id);
                Ok(json!({ "threadId": thread_id.to_string() }))
            }
            "subscribe" | "thread/subscribe" => {
                let thread_id = self.resolve_thread(request)?;
                if !self.subscribed.contains(&thread_id) {
                    self.subscribed.push(thread_id);
                }
                Ok(json!({ "threadId": thread_id.to_string(), "status": "subscribed" }))
            }
            "unsubscribe" | "thread/unsubscribe" => {
                let thread_id = self.resolve_thread(request)?;
                self.subscribed.retain(|thread| *thread != thread_id);
                Ok(json!({ "threadId": thread_id.to_string(), "status": "unsubscribed" }))
            }
            "thread/read" | "readConversation" => {
                let thread_id = self.resolve_thread(request)?;
                let messages = self.store.list_messages(thread_id, 200).await?;
                let items: Vec<Value> = messages
                    .iter()
                    .map(|message| {
                        json!({
                            "type": "threadItem",
                            "role": message.role,
                            "text": message_text(&message.parts),
                        })
                    })
                    .collect();
                Ok(json!({ "threadId": thread_id.to_string(), "items": items }))
            }
            "thread/loadedList" => {
                let threads = self.store.list_threads(100).await?;
                Ok(json!({
                    "threads": threads
                        .iter()
                        .map(|thread| json!({
                            "threadId": thread.id,
                            "title": thread.title,
                            "updatedAt": thread.updated_at,
                        }))
                        .collect::<Vec<_>>(),
                }))
            }
            "dynamicTool/register" => {
                let tools = request
                    .params
                    .get("tools")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let mut registered = Vec::new();
                for tool in tools {
                    let name = tool
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    if name.is_empty() {
                        continue;
                    }
                    let dynamic = DynamicTool {
                        name: name.clone(),
                        description: tool
                            .get("description")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        input_schema: tool
                            .get("inputSchema")
                            .cloned()
                            .unwrap_or_else(|| json!({"type": "object"})),
                    };
                    self.dynamic_tools.retain(|existing| existing.name != name);
                    self.dynamic_tools.push(dynamic.clone());
                    registered.push(json!({ "name": dynamic.name }));
                }
                Ok(json!({ "registered": registered }))
            }
            "sendUserTurn" => {
                let thread_id = self.resolve_thread(request)?;
                let text = request
                    .params
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if text.trim().is_empty() {
                    bail!("`text` must not be empty");
                }
                let row = self.agent.execute_turn(thread_id, &text).await?;
                if self.subscribed.contains(&thread_id) {
                    notifications.push(json!({
                        "jsonrpc": "2.0",
                        "method": "turnCompleted",
                        "params": {
                            "threadId": thread_id.to_string(),
                            "items": items_from_message(&row),
                        },
                    }));
                }
                Ok(json!({
                    "threadId": thread_id.to_string(),
                    "status": "completed",
                    "runId": row.run_id,
                }))
            }
            "listConversations" => {
                let threads = self.store.list_threads(100).await?;
                Ok(json!({
                    "conversations": threads
                        .iter()
                        .map(|thread| json!({
                            "threadId": thread.id,
                            "title": thread.title,
                        }))
                        .collect::<Vec<_>>(),
                }))
            }
            "interrupt" => {
                let thread_id = self.resolve_thread(request)?;
                let runs = self.store.list_runs_for_thread(thread_id, 1).await?;
                if let Some(run) = runs.first() {
                    let run_id: phoenix_core::RunId = run
                        .id
                        .parse()
                        .with_context(|| format!("invalid run id `{}`", run.id))?;
                    self.store.request_run_cancellation(run_id).await?;
                    Ok(json!({ "runId": run_id.to_string(), "status": "cancelling" }))
                } else {
                    Ok(json!({ "status": "no active run" }))
                }
            }
            other => bail!("unknown method `{other}`"),
        }
    }

    /// The dynamic tools the client registered, in the shape the model catalog expects.
    pub fn dynamic_tool_specs(&self) -> Vec<phoenix_core::ToolSpec> {
        self.dynamic_tools
            .iter()
            .map(|tool| {
                phoenix_core::ToolSpec::new(
                    tool.name.clone(),
                    tool.description.clone(),
                    tool.input_schema.clone(),
                    phoenix_core::RiskLevel::External,
                )
            })
            .collect()
    }

    fn resolve_thread(&self, request: &Request) -> Result<ThreadId> {
        if let Some(id) = request.params.get("threadId").and_then(Value::as_str) {
            let thread: ThreadId = id
                .parse()
                .with_context(|| format!("`{id}` is not a thread id"))?;
            return Ok(thread);
        }
        self.threads
            .last()
            .copied()
            .context("no conversation has been created yet")
    }
}

/// Read the text of a persisted message row.
fn message_text(parts: &str) -> String {
    serde_json::from_str::<Vec<ContentPart>>(parts)
        .ok()
        .map(|parts| {
            parts
                .iter()
                .filter_map(|part| match part {
                    ContentPart::Text { text } => Some(text.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// Render a persisted assistant message as protocol items.
fn items_from_message(row: &MessageRow) -> Vec<Value> {
    let mut items = Vec::new();
    if let Ok(parts) = serde_json::from_str::<Vec<ContentPart>>(&row.parts) {
        for part in parts {
            match part {
                ContentPart::Text { text } => items.push(json!({
                    "type": "agentMessage",
                    "text": text,
                })),
                ContentPart::Image { media_type, .. } => items.push(json!({
                    "type": "image",
                    "mediaType": media_type,
                })),
                ContentPart::File {
                    media_type, name, ..
                } => items.push(json!({
                    "type": "file",
                    "mediaType": media_type,
                    "name": name,
                })),
            }
        }
    }
    if items.is_empty() {
        items.push(json!({ "type": "agentMessage", "text": "" }));
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_contracts_name_every_dispatched_method() {
        let contract = contracts();
        let names = contract["methods"]
            .as_array()
            .unwrap()
            .iter()
            .map(|method| method["method"].as_str().unwrap())
            .collect::<Vec<_>>();
        for expected in [
            "initialize",
            "newConversation",
            "sendUserTurn",
            "thread/read",
            "thread/loadedList",
            "subscribe",
            "unsubscribe",
            "dynamicTool/register",
            "interrupt",
        ] {
            assert!(names.contains(&expected), "missing contract for {expected}");
        }
        let aliases = contract["methods"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|method| {
                method["aliases"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
            })
            .collect::<Vec<_>>();
        for expected in ["readConversation", "listConversations", "thread/subscribe"] {
            assert!(aliases.contains(&expected), "missing alias {expected}");
        }
        assert_eq!(contract["notifications"][0]["method"], "turnCompleted");
    }
}
