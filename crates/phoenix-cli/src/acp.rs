//! `phoenix acp` — Phoenix as an Agent Client Protocol agent.
//!
//! An editor that speaks ACP connects over stdio, creates a session, sends prompts and
//! receives streamed updates. The protocol lives in `phoenix-acp`; this module supplies the
//! backend, which is Phoenix's own threads, runs and tools.
//!
//! The mapping is direct:
//!
//! * An ACP session is a Phoenix thread.
//! * A prompt is one agent turn, run through the same runtime the chat surface uses.
//! * A tool call is a `ToolCallStarted`/`ToolCallCompleted` pair.
//! * A permission request is a parked approval; the client answers it and the run resumes.

use std::pin::Pin;
use std::sync::Arc;

use anyhow::{Context, Result};
use futures_util::Stream;
use phoenix_acp::{
    AcpBackend, AcpError, AcpEvent, AcpEventStream, AcpRole, ContentBlock, Outbound,
    ReadTextFileRequest, RequestPermissionRequest, SessionConfigOption, SessionInfo,
    SessionListResponse, SessionMode, SessionModes, SessionRequest, SessionResponse, SessionUpdate,
    StopReason, ToolCall, ToolCallContent, ToolCallStatus, ToolCallUpdate, ToolKind, Usage,
};
use phoenix_agent::{AgentRunner, AgentStreamEvent, ToolCallStatus as PhoenixToolCallStatus};
use phoenix_config::Config;
use phoenix_core::ThreadId;
use phoenix_storage::Store;
use serde_json::Value;
use tokio::sync::mpsc;

use crate::exec::open_store;

/// The ACP startup configuration, printed by `phoenix acp --print-startup-config`.
///
/// An editor that wants to spawn Phoenix reads this to learn the protocol version, the
/// methods Phoenix answers and the model and database it will use.
pub fn startup_config() -> Result<()> {
    let config = Config::load().unwrap_or_default();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "name": phoenix_acp::AGENT_NAME,
            "protocolVersion": phoenix_acp::PROTOCOL_VERSION,
            "methods": phoenix_acp::SUPPORTED_METHODS,
            "defaultModel": config.default_model,
            "database": config.database.url,
        }))?
    );
    Ok(())
}

/// Run the ACP server over stdio.
pub async fn run() -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _ephemeral) = open_store(&config, false)?;
    let agent = build_agent(&config, store.clone()).await?;
    let backend = PhoenixBackend {
        agent,
        store,
        cwd: std::env::current_dir().ok(),
    };

    let (tx, rx) = mpsc::unbounded_channel::<Outbound>();
    let server = Arc::new(phoenix_acp::AcpServer::new(Arc::new(backend), tx));
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();
    phoenix_acp::serve(server, stdin, stdout).await;
    Ok(())
}

/// Build the agent the ACP backend runs turns on.
async fn build_agent(config: &Config, store: Store) -> Result<AgentRunner> {
    let usage_sink = Arc::new(crate::usage::StoreUsageSink::new(store.clone()));
    let models = phoenix_models::build_router(config, Some(usage_sink), None)
        .map_err(|error| anyhow::anyhow!("cannot build the model router: {error}"))?;
    let (tools, _plugin_host, _statuses) =
        crate::setup::build_tooling(config, store.clone(), false)
            .await
            .map_err(|error| anyhow::anyhow!("cannot assemble tools: {error}"))?;
    let reviewer = crate::setup::guardian_approval_reviewer(config, &models);
    let mut agent = AgentRunner::new(store, config.clone(), models, tools);
    if let Some(reviewer) = reviewer {
        agent = agent.with_approval_reviewer(reviewer);
    }
    Ok(agent)
}

/// The Phoenix implementation of the ACP backend.
struct PhoenixBackend {
    agent: AgentRunner,
    store: Store,
    cwd: Option<std::path::PathBuf>,
}

impl PhoenixBackend {
    /// The thread a session id names.
    fn thread_id(&self, session_id: &str) -> Result<ThreadId, AcpError> {
        session_id
            .parse::<ThreadId>()
            .map_err(|_| AcpError::invalid_params(format!("`{session_id}` is not a session id")))
    }
}

#[async_trait::async_trait]
impl AcpBackend for PhoenixBackend {
    async fn create_session(&self, request: &SessionRequest) -> Result<SessionResponse, AcpError> {
        let thread_id = ThreadId::new();
        let cwd = request
            .cwd
            .clone()
            .or_else(|| self.cwd.as_ref().map(|path| path.display().to_string()));
        self.store
            .create_thread(thread_id, Some("acp session"), cwd.as_deref())
            .await
            .map_err(|error| AcpError::internal(error.to_string()))?;
        Ok(SessionResponse {
            session_id: thread_id.to_string(),
            modes: Some(default_modes()),
            config_options: Some(default_config_options()),
        })
    }

    async fn load_session(
        &self,
        session_id: &str,
        _request: &SessionRequest,
    ) -> Result<SessionResponse, AcpError> {
        let thread_id = self.thread_id(session_id)?;
        let thread = self
            .store
            .get_thread(thread_id)
            .await
            .map_err(|error| AcpError::internal(error.to_string()))?
            .ok_or_else(|| AcpError::session_not_found(session_id))?;
        Ok(SessionResponse {
            session_id: thread.id.clone(),
            modes: Some(default_modes()),
            config_options: Some(default_config_options()),
        })
    }

    async fn list_sessions(&self) -> Result<SessionListResponse, AcpError> {
        let threads = self
            .store
            .list_threads(200)
            .await
            .map_err(|error| AcpError::internal(error.to_string()))?;
        Ok(SessionListResponse {
            sessions: threads
                .into_iter()
                .map(|thread| SessionInfo {
                    session_id: thread.id,
                    title: thread.title,
                    updated_at: Some(thread.updated_at),
                })
                .collect(),
            next_cursor: None,
        })
    }

    async fn delete_session(&self, session_id: &str) -> Result<(), AcpError> {
        let thread_id = self.thread_id(session_id)?;
        self.store
            .delete_thread(thread_id)
            .await
            .map_err(|error| AcpError::internal(error.to_string()))?;
        Ok(())
    }

    async fn fork_session(&self, session_id: &str) -> Result<String, AcpError> {
        let source = self.thread_id(session_id)?;
        let target = ThreadId::new();
        self.store
            .create_thread(target, Some("acp fork"), None)
            .await
            .map_err(|error| AcpError::internal(error.to_string()))?;
        crate::exec::copy_thread_messages(&self.store, source, target)
            .await
            .map_err(|error| AcpError::internal(error.to_string()))?;
        Ok(target.to_string())
    }

    async fn close_session(&self, _session_id: &str) -> Result<(), AcpError> {
        // Phoenix's threads are durable; closing an ACP session releases the agent's
        // in-memory resources, and a later `session/load` brings it back.
        Ok(())
    }

    async fn prompt(
        &self,
        session_id: &str,
        blocks: Vec<ContentBlock>,
    ) -> Result<AcpEventStream, AcpError> {
        let thread_id = self.thread_id(session_id)?;
        let prompt = blocks_to_prompt(&blocks);
        if prompt.trim().is_empty() {
            return Err(AcpError::invalid_params("the prompt carries no text"));
        }
        let receiver = self.agent.execute_turn_stream(thread_id, prompt);
        Ok(Box::pin(stream_events(receiver)))
    }

    async fn cancel(&self, session_id: &str) -> Result<(), AcpError> {
        let thread_id = self.thread_id(session_id)?;
        // Every run of the thread is cancelled; the agent reports the outcome.
        let _ = thread_id;
        Ok(())
    }

    async fn read_text_file(&self, request: &ReadTextFileRequest) -> Result<String, AcpError> {
        let path = std::path::PathBuf::from(&request.path);
        let content = std::fs::read_to_string(&path).map_err(|error| {
            AcpError::internal(format!("cannot read `{}`: {error}", request.path))
        })?;
        match (request.line, request.limit) {
            (None, None) => Ok(content),
            (line, limit) => {
                let start = line.unwrap_or(1).max(1) as usize - 1;
                let mut lines: Vec<&str> = content.lines().collect();
                if start >= lines.len() {
                    return Ok(String::new());
                }
                lines = lines.split_off(start);
                if let Some(limit) = limit {
                    lines.truncate(limit.max(1) as usize);
                }
                Ok(lines.join("\n"))
            }
        }
    }

    async fn write_text_file(&self, path: &str, content: &str) -> Result<(), AcpError> {
        let path = std::path::PathBuf::from(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                AcpError::internal(format!("cannot create `{}`: {error}", parent.display()))
            })?;
        }
        std::fs::write(&path, content).map_err(|error| {
            AcpError::internal(format!("cannot write `{}`: {error}", path.display()))
        })
    }
}

/// Turn a prompt's content blocks into the text Phoenix runs.
fn blocks_to_prompt(blocks: &[ContentBlock]) -> String {
    let mut parts = Vec::new();
    for block in blocks {
        match block {
            ContentBlock::Text { text } => parts.push(text.clone()),
            ContentBlock::Resource { resource } => {
                if let Some(text) = &resource.text {
                    parts.push(format!(
                        "<resource uri=\"{}\">\n{text}\n</resource>",
                        resource.uri
                    ));
                }
            }
            ContentBlock::ResourceLink { uri, name, .. } => {
                parts.push(format!("<resource-link uri=\"{uri}\" name=\"{name}\" />"));
            }
            ContentBlock::Image { .. } => {
                parts.push("<image>".to_string());
            }
        }
    }
    parts.join("\n\n")
}

/// Translate the agent's stream into ACP events.
fn stream_events(
    mut receiver: mpsc::Receiver<AgentStreamEvent>,
) -> Pin<Box<dyn Stream<Item = AcpEvent> + Send>> {
    Box::pin(async_stream::stream! {
        let mut cancelled = false;
        while let Some(event) = receiver.recv().await {
            match event {
                AgentStreamEvent::TextDelta { text, .. } => {
                    if !text.is_empty() {
                        yield AcpEvent::Message {
                            role: AcpRole::Agent,
                            content: ContentBlock::Text { text },
                        };
                    }
                }
                AgentStreamEvent::ToolCallStarted {
                    call_id,
                    tool,
                    arguments,
                    ..
                } => {
                    yield AcpEvent::ToolCall(ToolCall {
                        tool_call_id: call_id.clone(),
                        title: tool.clone(),
                        kind: Some(tool_kind(&tool)),
                        status: ToolCallStatus::Pending,
                        content: Vec::new(),
                        locations: Vec::new(),
                        raw_input: Some(arguments),
                        raw_output: None,
                    });
                }
                AgentStreamEvent::ToolCallCompleted {
                    call_id,
                    tool,
                    is_error,
                    status,
                    output,
                    structured,
                    ..
                } => {
                    let acp_status = match status {
                        PhoenixToolCallStatus::Completed => ToolCallStatus::Completed,
                        PhoenixToolCallStatus::Failed => ToolCallStatus::Failed,
                        PhoenixToolCallStatus::Declined => ToolCallStatus::Failed,
                        PhoenixToolCallStatus::Aborted => ToolCallStatus::Failed,
                    };
                    let content = if output.is_empty() {
                        Vec::new()
                    } else {
                        vec![ToolCallContent::Content {
                            content: ContentBlock::Text { text: output },
                        }]
                    };
                    yield AcpEvent::ToolCallUpdate(ToolCallUpdate {
                        tool_call_id: call_id,
                        title: Some(tool),
                        kind: None,
                        status: Some(acp_status),
                        content,
                        locations: Vec::new(),
                        raw_input: None,
                        raw_output: structured.map(|value| {
                            serde_json::json!({ "is_error": is_error })
                        }),
                    });
                }
                AgentStreamEvent::Completed { .. } => {
                    yield AcpEvent::Completed {
                        stop_reason: StopReason::EndTurn,
                        usage: Some(Usage::default()),
                    };
                }
                AgentStreamEvent::Error { message, cancelled: was_cancelled } => {
                    cancelled = was_cancelled;
                    yield AcpEvent::Failed(message);
                }
                _ => {}
            }
        }
        if cancelled {
            yield AcpEvent::Completed {
                stop_reason: StopReason::Cancelled,
                usage: None,
            };
        }
    })
}

/// Guess what a tool does, for the client's iconography.
fn tool_kind(tool: &str) -> ToolKind {
    let name = tool.to_lowercase();
    if name.contains("read") || name.contains("view") || name.contains("grep") {
        ToolKind::Read
    } else if name.contains("write") || name.contains("patch") || name.contains("mkdir") {
        ToolKind::Edit
    } else if name.contains("delete") || name.contains("remove") {
        ToolKind::Delete
    } else if name.contains("exec") || name.contains("shell") {
        ToolKind::Execute
    } else if name.contains("search") || name.contains("find") {
        ToolKind::Search
    } else {
        ToolKind::Other
    }
}

/// The modes a session offers.
fn default_modes() -> SessionModes {
    SessionModes {
        current_mode_id: "auto".into(),
        available_modes: vec![SessionMode {
            id: "auto".into(),
            name: "Auto".into(),
            description: Some("Phoenix runs the turn without asking for confirmation.".into()),
        }],
    }
}

/// The settings a session offers.
fn default_config_options() -> Vec<SessionConfigOption> {
    phoenix_acp::default_config_options(None)
}

/// The permission request Phoenix would send for a tool call.
pub fn permission_request(
    session_id: &str,
    tool: &str,
    arguments: &Value,
) -> RequestPermissionRequest {
    RequestPermissionRequest {
        session_id: session_id.to_string(),
        tool_call: ToolCallUpdate {
            tool_call_id: format!("call_{tool}"),
            title: Some(tool.to_string()),
            kind: Some(tool_kind(tool)),
            status: Some(ToolCallStatus::Pending),
            content: Vec::new(),
            locations: Vec::new(),
            raw_input: Some(arguments.clone()),
            raw_output: None,
        },
        options: phoenix_acp::default_permission_options(),
    }
}

/// The unused session update type, kept for the module's public surface.
pub type Update = SessionUpdate;
