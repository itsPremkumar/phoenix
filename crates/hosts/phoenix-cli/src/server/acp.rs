use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;

pub use anyhow::Context;
use anyhow::Result;
use futures_util::Stream;
use phoenix_acp::{
    AcpBackend, AcpError, AcpEvent, AcpEventStream, AcpRole, ContentBlock, Outbound,
    PermissionOptionKind, PermissionOutcome, ReadTextFileRequest, RequestPermissionRequest,
    SessionConfigOption, SessionInfo, SessionListResponse, SessionMode, SessionModes,
    SessionRequest, SessionResponse, SessionUpdate, StopReason, ToolCall, ToolCallContent,
    ToolCallStatus, ToolCallUpdate, ToolKind, Usage,
};
use phoenix_agent::{
    AgentRunner, AgentStreamEvent, ApprovalReviewer, ReviewDecision,
    ToolCallStatus as PhoenixToolCallStatus,
};
use phoenix_config::Config;
use phoenix_core::ThreadId;
use phoenix_storage_surrealdb::Store;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::exec::open_store;

pub fn startup_config() -> Result<()> {
    let config = Config::load().context("cannot load Phoenix configuration")?;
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

pub async fn run() -> Result<()> {
    let config = Config::load().context("cannot load Phoenix configuration")?;
    let (store, _ephemeral) = open_store(&config, false).await?;
    let agent = build_agent(&config, store.clone()).await?;
    let backend = PhoenixBackend {
        agent,
        store,
        cwd: std::env::current_dir().ok(),
        active_turns: ActiveTurnRegistry::default(),
    };

    let (tx, _rx) = mpsc::unbounded_channel::<Outbound>();
    let server = Arc::new(phoenix_acp::AcpServer::new(Arc::new(backend), tx));
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();
    phoenix_acp::serve_with_prompt_limit(
        server,
        stdin,
        stdout,
        config.orchestrator.max_concurrency,
    )
    .await?;
    Ok(())
}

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

struct PhoenixBackend {
    agent: AgentRunner,
    store: Store,
    cwd: Option<std::path::PathBuf>,
    active_turns: ActiveTurnRegistry,
}

#[derive(Clone, Default)]
struct ActiveTurnRegistry {
    active: Arc<parking_lot::Mutex<HashMap<String, ActiveTurn>>>,
}

struct ActiveTurn {
    cancellation: CancellationToken,
    identity: Arc<()>,
}

struct ActiveTurnGuard {
    session_id: String,
    active: Arc<parking_lot::Mutex<HashMap<String, ActiveTurn>>>,
    cancellation: CancellationToken,
    identity: Arc<()>,
}

impl ActiveTurnRegistry {
    fn start(&self, session_id: &str) -> (CancellationToken, ActiveTurnGuard) {
        let cancellation = CancellationToken::new();
        let identity = Arc::new(());
        let previous = self.active.lock().insert(
            session_id.to_owned(),
            ActiveTurn {
                cancellation: cancellation.clone(),
                identity: Arc::clone(&identity),
            },
        );
        if let Some(previous) = previous {
            previous.cancellation.cancel();
        }
        let guard = ActiveTurnGuard {
            session_id: session_id.to_owned(),
            active: Arc::clone(&self.active),
            cancellation: cancellation.clone(),
            identity,
        };
        (cancellation, guard)
    }

    fn cancel(&self, session_id: &str) -> bool {
        let cancellation = self
            .active
            .lock()
            .get(session_id)
            .map(|turn| turn.cancellation.clone());
        if let Some(cancellation) = cancellation {
            cancellation.cancel();
            true
        } else {
            false
        }
    }
}

impl Drop for ActiveTurnGuard {
    fn drop(&mut self) {
        self.cancellation.cancel();
        let mut active = self.active.lock();
        let is_current = active
            .get(&self.session_id)
            .is_some_and(|turn| Arc::ptr_eq(&turn.identity, &self.identity));
        if is_current {
            active.remove(&self.session_id);
        }
    }
}

/// One tool-approval prompt travelling from the agent's approval gate to the
/// ACP event stream that carries it to the client.
struct PermissionPrompt {
    id: i64,
    request: RequestPermissionRequest,
}

/// Pending one-shot permission responders shared between the approval reviewer
/// that waits for the client's answer and the event stream that delivers it.
#[derive(Clone, Default)]
struct PendingPermissions {
    inner: Arc<parking_lot::Mutex<PendingPermissionsInner>>,
}

#[derive(Default)]
struct PendingPermissionsInner {
    next_id: i64,
    pending: HashMap<i64, oneshot::Sender<PermissionOutcome>>,
}

impl PendingPermissions {
    fn register(&self, respond: oneshot::Sender<PermissionOutcome>) -> Result<i64, AcpError> {
        let mut inner = self.inner.lock();
        let id = inner.next_id;
        let next = inner
            .next_id
            .checked_add(1)
            .ok_or_else(|| AcpError::internal("the ACP permission ID space is exhausted"))?;
        inner.next_id = next;
        inner.pending.insert(id, respond);
        Ok(id)
    }

    fn take(&self, id: i64) -> Option<oneshot::Sender<PermissionOutcome>> {
        self.inner.lock().pending.remove(&id)
    }

    #[cfg(test)]
    fn pending_len(&self) -> usize {
        self.inner.lock().pending.len()
    }
}

/// Removes a pending permission entry on every exit path: delivery failure,
/// turn cancellation and normal completion all drop this guard.
struct PendingPermissionGuard {
    permissions: PendingPermissions,
    id: i64,
}

impl Drop for PendingPermissionGuard {
    fn drop(&mut self) {
        drop(self.permissions.take(self.id));
    }
}

/// Bridges the agent's approval gate to the ACP client: the reviewer queues a
/// permission prompt on the turn's event stream and waits for the answer,
/// unless the turn is cancelled first.
struct AcpApprovalReviewer {
    session_id: String,
    prompts: mpsc::UnboundedSender<PermissionPrompt>,
    permissions: PendingPermissions,
    cancellation: CancellationToken,
}

impl ApprovalReviewer for AcpApprovalReviewer {
    fn review(
        &self,
        call: &phoenix_core::ToolCall,
        _reason: &str,
    ) -> Pin<Box<dyn std::future::Future<Output = ReviewDecision> + Send + '_>> {
        let request = permission_request(&self.session_id, &call.name, &call.arguments);
        let prompts = self.prompts.clone();
        let permissions = self.permissions.clone();
        let cancellation = self.cancellation.clone();
        Box::pin(async move {
            let (respond, response) = oneshot::channel();
            let Ok(id) = permissions.register(respond) else {
                return ReviewDecision::Denied;
            };
            let _pending = PendingPermissionGuard { permissions, id };
            if prompts.send(PermissionPrompt { id, request }).is_err() {
                return ReviewDecision::Denied;
            }
            tokio::select! {
                biased;
                () = cancellation.cancelled() => ReviewDecision::Denied,
                () = prompts.closed() => ReviewDecision::Denied,
                outcome = response => match outcome {
                    Ok(outcome) => permission_decision(outcome),
                    Err(_) => ReviewDecision::Denied,
                },
            }
        })
    }
}

/// Maps the client's typed outcome onto the agent's review decision. Unknown
/// options fail closed, and a cancelled round-trip is a denial.
fn permission_decision(outcome: PermissionOutcome) -> ReviewDecision {
    match outcome {
        PermissionOutcome::Selected { option_id } => {
            match default_permission_option_kind(&option_id) {
                Some(PermissionOptionKind::AllowOnce) => ReviewDecision::Approved,
                Some(PermissionOptionKind::AllowAlways) => ReviewDecision::ApprovedForSession,
                Some(PermissionOptionKind::RejectOnce | PermissionOptionKind::RejectAlways)
                | None => ReviewDecision::Denied,
            }
        }
        PermissionOutcome::Cancelled => ReviewDecision::Denied,
    }
}

fn default_permission_option_kind(option_id: &str) -> Option<PermissionOptionKind> {
    phoenix_acp::default_permission_options()
        .into_iter()
        .find(|option| option.option_id == option_id)
        .map(|option| option.kind)
}

impl PhoenixBackend {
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
        let (cancellation, active_turn) = self.active_turns.start(session_id);
        let permissions = PendingPermissions::default();
        let (prompt_sender, prompt_receiver) = mpsc::unbounded_channel();
        let reviewer = Arc::new(AcpApprovalReviewer {
            session_id: session_id.to_owned(),
            prompts: prompt_sender,
            permissions: permissions.clone(),
            cancellation: cancellation.clone(),
        });
        let agent = self.agent.clone().with_approval_reviewer(reviewer);
        let receiver = agent.execute_turn_stream_cancellable(thread_id, prompt, cancellation);
        Ok(Box::pin(stream_events(
            receiver,
            prompt_receiver,
            permissions,
            active_turn,
        )))
    }

    async fn cancel(&self, session_id: &str) -> Result<(), AcpError> {
        self.thread_id(session_id)?;
        self.active_turns.cancel(session_id);
        Ok(())
    }

    async fn read_text_file(&self, request: &ReadTextFileRequest) -> Result<String, AcpError> {
        let content = self
            .agent
            .tool_registry()
            .read_workspace_text(&request.path)
            .await
            .map_err(AcpError::refused)?;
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
        self.agent
            .tool_registry()
            .write_workspace_text(path, content)
            .await
            .map_err(AcpError::refused)
    }
}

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

enum TurnInput {
    Agent(Option<AgentStreamEvent>),
    Permission(Option<PermissionPrompt>),
}

fn stream_events(
    mut receiver: mpsc::Receiver<AgentStreamEvent>,
    mut prompts: mpsc::UnboundedReceiver<PermissionPrompt>,
    permissions: PendingPermissions,
    active_turn: ActiveTurnGuard,
) -> Pin<Box<dyn Stream<Item = AcpEvent> + Send>> {
    let cancellation = active_turn.cancellation.clone();
    Box::pin(async_stream::stream! {
        let _active_turn = active_turn;
        let mut cancelled = false;
        let mut terminal = false;
        let mut prompts_open = true;
        while !terminal {
            let next = tokio::select! {
                event = receiver.recv() => TurnInput::Agent(event),
                prompt = prompts.recv(), if prompts_open => TurnInput::Permission(prompt),
            };
            match next {
                TurnInput::Agent(Some(event)) => {
                    if let Some(event) = map_agent_event(event, &mut cancelled) {
                        terminal = is_terminal(&event);
                        yield event;
                    }
                }
                TurnInput::Agent(None) => break,
                TurnInput::Permission(Some(prompt)) => {
                    if cancelled || cancellation.is_cancelled() {
                        drop(permissions.take(prompt.id));
                        continue;
                    }
                    if let Some(respond) = permissions.take(prompt.id) {
                        if respond.is_closed() {
                            continue;
                        }
                        yield AcpEvent::Permission {
                            request: prompt.request,
                            respond,
                        };
                    }
                }
                TurnInput::Permission(None) => prompts_open = false,
            }
        }
        if cancelled && !terminal {
            yield AcpEvent::Completed {
                stop_reason: StopReason::Cancelled,
                usage: None,
            };
        }
    })
}

fn is_terminal(event: &AcpEvent) -> bool {
    matches!(event, AcpEvent::Completed { .. } | AcpEvent::Failed(_))
}

fn map_agent_event(event: AgentStreamEvent, cancelled: &mut bool) -> Option<AcpEvent> {
    match event {
        AgentStreamEvent::TextDelta { text, .. } if !text.is_empty() => Some(AcpEvent::Message {
            role: AcpRole::Agent,
            content: ContentBlock::Text { text },
        }),
        AgentStreamEvent::ToolCallStarted {
            call_id,
            tool,
            arguments,
            ..
        } => Some(AcpEvent::ToolCall(ToolCall {
            tool_call_id: call_id,
            title: tool.clone(),
            kind: Some(tool_kind(&tool)),
            status: ToolCallStatus::Pending,
            content: Vec::new(),
            locations: Vec::new(),
            raw_input: Some(arguments),
            raw_output: None,
        })),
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
                PhoenixToolCallStatus::Failed
                | PhoenixToolCallStatus::Declined
                | PhoenixToolCallStatus::Aborted => ToolCallStatus::Failed,
            };
            let content = if output.is_empty() {
                Vec::new()
            } else {
                vec![ToolCallContent::Content {
                    content: ContentBlock::Text { text: output },
                }]
            };
            Some(AcpEvent::ToolCallUpdate(ToolCallUpdate {
                tool_call_id: call_id,
                title: Some(tool),
                kind: None,
                status: Some(acp_status),
                content,
                locations: Vec::new(),
                raw_input: None,
                raw_output: structured
                    .map(|value| serde_json::json!({ "is_error": is_error, "output": value })),
            }))
        }
        AgentStreamEvent::Completed { .. } => Some(AcpEvent::Completed {
            stop_reason: if *cancelled {
                StopReason::Cancelled
            } else {
                StopReason::EndTurn
            },
            usage: Some(Usage::default()),
        }),
        AgentStreamEvent::Error {
            cancelled: true, ..
        } => {
            *cancelled = true;
            None
        }
        AgentStreamEvent::Error {
            message,
            cancelled: false,
        } => Some(AcpEvent::Failed(message)),
        AgentStreamEvent::TextDelta { .. }
        | AgentStreamEvent::Started { .. }
        | AgentStreamEvent::TurnDiff { .. }
        | AgentStreamEvent::ContextFragments { .. } => None,
    }
}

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

fn default_config_options() -> Vec<SessionConfigOption> {
    phoenix_acp::default_config_options(None)
}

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

pub type Update = SessionUpdate;

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;

    #[test]
    fn cancel_signals_the_active_turn_and_cleanup_removes_it() {
        let registry = ActiveTurnRegistry::default();
        let (cancellation, active_turn) = registry.start("session-1");

        assert!(registry.cancel("session-1"));
        assert!(cancellation.is_cancelled());

        drop(active_turn);
        assert!(!registry.cancel("session-1"));
    }

    #[test]
    fn dropping_the_stream_guard_cancels_the_turn() {
        let registry = ActiveTurnRegistry::default();
        let (cancellation, active_turn) = registry.start("session-1");

        drop(active_turn);

        assert!(cancellation.is_cancelled());
        assert!(!registry.cancel("session-1"));
    }

    #[test]
    fn stale_turn_cleanup_does_not_remove_a_replacement() {
        let registry = ActiveTurnRegistry::default();
        let (previous, previous_guard) = registry.start("session-1");
        let (current, current_guard) = registry.start("session-1");

        assert!(previous.is_cancelled());
        drop(previous_guard);
        assert!(registry.cancel("session-1"));
        assert!(current.is_cancelled());

        drop(current_guard);
        assert!(!registry.cancel("session-1"));
    }

    #[tokio::test]
    async fn cancelled_agent_turn_finishes_with_cancelled_stop_reason() {
        let (sender, receiver) = mpsc::channel(1);
        let sent = sender
            .send(AgentStreamEvent::Error {
                message: "the turn was cancelled".into(),
                cancelled: true,
            })
            .await;
        assert!(sent.is_ok());
        drop(sender);

        let registry = ActiveTurnRegistry::default();
        let (_, active_turn) = registry.start("session-1");
        let (_prompt_sender, prompt_receiver) = mpsc::unbounded_channel();
        let mut events = stream_events(
            receiver,
            prompt_receiver,
            PendingPermissions::default(),
            active_turn,
        );
        let mut event_count = 0;
        while let Some(event) = events.next().await {
            event_count += 1;
            assert!(matches!(
                event,
                AcpEvent::Completed {
                    stop_reason: StopReason::Cancelled,
                    ..
                }
            ));
        }

        assert_eq!(event_count, 1);
    }

    fn permission_reviewer(
        prompts: mpsc::UnboundedSender<PermissionPrompt>,
        permissions: PendingPermissions,
        cancellation: CancellationToken,
    ) -> AcpApprovalReviewer {
        AcpApprovalReviewer {
            session_id: "session-1".into(),
            prompts,
            permissions,
            cancellation,
        }
    }

    fn tool_call() -> phoenix_core::ToolCall {
        phoenix_core::ToolCall {
            id: "call-1".into(),
            name: "shell_exec".into(),
            arguments: serde_json::json!({"program": "cargo", "args": ["test"]}),
        }
    }

    #[test]
    fn selected_permission_options_map_to_allow_and_deny() {
        assert_eq!(
            permission_decision(PermissionOutcome::Selected {
                option_id: "allow_once".into()
            }),
            ReviewDecision::Approved
        );
        assert_eq!(
            permission_decision(PermissionOutcome::Selected {
                option_id: "allow_always".into()
            }),
            ReviewDecision::ApprovedForSession
        );
        for option_id in ["reject_once", "reject_always", "not_an_offered_option"] {
            assert_eq!(
                permission_decision(PermissionOutcome::Selected {
                    option_id: option_id.into()
                }),
                ReviewDecision::Denied,
                "{option_id}"
            );
        }
        assert_eq!(
            permission_decision(PermissionOutcome::Cancelled),
            ReviewDecision::Denied
        );
    }

    #[tokio::test]
    async fn an_allowed_permission_approves_the_call_and_clears_the_pending_entry() {
        let permissions = PendingPermissions::default();
        let (sender, mut prompts) = mpsc::unbounded_channel();
        let reviewer = permission_reviewer(sender, permissions.clone(), CancellationToken::new());
        let call = tool_call();
        let mut review = reviewer.review(&call, "needs approval");
        let prompt = tokio::select! {
            prompt = prompts.recv() => prompt,
            decision = &mut review => panic!("the review finished before asking: {decision:?}"),
        }
        .expect("a permission prompt");
        let respond = permissions.take(prompt.id).expect("a pending responder");
        assert!(respond
            .send(PermissionOutcome::Selected {
                option_id: "allow_once".into()
            })
            .is_ok());

        assert_eq!(review.await, ReviewDecision::Approved);
        assert_eq!(permissions.pending_len(), 0);
    }

    #[tokio::test]
    async fn a_rejected_permission_denies_the_call() {
        let permissions = PendingPermissions::default();
        let (sender, mut prompts) = mpsc::unbounded_channel();
        let reviewer = permission_reviewer(sender, permissions.clone(), CancellationToken::new());
        let call = tool_call();
        let mut review = reviewer.review(&call, "needs approval");
        let prompt = tokio::select! {
            prompt = prompts.recv() => prompt,
            decision = &mut review => panic!("the review finished before asking: {decision:?}"),
        }
        .expect("a permission prompt");
        let respond = permissions.take(prompt.id).expect("a pending responder");
        assert!(respond
            .send(PermissionOutcome::Selected {
                option_id: "reject_once".into()
            })
            .is_ok());

        assert_eq!(review.await, ReviewDecision::Denied);
        assert_eq!(permissions.pending_len(), 0);
    }

    #[tokio::test]
    async fn cancelling_the_turn_abandons_the_permission_wait() {
        let permissions = PendingPermissions::default();
        let (sender, mut prompts) = mpsc::unbounded_channel();
        let cancellation = CancellationToken::new();
        let reviewer = permission_reviewer(sender, permissions.clone(), cancellation.clone());
        let call = tool_call();
        let mut review = reviewer.review(&call, "needs approval");
        let prompt = tokio::select! {
            prompt = prompts.recv() => prompt,
            decision = &mut review => panic!("the review finished before asking: {decision:?}"),
        }
        .expect("a permission prompt");
        assert_eq!(permissions.pending_len(), 1);

        cancellation.cancel();

        assert_eq!(review.await, ReviewDecision::Denied);
        assert_eq!(permissions.pending_len(), 0);
        assert!(permissions.take(prompt.id).is_none());
    }

    #[tokio::test]
    async fn dropping_the_permission_stream_cleans_the_pending_entry() {
        let permissions = PendingPermissions::default();
        let (sender, mut prompts) = mpsc::unbounded_channel();
        let reviewer = permission_reviewer(sender, permissions.clone(), CancellationToken::new());
        let call = tool_call();
        let mut review = reviewer.review(&call, "needs approval");
        let prompt = tokio::select! {
            prompt = prompts.recv() => prompt,
            decision = &mut review => panic!("the review finished before asking: {decision:?}"),
        }
        .expect("a permission prompt");
        assert_eq!(permissions.pending_len(), 1);

        drop(prompts);
        drop(prompt);

        assert_eq!(review.await, ReviewDecision::Denied);
        assert_eq!(permissions.pending_len(), 0);
    }

    #[tokio::test]
    async fn failed_permission_delivery_cleans_the_pending_entry() {
        let permissions = PendingPermissions::default();
        let (sender, receiver) = mpsc::unbounded_channel();
        drop(receiver);
        let reviewer = permission_reviewer(sender, permissions.clone(), CancellationToken::new());
        let call = tool_call();

        assert_eq!(
            reviewer.review(&call, "needs approval").await,
            ReviewDecision::Denied
        );
        assert_eq!(permissions.pending_len(), 0);
    }

    #[tokio::test]
    async fn a_queued_permission_prompt_is_delivered_by_the_stream() {
        let permissions = PendingPermissions::default();
        let (prompt_sender, prompt_receiver) = mpsc::unbounded_channel();
        let (agent_sender, agent_receiver) = mpsc::channel(1);
        let registry = ActiveTurnRegistry::default();
        let (_, active_turn) = registry.start("session-1");
        let mut events = stream_events(
            agent_receiver,
            prompt_receiver,
            permissions.clone(),
            active_turn,
        );

        let (respond, response) = oneshot::channel();
        let id = permissions.register(respond).expect("a permission id");
        assert!(prompt_sender
            .send(PermissionPrompt {
                id,
                request: permission_request(
                    "session-1",
                    "shell_exec",
                    &serde_json::json!({"program": "cargo"}),
                ),
            })
            .is_ok());

        let event = events.next().await.expect("a permission event");
        let AcpEvent::Permission { respond, .. } = event else {
            panic!("expected a permission event");
        };
        let answer = PermissionOutcome::Selected {
            option_id: "allow_once".into(),
        };
        assert!(respond.send(answer.clone()).is_ok());
        assert_eq!(response.await, Ok(answer));

        drop(agent_sender);
        assert!(events.next().await.is_none());
    }

    #[test]
    fn exhausted_permission_ids_are_refused() {
        let permissions = PendingPermissions::default();
        permissions.inner.lock().next_id = i64::MAX;
        let (respond, _response) = oneshot::channel();

        let error = permissions
            .register(respond)
            .expect_err("the permission ID space is exhausted");

        assert!(error.message.contains("exhausted"));
        assert_eq!(permissions.pending_len(), 0);
    }

    #[tokio::test]
    async fn a_cancelled_error_before_completion_keeps_the_cancelled_stop_reason() {
        let (sender, receiver) = mpsc::channel(4);
        assert!(sender
            .try_send(AgentStreamEvent::Error {
                message: "the turn was cancelled".into(),
                cancelled: true,
            })
            .is_ok());
        assert!(sender
            .try_send(AgentStreamEvent::Completed {
                message_id: "message-1".into(),
                run_id: "run-1".into(),
            })
            .is_ok());
        drop(sender);

        let registry = ActiveTurnRegistry::default();
        let (_, active_turn) = registry.start("session-1");
        let (_prompt_sender, prompt_receiver) = mpsc::unbounded_channel();
        let mut events = stream_events(
            receiver,
            prompt_receiver,
            PendingPermissions::default(),
            active_turn,
        );
        let mut terminals = Vec::new();
        while let Some(event) = events.next().await {
            if is_terminal(&event) {
                terminals.push(event);
            }
        }

        assert_eq!(terminals.len(), 1);
        assert!(matches!(
            terminals.first(),
            Some(AcpEvent::Completed {
                stop_reason: StopReason::Cancelled,
                ..
            })
        ));
    }

    #[tokio::test]
    async fn a_completed_turn_followed_by_a_cancelled_error_has_one_terminal_event() {
        let (sender, receiver) = mpsc::channel(4);
        assert!(sender
            .try_send(AgentStreamEvent::Completed {
                message_id: "message-1".into(),
                run_id: "run-1".into(),
            })
            .is_ok());
        assert!(sender
            .try_send(AgentStreamEvent::Error {
                message: "the turn was cancelled".into(),
                cancelled: true,
            })
            .is_ok());
        drop(sender);

        let registry = ActiveTurnRegistry::default();
        let (_, active_turn) = registry.start("session-1");
        let (_prompt_sender, prompt_receiver) = mpsc::unbounded_channel();
        let mut events = stream_events(
            receiver,
            prompt_receiver,
            PendingPermissions::default(),
            active_turn,
        );
        let mut terminals = Vec::new();
        while let Some(event) = events.next().await {
            if is_terminal(&event) {
                terminals.push(event);
            }
        }

        assert_eq!(terminals.len(), 1);
        assert!(matches!(
            terminals.first(),
            Some(AcpEvent::Completed {
                stop_reason: StopReason::EndTurn,
                ..
            })
        ));
    }
}
