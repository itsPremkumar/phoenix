use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};

use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use phoenix_agent::AgentRunner;
use phoenix_config::Config;
use phoenix_core::{ContentPart, ThreadId};
use phoenix_storage_surrealdb::{MessageRow, Store};
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinSet;
use tokio_util::codec::{FramedRead, LinesCodec, LinesCodecError};
use tokio_util::sync::CancellationToken;

pub use super::dynamic_tools::DynamicTool;
use super::dynamic_tools::{
    parse_registration, parse_response, DynamicToolBroker, DynamicToolCall, DynamicToolProxy,
    MAX_DYNAMIC_TOOLS,
};
use crate::exec::open_store;

/// Bound request memory before decoding an app-server JSONL frame. Dynamic
/// tool response fields have tighter limits at their protocol boundary.
const MAX_APP_SERVER_REQUEST_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, serde::Deserialize)]
pub struct Request {
    #[serde(default)]
    pub id: Value,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

use serde_json::{json, Value};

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

#[cfg(not(windows))]
pub async fn serve_daemon(socket_path: &std::path::Path) -> Result<()> {
    let config = Config::load().context("cannot load Phoenix configuration")?;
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
        if let Err(error) = serve_connection(config.clone(), store.clone(), reader, writer).await {
            if is_client_connection_end(&error) {
                tracing::debug!(%error, "app-server client connection ended");
                continue;
            }
            return Err(error);
        }
    }
}

#[cfg(unix)]
async fn bind_socket(path: &std::path::Path) -> Result<tokio::net::UnixListener> {
    tokio::net::UnixListener::bind(path).with_context(|| format!("cannot bind {}", path.display()))
}

#[cfg(unix)]
async fn accept_one(listener: &tokio::net::UnixListener) -> Result<tokio::net::UnixStream> {
    let (stream, _peer) = listener
        .accept()
        .await
        .context("cannot accept a connection")?;
    Ok(stream)
}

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
        if let Err(error) = serve_connection(config.clone(), store.clone(), reader, writer).await {
            if !is_client_connection_end(&error) {
                return Err(error);
            }
            tracing::debug!(%error, "app-server client connection ended");
        }
        server = ServerOptions::new()
            .create(&name)
            .with_context(|| format!("cannot create the named pipe {name}"))?;
    }
}

async fn daemon_state() -> Result<(Config, Store)> {
    let config = Config::load().context("cannot load Phoenix configuration")?;
    let (store, _ephemeral) = open_store(&config, false).await?;
    Ok((config, store))
}

async fn serve_connection<R, W>(config: Config, store: Store, reader: R, writer: W) -> Result<()>
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin + Send + 'static,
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
    let (dynamic_tool_broker, mut dynamic_tool_calls) = DynamicToolBroker::channel();
    let mut server = AppServer::new(store.clone(), agent, dynamic_tool_broker);
    let writer = Arc::new(AsyncMutex::new(writer));
    let mut turn_tasks = JoinSet::new();
    let _cancel_active_on_drop = CancelActiveTurnsOnDrop(server.active_turns.clone());
    let mut lines = FramedRead::new(
        reader,
        LinesCodec::new_with_max_length(MAX_APP_SERVER_REQUEST_BYTES),
    );
    loop {
        let line = tokio::select! {
            line = lines.next() => match line {
                Some(Ok(line)) => line,
                Some(Err(error)) => return Err(error.into()),
                None => break,
            },
            call = dynamic_tool_calls.recv() => {
                let call: DynamicToolCall = call
                    .context("dynamic tool callback channel closed while the app-server was active")?;
                let notification = json!({
                    "jsonrpc": "2.0",
                    "method": "dynamicTool/call",
                    "params": call,
                });
                write_json_lines(&writer, &[notification]).await?;
                continue;
            }
            result = turn_tasks.join_next(), if !turn_tasks.is_empty() => {
                result.context("app-server turn task failed")???;
                continue;
            }
        };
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
                write_json_lines(&writer, &[response]).await?;
                continue;
            }
        };
        if request.method == "shutdown" {
            let response = json!({ "jsonrpc": "2.0", "id": request.id, "result": { "ok": true } });
            write_json_lines(&writer, &[response]).await?;
            break;
        }
        if request.method == "sendUserTurn" {
            match server.start_turn(&request) {
                Ok(turn) => {
                    let turn_writer = writer.clone();
                    let active_turns = server.active_turns.clone();
                    let turn_store = server.store.clone();
                    let request_id = request.id.clone();
                    turn_tasks.spawn(async move {
                        let guard = ActiveTurnGuard {
                            active_turns,
                            thread_id: turn.thread_id.to_string(),
                            generation: turn.generation,
                        };
                        let result = complete_turn(&turn_store, turn).await;
                        drop(guard);
                        let mut output = Vec::new();
                        match result {
                            Ok((result, notification)) => {
                                if let Some(notification) = notification {
                                    output.push(notification);
                                }
                                output.push(json!({
                                    "jsonrpc": "2.0",
                                    "id": request_id,
                                    "result": result,
                                }));
                            }
                            Err(error) => output.push(json!({
                                "jsonrpc": "2.0",
                                "id": request_id,
                                "error": { "code": -32000, "message": error.to_string() },
                            })),
                        }
                        write_json_lines(&turn_writer, &output).await
                    });
                }
                Err(error) => {
                    let response = json!({
                        "jsonrpc": "2.0",
                        "id": request.id,
                        "error": { "code": -32000, "message": error.to_string() },
                    });
                    write_json_lines(&writer, &[response]).await?;
                }
            }
            continue;
        }
        let response = match server.handle(&request).await {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": request.id, "result": result }),
            Err(error) => json!({
                "jsonrpc": "2.0",
                "id": request.id,
                "error": { "code": -32000, "message": error.to_string() },
            }),
        };
        write_json_lines(&writer, &[response]).await?;
    }
    server.active_turns.cancel_all()?;
    while let Some(result) = turn_tasks.join_next().await {
        result.context("app-server turn task failed")??;
    }
    Ok(())
}

async fn write_json_lines<W>(writer: &Arc<AsyncMutex<W>>, values: &[Value]) -> Result<()>
where
    W: tokio::io::AsyncWrite + Unpin,
{
    let mut writer = writer.lock().await;
    for value in values {
        writer.write_all(value.to_string().as_bytes()).await?;
        writer.write_all(b"\n").await?;
    }
    writer.flush().await?;
    Ok(())
}

fn is_client_connection_end(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        let peer_closed = cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io_error| {
                matches!(
                    io_error.kind(),
                    std::io::ErrorKind::BrokenPipe
                        | std::io::ErrorKind::ConnectionAborted
                        | std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::NotConnected
                )
            });
        let request_too_large =
            cause
                .downcast_ref::<LinesCodecError>()
                .is_some_and(|codec_error| {
                    matches!(codec_error, LinesCodecError::MaxLineLengthExceeded)
                });
        peer_closed || request_too_large
    })
}

pub async fn run() -> Result<()> {
    let config = Config::load().context("cannot load Phoenix configuration")?;
    let (store, _ephemeral) = open_store(&config, false).await?;
    serve(config, store).await
}

pub fn print_startup_config() -> Result<()> {
    let config = Config::load().context("cannot load Phoenix configuration")?;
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
                "method": "dynamicTool/respond",
                "params": {"callId": "string", "content": "string", "structured": "json?", "isError": "bool?"},
                "result": {"accepted": "bool", "callId": "string"}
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
            },
            {
                "method": "dynamicTool/call",
                "params": {"callId": "string", "name": "string", "arguments": "json", "threadId": "string?", "runId": "string?", "toolCallId": "string?"}
            }
        ]
    })
}

pub fn print_contracts() -> Result<()> {
    println!("{}", serde_json::to_string_pretty(&contracts())?);
    Ok(())
}

async fn serve(config: Config, store: Store) -> Result<()> {
    serve_connection(config, store, tokio::io::stdin(), tokio::io::stdout()).await
}

pub struct AppServer {
    store: Store,
    agent: AgentRunner,
    threads: Vec<ThreadId>,
    subscribed: Vec<ThreadId>,
    dynamic_tools: Vec<DynamicTool>,
    dynamic_tool_broker: DynamicToolBroker,
    active_turns: ActiveTurnRegistry,
    next_turn_generation: u64,
}

#[derive(Clone, Default)]
struct ActiveTurnRegistry(Arc<StdMutex<HashMap<String, ActiveTurn>>>);

#[derive(Clone)]
struct ActiveTurn {
    generation: u64,
    cancellation: CancellationToken,
}

struct StartedTurn {
    thread_id: ThreadId,
    generation: u64,
    subscribed: bool,
    events: tokio::sync::mpsc::Receiver<phoenix_agent::AgentStreamEvent>,
}

struct ActiveTurnGuard {
    active_turns: ActiveTurnRegistry,
    thread_id: String,
    generation: u64,
}

impl Drop for ActiveTurnGuard {
    fn drop(&mut self) {
        if let Err(error) = self
            .active_turns
            .remove_if_current(&self.thread_id, self.generation)
        {
            tracing::error!(%error, "app-server turn registration cleanup failed");
        }
    }
}

struct CancelActiveTurnsOnDrop(ActiveTurnRegistry);

impl Drop for CancelActiveTurnsOnDrop {
    fn drop(&mut self) {
        if let Err(error) = self.0.cancel_all() {
            tracing::error!(%error, "app-server connection cancellation failed");
        }
    }
}

impl ActiveTurnRegistry {
    fn register(
        &self,
        thread_id: &str,
        generation: u64,
        cancellation: CancellationToken,
    ) -> Result<()> {
        let mut turns = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("active app-server turn registry is poisoned"))?;
        if turns.contains_key(thread_id) {
            bail!("a turn is already active for thread `{thread_id}`");
        }
        turns.insert(
            thread_id.to_string(),
            ActiveTurn {
                generation,
                cancellation,
            },
        );
        Ok(())
    }

    fn cancel(&self, thread_id: &str) -> Result<bool> {
        let turns = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("active app-server turn registry is poisoned"))?;
        let Some(turn) = turns.get(thread_id) else {
            return Ok(false);
        };
        turn.cancellation.cancel();
        Ok(true)
    }

    fn cancel_all(&self) -> Result<()> {
        let turns = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("active app-server turn registry is poisoned"))?;
        for turn in turns.values() {
            turn.cancellation.cancel();
        }
        Ok(())
    }

    fn remove_if_current(&self, thread_id: &str, generation: u64) -> Result<()> {
        let mut turns = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("active app-server turn registry is poisoned"))?;
        if turns
            .get(thread_id)
            .is_some_and(|turn| turn.generation == generation)
        {
            turns.remove(thread_id);
        }
        Ok(())
    }
}

impl AppServer {
    fn new(store: Store, agent: AgentRunner, dynamic_tool_broker: DynamicToolBroker) -> Self {
        Self {
            store,
            agent,
            threads: Vec::new(),
            subscribed: Vec::new(),
            dynamic_tools: Vec::new(),
            dynamic_tool_broker,
            active_turns: ActiveTurnRegistry::default(),
            next_turn_generation: 0,
        }
    }

    fn start_turn(&mut self, request: &Request) -> Result<StartedTurn> {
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
        let generation = self
            .next_turn_generation
            .checked_add(1)
            .context("app-server turn generation is exhausted")?;
        let cancellation = CancellationToken::new();
        self.active_turns
            .register(&thread_id.to_string(), generation, cancellation.clone())?;
        self.next_turn_generation = generation;
        let events = self
            .agent
            .execute_turn_stream_cancellable(thread_id, text, cancellation);
        Ok(StartedTurn {
            thread_id,
            generation,
            subscribed: self.subscribed.contains(&thread_id),
            events,
        })
    }

    async fn handle(&mut self, request: &Request) -> Result<Value> {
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
                let items = messages
                    .iter()
                    .map(|message| {
                        let text = message_text(&message.parts).with_context(|| {
                            format!("cannot read stored message `{}`", message.id)
                        })?;
                        Ok(json!({
                            "type": "threadItem",
                            "role": message.role,
                            "text": text,
                        }))
                    })
                    .collect::<Result<Vec<_>>>()?;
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
                let tools =
                    parse_registration(&request.params).map_err(|error| anyhow::anyhow!(error))?;
                let additions = tools
                    .iter()
                    .filter(|tool| {
                        !self
                            .dynamic_tools
                            .iter()
                            .any(|registered| registered.name == tool.name)
                    })
                    .count();
                if self.dynamic_tools.len().saturating_add(additions) > MAX_DYNAMIC_TOOLS {
                    bail!(
                        "the app-server cannot register more than {MAX_DYNAMIC_TOOLS} dynamic tools per connection"
                    );
                }

                let registry = self.agent.tool_registry();
                let mut new_tools = Vec::new();
                let mut plugins: Vec<Arc<dyn phoenix_plugins::PhoenixTool>> = Vec::new();
                let mut registered = Vec::new();
                for dynamic in tools {
                    if let Some(existing) = self
                        .dynamic_tools
                        .iter()
                        .find(|existing| existing.name == dynamic.name)
                    {
                        if existing != &dynamic {
                            bail!("dynamic tool `{}` is already registered with a different definition", dynamic.name);
                        }
                    } else {
                        if registry.is_registered(&dynamic.name) {
                            bail!("tool `{}` is already registered by Phoenix", dynamic.name);
                        }
                        plugins.push(Arc::new(DynamicToolProxy::new(
                            dynamic.clone(),
                            self.dynamic_tool_broker.clone(),
                        )));
                        new_tools.push(dynamic.clone());
                    }
                    registered.push(json!({ "name": dynamic.name }));
                }
                if !new_tools.is_empty() {
                    self.agent = self
                        .agent
                        .clone()
                        .with_plugin_tools(plugins)
                        .map_err(anyhow::Error::msg)?;
                    self.dynamic_tools.extend(new_tools);
                }
                Ok(json!({ "registered": registered }))
            }
            "dynamicTool/respond" => {
                let (call_id, output) =
                    parse_response(&request.params).map_err(|error| anyhow::anyhow!(error))?;
                self.dynamic_tool_broker
                    .respond(&call_id, output)
                    .map_err(anyhow::Error::msg)?;
                Ok(json!({ "accepted": true, "callId": call_id }))
            }
            "sendUserTurn" => {
                bail!("sendUserTurn must be dispatched through the app-server connection loop")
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
                if self.active_turns.cancel(&thread_id.to_string())? {
                    return Ok(json!({ "status": "cancelling" }));
                }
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

    pub fn dynamic_tool_specs(&self) -> Vec<phoenix_core::ToolSpec> {
        self.dynamic_tools.iter().map(DynamicTool::spec).collect()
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

async fn complete_turn(store: &Store, mut turn: StartedTurn) -> Result<(Value, Option<Value>)> {
    let (message_id, run_id) = loop {
        match turn.events.recv().await {
            Some(phoenix_agent::AgentStreamEvent::Completed { message_id, run_id }) => {
                break (message_id, run_id);
            }
            Some(phoenix_agent::AgentStreamEvent::Error { message, .. }) => {
                bail!("agent turn failed: {message}");
            }
            Some(_) => {}
            None => bail!("agent turn stream closed before a terminal event"),
        }
    };

    let notification = if turn.subscribed {
        let messages = store.list_messages(turn.thread_id, 200).await?;
        let message = messages
            .iter()
            .find(|message| message.id.as_str() == message_id.as_str())
            .context("completed agent message was not found in the conversation")?;
        let items = items_from_message(message)
            .with_context(|| format!("cannot read completed message `{}`", message.id))?;
        Some(json!({
            "jsonrpc": "2.0",
            "method": "turnCompleted",
            "params": {
                "threadId": turn.thread_id.to_string(),
                "items": items,
            },
        }))
    } else {
        None
    };
    Ok((
        json!({
            "threadId": turn.thread_id.to_string(),
            "status": "completed",
            "runId": run_id,
        }),
        notification,
    ))
}

fn message_text(parts: &str) -> Result<String> {
    serde_json::from_str::<Vec<ContentPart>>(parts)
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
        .context("stored message parts are malformed JSON")
}

fn items_from_message(row: &MessageRow) -> Result<Vec<Value>> {
    let mut items = Vec::new();
    let parts: Vec<ContentPart> = serde_json::from_str(&row.parts)
        .context("stored completed-message parts are malformed JSON")?;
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
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupt_cancels_the_active_turn_for_its_thread() {
        let registry = ActiveTurnRegistry::default();
        let cancellation = CancellationToken::new();
        assert!(registry
            .register("thread-1", 1, cancellation.clone())
            .is_ok());

        let cancelled = registry.cancel("thread-1");
        assert!(matches!(cancelled, Ok(true)));
        assert!(cancellation.is_cancelled());
    }

    #[test]
    fn a_second_active_turn_for_the_same_thread_is_refused() {
        let registry = ActiveTurnRegistry::default();
        assert!(registry
            .register("thread-1", 1, CancellationToken::new())
            .is_ok());

        let second = registry.register("thread-1", 2, CancellationToken::new());
        assert!(second.is_err());
    }

    #[test]
    fn stale_turn_cleanup_cannot_remove_a_newer_registration() {
        let registry = ActiveTurnRegistry::default();
        let new_token = CancellationToken::new();
        assert!(registry
            .register("thread-1", 1, CancellationToken::new())
            .is_ok());
        assert!(registry.remove_if_current("thread-1", 1).is_ok());
        assert!(registry.register("thread-1", 2, new_token.clone()).is_ok());
        assert!(registry.remove_if_current("thread-1", 1).is_ok());

        let cancelled = registry.cancel("thread-1");
        assert!(matches!(cancelled, Ok(true)));
        assert!(new_token.is_cancelled());
    }

    #[test]
    fn connection_drop_cancels_all_active_turns() {
        let registry = ActiveTurnRegistry::default();
        let first = CancellationToken::new();
        let second = CancellationToken::new();
        assert!(registry.register("thread-1", 1, first.clone()).is_ok());
        assert!(registry.register("thread-2", 2, second.clone()).is_ok());

        assert!(registry.cancel_all().is_ok());
        assert!(first.is_cancelled());
        assert!(second.is_cancelled());
    }

    #[test]
    fn daemon_connection_end_detection_accepts_peer_close_and_oversized_requests() {
        let broken_pipe = anyhow::Error::new(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "peer closed the stream",
        ));
        let invalid_data = anyhow::Error::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "malformed request",
        ));
        let oversized_request = anyhow::Error::new(LinesCodecError::MaxLineLengthExceeded);

        assert!(is_client_connection_end(&broken_pipe));
        assert!(!is_client_connection_end(&invalid_data));
        assert!(is_client_connection_end(&oversized_request));
    }

    #[tokio::test]
    async fn oversized_jsonl_request_is_rejected_by_the_frame_codec() -> Result<(), String> {
        let (mut writer, reader) = tokio::io::duplex(MAX_APP_SERVER_REQUEST_BYTES + 1);
        let oversized = vec![b'x'; MAX_APP_SERVER_REQUEST_BYTES + 1];
        writer
            .write_all(&oversized)
            .await
            .map_err(|error| format!("cannot write test frame: {error}"))?;

        let mut lines = FramedRead::new(
            reader,
            LinesCodec::new_with_max_length(MAX_APP_SERVER_REQUEST_BYTES),
        );
        let frame = lines
            .next()
            .await
            .ok_or_else(|| "frame codec ended without returning a result".to_string())?;
        assert!(matches!(frame, Err(LinesCodecError::MaxLineLengthExceeded)));
        Ok(())
    }

    #[test]
    fn stored_message_parts_fail_explicitly_when_corrupted() {
        assert!(message_text("not json").is_err());
        assert!(items_from_message(&MessageRow {
            id: "message-1".into(),
            thread_id: String::new(),
            role: String::new(),
            parts: "not json".into(),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            run_id: None,
            created_at: String::new(),
        })
        .is_err());
    }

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
            "dynamicTool/respond",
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
        assert_eq!(contract["notifications"][1]["method"], "dynamicTool/call");
    }
}
