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
use phoenix_storage::{MessageRow, Store};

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

/// Run the app server until the client disconnects.
pub fn run() -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _ephemeral) = open_store(&config, false)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("cannot start the app-server runtime")?;
    runtime.block_on(serve(config, store))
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
        config,
        store,
        agent,
        threads: Vec::new(),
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
    config: Config,
    store: Store,
    agent: AgentRunner,
    threads: Vec<ThreadId>,
}

impl AppServer {
    async fn handle(&mut self, request: &Request, notifications: &mut Vec<Value>) -> Result<Value> {
        match request.method.as_str() {
            "initialize" => Ok(json!({
                "protocolVersion": "1.0",
                "serverInfo": { "name": "phoenix", "version": env!("CARGO_PKG_VERSION") },
                "capabilities": { "conversation": true, "turns": true, "interrupt": true },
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
                Ok(json!({ "threadId": thread_id.to_string() }))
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
                notifications.push(json!({
                    "jsonrpc": "2.0",
                    "method": "turnCompleted",
                    "params": {
                        "threadId": thread_id.to_string(),
                        "items": items_from_message(&row),
                    },
                }));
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
