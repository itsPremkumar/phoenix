//! `phoenix acp` — the Agent Client Protocol server over stdio.
//!
//! An editor spawns this, negotiates the protocol, and then sends prompts. The prompts are
//! run by the same `AgentRunner` the headless interface uses, so the policy, the approvals,
//! the sandbox and the interruption semantics are identical.
//!
//! The wire format is newline-delimited JSON-RPC 2.0. A `session/prompt` returns when the
//! turn is over; the answer arrives as `session/update` notifications while it runs, so the
//! editor can show the work as it happens rather than after it.

use std::io::Write;
use std::sync::Arc;

use anyhow::Result;
use phoenix_a2a::{AcpAgent, AgentCard, ContentBlock, Dispatch, ModelInfo, PromptCapability};
use phoenix_agent::AgentRunner;
use phoenix_config::Config;
use phoenix_core::ThreadId;
use phoenix_storage::Store;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

use crate::exec::open_store;

/// The stop reason of a turn.
const STOP_REASON_END_TURN: &str = "end_turn";
const STOP_REASON_CANCELLED: &str = "cancelled";
const STOP_REASON_MAX_TURNS: &str = "max_turns";

/// Run the ACP server over stdio.
pub async fn serve() -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _ephemeral) = open_store(&config, false)?;
    let models: Vec<ModelInfo> = config
        .models
        .iter()
        .map(|model| ModelInfo {
            model_id: model.id.clone(),
            name: if model.display_name.is_empty() {
                model.id.clone()
            } else {
                model.display_name.clone()
            },
        })
        .collect();
    let mut card = AgentCard::phoenix(models);
    card.agent_capabilities.prompt_capabilities = vec![PromptCapability::Text];
    let mut acp = AcpAgent::new(card);

    let (tools, _host, _statuses) = crate::setup::build_tooling(&config, store.clone(), false)
        .await
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let models = phoenix_models::build_router(&config, None, None)
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let agent = Arc::new(AgentRunner::new(
        store.clone(),
        config.clone(),
        models,
        tools,
    ));
    // The ACP session ids map to Phoenix threads, so a prompt runs in a real thread and the
    // history is the same history the browser and the CLI see.
    let mut threads: std::collections::HashMap<String, ThreadId> = std::collections::HashMap::new();

    let stdin = tokio::io::stdin();
    let mut lines = tokio::io::BufReader::new(stdin).lines();
    let mut stdout = tokio::io::stdout();
    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let request: phoenix_a2a::Request = match serde_json::from_str(trimmed) {
            Ok(request) => request,
            Err(error) => {
                let response = phoenix_a2a::Response::fail(
                    None,
                    phoenix_a2a::Error {
                        code: -32700,
                        message: format!("the request is not valid JSON: {error}"),
                        data: None,
                    },
                );
                write_line(&mut stdout, &serde_json::to_value(&response)?).await?;
                continue;
            }
        };
        let is_notification = request.id.is_none();

        // A prompt runs a real turn, and its answer is streamed as notifications.
        if request.method == "session/prompt" {
            let params = request.params.clone().unwrap_or(serde_json::Value::Null);
            let session_id = params
                .get("sessionId")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string();
            let blocks: Vec<ContentBlock> = params
                .get("prompt")
                .cloned()
                .and_then(|value| serde_json::from_value(value).ok())
                .unwrap_or_default();
            let text = blocks
                .iter()
                .filter_map(|block| match block {
                    ContentBlock::Text { text } => Some(text.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            let thread_id = match threads.get(&session_id) {
                Some(thread_id) => *thread_id,
                None => {
                    let thread_id = ThreadId::new();
                    store
                        .create_thread(thread_id, Some(&session_id), None)
                        .await?;
                    threads.insert(session_id.clone(), thread_id);
                    thread_id
                }
            };
            let runner = agent.clone();
            let prompt = text.clone();
            let mut events = runner.execute_turn_stream(thread_id, prompt);
            let mut stop_reason = STOP_REASON_END_TURN.to_string();
            while let Some(event) = events.recv().await {
                let payload = match &event {
                    phoenix_agent::AgentStreamEvent::TextDelta { text, .. } => {
                        serde_json::json!({
                            "sessionUpdate": "agent_message_chunk",
                            "content": { "type": "text", "text": text },
                        })
                    }
                    phoenix_agent::AgentStreamEvent::ToolCallStarted { tool, .. } => {
                        serde_json::json!({
                            "sessionUpdate": "tool_call",
                            "title": tool,
                        })
                    }
                    phoenix_agent::AgentStreamEvent::ToolCallCompleted { tool, output, .. } => {
                        serde_json::json!({
                            "sessionUpdate": "tool_call_update",
                            "title": tool,
                            "content": { "type": "text", "text": output },
                        })
                    }
                    phoenix_agent::AgentStreamEvent::Error { message, cancelled } => {
                        if *cancelled {
                            stop_reason = STOP_REASON_CANCELLED.to_string();
                        }
                        serde_json::json!({
                            "sessionUpdate": "agent_message_chunk",
                            "content": { "type": "text", "text": message },
                        })
                    }
                    _ => continue,
                };
                let notification = serde_json::json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": { "sessionId": session_id, "update": payload },
                });
                write_line(&mut stdout, &notification).await?;
            }
            acp.finish_turn(&session_id);
            if !is_notification {
                let response = phoenix_a2a::Response::ok(
                    request.id.clone(),
                    serde_json::json!({ "stopReason": stop_reason }),
                );
                write_line(&mut stdout, &serde_json::to_value(&response)?).await?;
            }
            continue;
        }

        match acp.handle(&request) {
            Dispatch::Notification => {}
            Dispatch::Value(value) => {
                write_line(&mut stdout, &value).await?;
            }
        }
    }
    Ok(())
}

/// Write one JSON-RPC frame to the client.
///
/// The frame is one line: the protocol is newline-delimited, and a pretty-printed frame would
/// be read as several messages.
async fn write_line(stdout: &mut tokio::io::Stdout, value: &serde_json::Value) -> Result<()> {
    let mut line = serde_json::to_string(value)?;
    line.push('\n');
    stdout.write_all(line.as_bytes()).await?;
    stdout.flush().await?;
    Ok(())
}

/// The ACP startup configuration, printed by `phoenix acp --print-startup-config`.
pub fn startup_config() -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let card = AgentCard::phoenix(Vec::new());
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "name": card.name,
            "protocolVersion": phoenix_a2a::PROTOCOL_VERSION,
            "methods": phoenix_a2a::SUPPORTED_METHODS,
            "defaultModel": config.default_model,
            "database": config.database.url,
        }))?
    );
    Ok(())
}
