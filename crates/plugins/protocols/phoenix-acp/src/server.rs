use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::Stream;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::core::{flags, AcpCore, CoreRoute, WireProfile};
use crate::error::{code, AcpError};
use crate::protocol::{
    method, ContentBlock, ElicitationOutcome, Implementation, InitializeRequest,
    InitializeResponse, PermissionOption, PermissionOptionKind, PermissionOutcome, PromptRequest,
    PromptResponse, ReadTextFileRequest, RequestPermissionRequest, RequestPermissionResponse,
    ServerAnswer, SessionConfigOption, SessionConfigOptionChoice, SessionInfo, SessionListResponse,
    SessionMode, SessionModes, SessionRequest, SessionResponse, StopReason, ToolCall,
    ToolCallStatus, ToolCallUpdate, ToolKind, Usage, AGENT_NAME, PROTOCOL_VERSION,
};
use crate::rpc::{Outbound, Request, ResponseError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcpRole {
    User,
    Agent,
}

#[derive(Debug)]
pub enum AcpEvent {
    Message {
        role: AcpRole,
        content: ContentBlock,
    },
    Thought(String),
    ToolCall(ToolCall),
    ToolCallUpdate(ToolCallUpdate),
    Permission {
        request: RequestPermissionRequest,
        respond: oneshot::Sender<crate::protocol::PermissionOutcome>,
    },
    Elicitation {
        request: crate::protocol::ElicitationRequest,
        respond: oneshot::Sender<crate::protocol::ElicitationOutcome>,
    },
    Usage {
        used: u64,
        context_limit: Option<u64>,
    },
    Plan(crate::protocol::Plan),
    Completed {
        stop_reason: StopReason,
        usage: Option<Usage>,
    },
    Failed(String),
}

pub type AcpEventStream = Pin<Box<dyn Stream<Item = AcpEvent> + Send>>;

#[async_trait]
pub trait AcpBackend: Send + Sync + 'static {
    async fn create_session(&self, request: &SessionRequest) -> Result<SessionResponse, AcpError>;

    async fn load_session(
        &self,
        session_id: &str,
        request: &SessionRequest,
    ) -> Result<SessionResponse, AcpError>;

    async fn list_sessions(&self) -> Result<SessionListResponse, AcpError>;

    async fn delete_session(&self, session_id: &str) -> Result<(), AcpError>;

    async fn fork_session(&self, session_id: &str) -> Result<String, AcpError>;

    async fn close_session(&self, session_id: &str) -> Result<(), AcpError>;

    async fn prompt(
        &self,
        session_id: &str,
        blocks: Vec<ContentBlock>,
    ) -> Result<AcpEventStream, AcpError>;

    async fn cancel(&self, session_id: &str) -> Result<(), AcpError>;

    async fn read_text_file(&self, request: &ReadTextFileRequest) -> Result<String, AcpError>;

    async fn write_text_file(&self, path: &str, content: &str) -> Result<(), AcpError>;
}

struct ServerState<B: AcpBackend> {
    backend: Arc<B>,
    pending: std::sync::Mutex<HashMap<i64, oneshot::Sender<ServerAnswer>>>,
    active_prompts: std::sync::Mutex<HashMap<String, ActivePrompt>>,
    next_request_id: std::sync::atomic::AtomicI64,
    client_capabilities: std::sync::Mutex<crate::protocol::ClientCapabilities>,
}

struct ActivePrompt {
    cancellation: CancellationToken,
    identity: Arc<()>,
}

struct ActivePromptGuard<B: AcpBackend> {
    state: Arc<ServerState<B>>,
    session_id: String,
    cancellation: CancellationToken,
    identity: Arc<()>,
}

pub(crate) struct PromptRegistration<B: AcpBackend> {
    cancellation: CancellationToken,
    guard: ActivePromptGuard<B>,
}

enum PromptEventDisposition {
    Continue,
    Completed {
        stop_reason: StopReason,
        usage: Option<Usage>,
    },
    Failed(String),
    Cancelled,
}

struct PendingRequestGuard<B: AcpBackend> {
    state: Arc<ServerState<B>>,
    id: i64,
}

impl<B: AcpBackend> Drop for PendingRequestGuard<B> {
    fn drop(&mut self) {
        match self.state.pending.lock() {
            Ok(mut pending) => {
                drop(pending.remove(&self.id));
            }
            Err(_) => {
                tracing::error!(
                    request_id = self.id,
                    "ACP pending request cleanup failed because the registry is poisoned"
                );
            }
        }
    }
}

impl<B: AcpBackend> Drop for ActivePromptGuard<B> {
    fn drop(&mut self) {
        self.cancellation.cancel();
        match self.state.active_prompts.lock() {
            Ok(mut active) => {
                let is_current = active
                    .get(&self.session_id)
                    .is_some_and(|prompt| Arc::ptr_eq(&prompt.identity, &self.identity));
                if is_current {
                    active.remove(&self.session_id);
                }
            }
            Err(_) => {
                tracing::error!(session_id = %self.session_id, "ACP active prompt cleanup failed because the registry is poisoned");
            }
        }
    }
}

/// Number of queued stdio messages before producers wait for client output capacity.
pub(crate) const TRANSPORT_OUTBOUND_QUEUE_CAPACITY: usize = 8;

enum OutboundSender {
    Unbounded(mpsc::UnboundedSender<Outbound>),
    Bounded(mpsc::Sender<Outbound>),
}

impl OutboundSender {
    async fn send(&self, message: Outbound) -> Result<(), Box<mpsc::error::SendError<Outbound>>> {
        match self {
            Self::Unbounded(sender) => sender.send(message).map_err(Box::new),
            Self::Bounded(sender) => sender.send(message).await.map_err(Box::new),
        }
    }
}

pub struct AcpServer<B: AcpBackend> {
    state: Arc<ServerState<B>>,
    outbound: OutboundSender,
    /// Per-server override for `protocols.acp.use_core`. `None` resolves via
    /// `core::flags` (process override, then env var, then legacy default).
    use_core: Option<bool>,
}

impl<B: AcpBackend> AcpServer<B> {
    pub fn new(backend: Arc<B>, outbound: mpsc::UnboundedSender<Outbound>) -> Self {
        Self {
            state: Arc::new(ServerState {
                backend,
                pending: std::sync::Mutex::new(HashMap::new()),
                active_prompts: std::sync::Mutex::new(HashMap::new()),
                next_request_id: std::sync::atomic::AtomicI64::new(1),
                client_capabilities: std::sync::Mutex::new(
                    crate::protocol::ClientCapabilities::default(),
                ),
            }),
            outbound: OutboundSender::Unbounded(outbound),
            use_core: None,
        }
    }

    pub fn with_outbound(&self, outbound: mpsc::UnboundedSender<Outbound>) -> Self {
        Self {
            state: self.state.clone(),
            outbound: OutboundSender::Unbounded(outbound),
            use_core: self.use_core,
        }
    }

    pub(crate) fn with_bounded_outbound(&self, outbound: mpsc::Sender<Outbound>) -> Self {
        Self {
            state: Arc::clone(&self.state),
            outbound: OutboundSender::Bounded(outbound),
            use_core: self.use_core,
        }
    }

    /// Turns the core-backed dispatch on or off for this server instance.
    pub fn with_use_core(mut self, enabled: bool) -> Self {
        self.use_core = Some(enabled);
        self
    }

    /// Effective flag value for this server.
    #[must_use]
    pub fn uses_core(&self) -> bool {
        self.use_core
            .unwrap_or_else(|| flags::use_core(WireProfile::AcpStdio))
    }

    pub fn backend(&self) -> &Arc<B> {
        &self.state.backend
    }

    pub async fn handle(&self, request: Request) {
        self.handle_with_prompt_registration(request, None).await;
    }

    pub(crate) fn register_prompt(
        &self,
        session_id: &str,
    ) -> Result<PromptRegistration<B>, AcpError> {
        let cancellation = CancellationToken::new();
        let identity = Arc::new(());
        let previous = self
            .state
            .active_prompts
            .lock()
            .map_err(|_| AcpError::internal("the ACP active prompt registry is poisoned"))?
            .insert(
                session_id.to_owned(),
                ActivePrompt {
                    cancellation: cancellation.clone(),
                    identity: Arc::clone(&identity),
                },
            );
        if let Some(previous) = previous {
            previous.cancellation.cancel();
        }
        Ok(PromptRegistration {
            cancellation: cancellation.clone(),
            guard: ActivePromptGuard {
                state: Arc::clone(&self.state),
                session_id: session_id.to_owned(),
                cancellation: cancellation.clone(),
                identity,
            },
        })
    }

    pub(crate) async fn handle_reserved_prompt(
        &self,
        request: Request,
        registration: PromptRegistration<B>,
    ) {
        self.handle_with_prompt_registration(request, Some(registration))
            .await;
    }

    async fn handle_with_prompt_registration(
        &self,
        request: Request,
        prompt_registration: Option<PromptRegistration<B>>,
    ) {
        let id = request.id.clone();
        let method_name = request.method.clone();
        let params = request.params.clone();

        if method_name == method::SESSION_CANCEL {
            if let Some(session_id) = params.get("sessionId").and_then(Value::as_str) {
                self.cancel_prompt(session_id);
                if let Err(error) = self.state.backend.cancel(session_id).await {
                    tracing::warn!(%session_id, error = %error, "the session could not be cancelled");
                }
            }
            return;
        }

        let result = self
            .dispatch(&method_name, params, prompt_registration)
            .await;
        let Some(id) = id else {
            return;
        };
        match result {
            Ok(value) => {
                if self.outbound.send(Outbound::ok(id, value)).await.is_err() {
                    tracing::debug!(
                        "ACP response channel closed before a success response was sent"
                    );
                }
            }
            Err(error) => {
                if self.outbound.send(Outbound::err(id, error)).await.is_err() {
                    tracing::debug!(
                        "ACP response channel closed before an error response was sent"
                    );
                }
            }
        }
    }

    pub fn handle_response(&self, id: i64, result: Option<Value>, error: Option<ResponseError>) {
        if let Some(value) = result.as_ref() {
            if value.get("outcome").is_some() {
                let outcome = match serde_json::from_value::<RequestPermissionResponse>(
                    value.clone(),
                ) {
                    Ok(response) => response.outcome,
                    Err(parse_error) => {
                        tracing::warn!(request_id = id, %parse_error, "ACP permission response was malformed; cancelling it");
                        PermissionOutcome::Cancelled
                    }
                };
                self.resolve_answer(id, ServerAnswer::Permission(outcome));
                return;
            }
            if value.get("action").is_some() {
                let action = value
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("cancel");
                let content = value.get("content").cloned();
                let outcome = match action {
                    "accept" => ElicitationOutcome::Accepted(content.unwrap_or(Value::Null)),
                    "decline" => ElicitationOutcome::Declined,
                    _ => ElicitationOutcome::Cancelled,
                };
                self.resolve_answer(id, ServerAnswer::Elicitation(outcome));
                return;
            }
        }
        if let Some(error) = error {
            tracing::warn!(request_id = id, code = error.code, message = %error.message, "ACP client rejected an agent request");
        } else {
            tracing::warn!(
                request_id = id,
                "ACP client returned an empty or unrecognized agent response"
            );
        }
        self.resolve_answer(id, ServerAnswer::Permission(PermissionOutcome::Cancelled));
    }

    fn resolve(&self, id: i64, answer: ServerAnswer) -> Result<(), AcpError> {
        let sender = self
            .state
            .pending
            .lock()
            .map_err(|_| AcpError::internal("the ACP pending request registry is poisoned"))?
            .remove(&id);
        if let Some(sender) = sender {
            if sender.send(answer).is_err() {
                tracing::debug!(
                    request_id = id,
                    "ACP request waiter stopped before its response arrived"
                );
            }
        }
        Ok(())
    }

    fn resolve_answer(&self, id: i64, answer: ServerAnswer) {
        if let Err(error) = self.resolve(id, answer) {
            tracing::error!(request_id = id, %error, "ACP client response could not be resolved");
        }
    }

    fn register_pending(
        &self,
        id: i64,
        sender: oneshot::Sender<ServerAnswer>,
    ) -> Result<PendingRequestGuard<B>, AcpError> {
        let mut pending = self
            .state
            .pending
            .lock()
            .map_err(|_| AcpError::internal("the ACP pending request registry is poisoned"))?;
        match pending.entry(id) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(sender);
            }
            std::collections::hash_map::Entry::Occupied(_) => {
                return Err(AcpError::internal("the ACP request ID was already pending"));
            }
        }
        drop(pending);
        Ok(PendingRequestGuard {
            state: self.state.clone(),
            id,
        })
    }

    /// Flag-gated entry point. With `protocols.acp.use_core=false` (the
    /// default) every request takes the legacy path unchanged. When enabled,
    /// `AcpCore` resolves the method family and profile policy before the
    /// existing backend is invoked; pending one-shot correlation for
    /// permission/elicitation round-trips is untouched.
    async fn dispatch(
        &self,
        method_name: &str,
        params: Value,
        prompt_registration: Option<PromptRegistration<B>>,
    ) -> Result<Value, AcpError> {
        let core = AcpCore::new(WireProfile::AcpStdio);
        if self.uses_core() {
            return self
                .dispatch_core(core, method_name, params, prompt_registration)
                .await;
        }
        self.dispatch_legacy(method_name, params, prompt_registration)
            .await
    }

    async fn dispatch_core(
        &self,
        core: AcpCore,
        method_name: &str,
        params: Value,
        prompt_registration: Option<PromptRegistration<B>>,
    ) -> Result<Value, AcpError> {
        let route = core.route(method_name);
        if !core.accepts_inbound(method_name) {
            return Err(AcpError::method_not_found(method_name));
        }
        match route {
            CoreRoute::SessionSetMode => Ok(json!({})),
            CoreRoute::TerminalUnsupported => Err(AcpError::new(
                code::INVALID_PARAMS,
                format!("`{method_name}` is not supported by this agent"),
            )),
            CoreRoute::ElicitationOutbound => Err(AcpError::new(
                code::INVALID_PARAMS,
                "elicitation is sent by the agent, not requested by the client",
            )),
            CoreRoute::Ping => Err(AcpError::method_not_found(method_name)),
            _ => {
                self.dispatch_legacy(method_name, params, prompt_registration)
                    .await
            }
        }
    }

    async fn dispatch_legacy(
        &self,
        method_name: &str,
        params: Value,
        prompt_registration: Option<PromptRegistration<B>>,
    ) -> Result<Value, AcpError> {
        match method_name {
            method::INITIALIZE => {
                let request: InitializeRequest = parse_params(params)?;
                let mut capabilities = self.state.client_capabilities.lock().map_err(|_| {
                    AcpError::internal("the ACP client capability registry is poisoned")
                })?;
                *capabilities = request.client_capabilities;
                Ok(serde_json::to_value(InitializeResponse {
                    protocol_version: PROTOCOL_VERSION,
                    agent_capabilities: agent_capabilities(),
                    auth_methods: vec![crate::protocol::AuthMethod {
                        id: "phoenix-provider".into(),
                        name: "Configure a provider".into(),
                        description: Some(
                            "Phoenix uses the provider configured in phoenix.toml.".into(),
                        ),
                    }],
                    agent_info: Implementation {
                        name: AGENT_NAME.to_string(),
                        version: Some(phoenix_core::VERSION.to_string()),
                        title: None,
                    },
                })
                .map_err(|error| AcpError::internal(error.to_string()))?)
            }
            method::AUTHENTICATE => Ok(json!({})),
            method::SESSION_NEW => {
                let request: SessionRequest = parse_params(params)?;
                let response = self.state.backend.create_session(&request).await?;
                Ok(serde_json::to_value(response)
                    .map_err(|error| AcpError::internal(error.to_string()))?)
            }
            method::SESSION_LOAD => {
                let session_id = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AcpError::invalid_params("`sessionId` is required"))?
                    .to_string();
                let request: SessionRequest = parse_params(params)?;
                let response = self
                    .state
                    .backend
                    .load_session(&session_id, &request)
                    .await?;
                Ok(serde_json::to_value(response)
                    .map_err(|error| AcpError::internal(error.to_string()))?)
            }
            method::SESSION_LIST => {
                let response = self.state.backend.list_sessions().await?;
                Ok(serde_json::to_value(response)
                    .map_err(|error| AcpError::internal(error.to_string()))?)
            }
            method::SESSION_DELETE => {
                let session_id = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AcpError::invalid_params("`sessionId` is required"))?
                    .to_string();
                self.state.backend.delete_session(&session_id).await?;
                Ok(json!({}))
            }
            method::SESSION_FORK => {
                let session_id = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AcpError::invalid_params("`sessionId` is required"))?
                    .to_string();
                let forked = self.state.backend.fork_session(&session_id).await?;
                Ok(json!({ "sessionId": forked }))
            }
            method::SESSION_CLOSE => {
                let session_id = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AcpError::invalid_params("`sessionId` is required"))?
                    .to_string();
                self.state.backend.close_session(&session_id).await?;
                Ok(json!({}))
            }
            method::SESSION_SET_MODE => Ok(json!({})),
            method::SESSION_PROMPT => {
                let request: PromptRequest = parse_params(params)?;
                self.run_prompt(&request.session_id, request.prompt, prompt_registration)
                    .await
            }
            method::FS_READ_TEXT_FILE => {
                let request: ReadTextFileRequest = parse_params(params)?;
                let content = self.state.backend.read_text_file(&request).await?;
                Ok(json!({ "content": content }))
            }
            method::FS_WRITE_TEXT_FILE => {
                let path = params
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AcpError::invalid_params("`path` is required"))?
                    .to_string();
                let content = params
                    .get("content")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AcpError::invalid_params("`content` is required"))?
                    .to_string();
                self.state.backend.write_text_file(&path, &content).await?;
                Ok(json!({}))
            }
            method::TERMINAL_CREATE
            | method::TERMINAL_OUTPUT
            | method::TERMINAL_WAIT_FOR_EXIT
            | method::TERMINAL_KILL
            | method::TERMINAL_RELEASE => Err(AcpError::new(
                code::INVALID_PARAMS,
                format!("`{method_name}` is not supported by this agent"),
            )),
            method::ELICITATION_CREATE => Err(AcpError::new(
                code::INVALID_PARAMS,
                "elicitation is sent by the agent, not requested by the client",
            )),
            other => Err(AcpError::method_not_found(other)),
        }
    }

    async fn run_prompt(
        &self,
        session_id: &str,
        blocks: Vec<ContentBlock>,
        prompt_registration: Option<PromptRegistration<B>>,
    ) -> Result<Value, AcpError> {
        let registration = match prompt_registration {
            Some(registration) => registration,
            None => self.register_prompt(session_id)?,
        };
        let cancellation = registration.cancellation.clone();
        let _active_prompt = registration.guard;
        let mut stream = tokio::select! {
            biased;
            _ = cancellation.cancelled() => {
                return serde_json::to_value(PromptResponse {
                    stop_reason: StopReason::Cancelled,
                    usage: None,
                })
                .map_err(|error| AcpError::internal(error.to_string()));
            }
            result = self.state.backend.prompt(session_id, blocks) => result?,
        };
        let mut stop_reason = StopReason::EndTurn;
        let mut usage: Option<Usage> = None;
        let mut failure: Option<String> = None;
        let mut terminal_event_received = false;

        loop {
            let event = tokio::select! {
                biased;
                _ = cancellation.cancelled() => {
                    stop_reason = StopReason::Cancelled;
                    break;
                }
                event = stream.next() => event,
            };
            let Some(event) = event else {
                break;
            };
            match self
                .handle_prompt_event(session_id, event, &cancellation)
                .await?
            {
                PromptEventDisposition::Continue => {}
                PromptEventDisposition::Completed {
                    stop_reason: reason,
                    usage: reported,
                } => {
                    stop_reason = reason;
                    usage = reported;
                    terminal_event_received = true;
                    break;
                }
                PromptEventDisposition::Failed(message) => {
                    failure = Some(message);
                    terminal_event_received = true;
                    break;
                }
                PromptEventDisposition::Cancelled => {
                    stop_reason = StopReason::Cancelled;
                    break;
                }
            }
        }

        if let Some(message) = failure {
            return Err(AcpError::internal(message));
        }
        if !terminal_event_received && stop_reason != StopReason::Cancelled {
            return Err(AcpError::internal(
                "the ACP prompt event stream ended without a terminal event",
            ));
        }
        serde_json::to_value(PromptResponse { stop_reason, usage })
            .map_err(|error| AcpError::internal(error.to_string()))
    }

    async fn handle_prompt_event(
        &self,
        session_id: &str,
        event: AcpEvent,
        cancellation: &CancellationToken,
    ) -> Result<PromptEventDisposition, AcpError> {
        match event {
            AcpEvent::Message { role, content } => {
                let kind = match role {
                    AcpRole::User => "user_message_chunk",
                    AcpRole::Agent => "agent_message_chunk",
                };
                self.emit_update(
                    session_id,
                    serde_json::json!({
                        "sessionUpdate": kind,
                        "content": content,
                    }),
                )
                .await?;
                Ok(PromptEventDisposition::Continue)
            }
            AcpEvent::Thought(text) => {
                self.emit_update(
                    session_id,
                    json!({
                        "sessionUpdate": "agent_thought_chunk",
                        "content": { "type": "text", "text": text },
                    }),
                )
                .await?;
                Ok(PromptEventDisposition::Continue)
            }
            AcpEvent::ToolCall(tool_call) => {
                self.emit_update(
                    session_id,
                    json!({
                        "sessionUpdate": "tool_call",
                        "toolCall": tool_call,
                    }),
                )
                .await?;
                Ok(PromptEventDisposition::Continue)
            }
            AcpEvent::ToolCallUpdate(update) => {
                self.emit_update(
                    session_id,
                    json!({
                        "sessionUpdate": "tool_call_update",
                        "toolCallUpdate": update,
                    }),
                )
                .await?;
                Ok(PromptEventDisposition::Continue)
            }
            AcpEvent::Plan(plan) => {
                self.emit_update(
                    session_id,
                    json!({
                        "sessionUpdate": "plan",
                        "plan": plan,
                    }),
                )
                .await?;
                Ok(PromptEventDisposition::Continue)
            }
            AcpEvent::Usage {
                used,
                context_limit,
            } => {
                self.emit_update(
                    session_id,
                    json!({
                        "sessionUpdate": "usage_update",
                        "used": used,
                        "contextLimit": context_limit,
                    }),
                )
                .await?;
                Ok(PromptEventDisposition::Continue)
            }
            AcpEvent::Permission { request, respond } => {
                let outcome = tokio::select! {
                    biased;
                    _ = cancellation.cancelled() => Ok(PermissionOutcome::Cancelled),
                    result = self.request_permission(request) => result,
                };
                match outcome {
                    Ok(outcome) => {
                        if respond.send(outcome).is_err() {
                            tracing::debug!(session_id, "ACP permission result receiver stopped before the response was delivered");
                        }
                    }
                    Err(error) => {
                        if respond.send(PermissionOutcome::Cancelled).is_err() {
                            tracing::debug!(session_id, "ACP permission cancellation receiver stopped before the response was delivered");
                        }
                        return Ok(PromptEventDisposition::Failed(error.message));
                    }
                }
                if cancellation.is_cancelled() {
                    Ok(PromptEventDisposition::Cancelled)
                } else {
                    Ok(PromptEventDisposition::Continue)
                }
            }
            AcpEvent::Elicitation { request, respond } => {
                let outcome = tokio::select! {
                    biased;
                    _ = cancellation.cancelled() => {
                        Ok(crate::protocol::ElicitationOutcome::Cancelled)
                    }
                    result = self.request_elicitation(request) => result,
                };
                match outcome {
                    Ok(outcome) => {
                        if respond.send(outcome).is_err() {
                            tracing::debug!(session_id, "ACP elicitation result receiver stopped before the response was delivered");
                        }
                    }
                    Err(error) => {
                        if respond
                            .send(crate::protocol::ElicitationOutcome::Cancelled)
                            .is_err()
                        {
                            tracing::debug!(session_id, "ACP elicitation cancellation receiver stopped before the response was delivered");
                        }
                        return Ok(PromptEventDisposition::Failed(error.message));
                    }
                }
                if cancellation.is_cancelled() {
                    Ok(PromptEventDisposition::Cancelled)
                } else {
                    Ok(PromptEventDisposition::Continue)
                }
            }
            AcpEvent::Completed { stop_reason, usage } => {
                Ok(PromptEventDisposition::Completed { stop_reason, usage })
            }
            AcpEvent::Failed(message) => Ok(PromptEventDisposition::Failed(message)),
        }
    }

    fn cancel_prompt(&self, session_id: &str) {
        let cancellation = match self.state.active_prompts.lock() {
            Ok(active) => active
                .get(session_id)
                .map(|prompt| prompt.cancellation.clone()),
            Err(_) => {
                tracing::error!(%session_id, "ACP prompt cancellation failed because the registry is poisoned");
                None
            }
        };
        if let Some(cancellation) = cancellation {
            cancellation.cancel();
        }
    }

    async fn emit_update(&self, session_id: &str, update: Value) -> Result<(), AcpError> {
        let params = json!({
            "sessionId": session_id,
            "update": update,
        });
        self.outbound
            .send(Outbound::notify(method::SESSION_UPDATE, params))
            .await
            .map_err(|_| AcpError::internal("the client is gone"))
    }

    async fn request_permission(
        &self,
        request: RequestPermissionRequest,
    ) -> Result<crate::protocol::PermissionOutcome, AcpError> {
        let id = self.next_id()?;
        let (tx, rx) = oneshot::channel();
        let _pending = self.register_pending(id, tx)?;
        let params = serde_json::to_value(&request)
            .map_err(|error| AcpError::internal(error.to_string()))?;
        self.outbound
            .send(Outbound::request(
                json!(id),
                method::SESSION_REQUEST_PERMISSION,
                params,
            ))
            .await
            .map_err(|_| AcpError::internal("the client is gone"))?;
        match rx
            .await
            .map_err(|_| AcpError::internal("the client did not answer the permission request"))?
        {
            ServerAnswer::Permission(outcome) => Ok(outcome),
            ServerAnswer::Elicitation(_) => Ok(PermissionOutcome::Cancelled),
        }
    }

    async fn request_elicitation(
        &self,
        request: crate::protocol::ElicitationRequest,
    ) -> Result<crate::protocol::ElicitationOutcome, AcpError> {
        let id = self.next_id()?;
        let (tx, rx) = oneshot::channel();
        let _pending = self.register_pending(id, tx)?;
        let params = serde_json::to_value(&request)
            .map_err(|error| AcpError::internal(error.to_string()))?;
        self.outbound
            .send(Outbound::request(
                json!(id),
                method::ELICITATION_CREATE,
                params,
            ))
            .await
            .map_err(|_| AcpError::internal("the client is gone"))?;
        match rx
            .await
            .map_err(|_| AcpError::internal("the client did not answer the elicitation"))?
        {
            ServerAnswer::Elicitation(outcome) => Ok(outcome),
            ServerAnswer::Permission(_) => Ok(crate::protocol::ElicitationOutcome::Cancelled),
        }
    }

    fn next_id(&self) -> Result<i64, AcpError> {
        let mut current = self
            .state
            .next_request_id
            .load(std::sync::atomic::Ordering::Relaxed);
        loop {
            let next = current
                .checked_add(1)
                .ok_or_else(|| AcpError::internal("the ACP request ID space is exhausted"))?;
            match self.state.next_request_id.compare_exchange_weak(
                current,
                next,
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
            ) {
                Ok(_) => return Ok(current),
                Err(actual) => current = actual,
            }
        }
    }

    pub fn resolve_permission(&self, id: i64, response: RequestPermissionResponse) {
        self.resolve_answer(id, ServerAnswer::Permission(response.outcome));
    }

    pub async fn reject_request(&self, request: Request, error: AcpError) {
        let Some(id) = request.id else {
            return;
        };
        if self.outbound.send(Outbound::err(id, error)).await.is_err() {
            tracing::debug!("ACP request rejection could not be sent because the client is gone");
        }
    }
}

fn agent_capabilities() -> crate::protocol::AgentCapabilities {
    crate::protocol::AgentCapabilities {
        load_session: Some(true),
        session_capabilities: Some(crate::protocol::SessionCapabilities {
            list: Some(json!({})),
            delete: Some(json!({})),
            close: Some(json!({})),
        }),
        prompt_capabilities: Some(crate::protocol::PromptCapabilities {
            image: Some(true),
            audio: Some(false),
            embedded_context: Some(true),
        }),
    }
}

fn parse_params<T: serde::de::DeserializeOwned>(params: Value) -> Result<T, AcpError> {
    serde_json::from_value(params)
        .map_err(|error| AcpError::invalid_params(format!("invalid parameters: {error}")))
}

pub async fn handle_line<B: AcpBackend>(server: &AcpServer<B>, line: &str) {
    match crate::rpc::parse_message(line) {
        Ok(crate::rpc::Incoming::Request(request)) => server.handle(request).await,
        Ok(crate::rpc::Incoming::Response { id, result, error }) => {
            if let Some(id) = id.as_i64() {
                server.handle_response(id, result, error);
            }
        }
        Err(err) => {
            if let (Some(id), error) = *err {
                if server
                    .outbound
                    .send(Outbound::err(id, error))
                    .await
                    .is_err()
                {
                    tracing::debug!("ACP parse error could not be sent because the client is gone");
                }
            }
        }
    }
}

pub fn default_permission_options() -> Vec<PermissionOption> {
    vec![
        PermissionOption {
            option_id: "allow_once".into(),
            name: "Allow once".into(),
            kind: PermissionOptionKind::AllowOnce,
        },
        PermissionOption {
            option_id: "allow_always".into(),
            name: "Allow for this session".into(),
            kind: PermissionOptionKind::AllowAlways,
        },
        PermissionOption {
            option_id: "reject_once".into(),
            name: "Reject".into(),
            kind: PermissionOptionKind::RejectOnce,
        },
        PermissionOption {
            option_id: "reject_always".into(),
            name: "Reject always".into(),
            kind: PermissionOptionKind::RejectAlways,
        },
    ]
}

pub fn pending_tool_call(id: &str, title: &str, kind: ToolKind) -> ToolCall {
    ToolCall {
        tool_call_id: id.to_string(),
        title: title.to_string(),
        kind: Some(kind),
        status: ToolCallStatus::Pending,
        content: Vec::new(),
        locations: Vec::new(),
        raw_input: None,
        raw_output: None,
    }
}

pub fn tool_call_status(id: &str, status: ToolCallStatus) -> ToolCallUpdate {
    ToolCallUpdate {
        tool_call_id: id.to_string(),
        title: None,
        kind: None,
        status: Some(status),
        content: Vec::new(),
        locations: Vec::new(),
        raw_input: None,
        raw_output: None,
    }
}

pub fn default_config_options(current_model: Option<&str>) -> Vec<SessionConfigOption> {
    vec![SessionConfigOption {
        id: "model".into(),
        name: "Model".into(),
        description: None,
        category: "model".into(),
        kind: "select".into(),
        current_value: current_model.map(|model| json!(model)),
        options: Some(vec![SessionConfigOptionChoice {
            id: current_model.unwrap_or("default").into(),
            name: current_model.unwrap_or("default").into(),
            description: None,
        }]),
    }]
}

pub fn default_modes() -> SessionModes {
    SessionModes {
        current_mode_id: "auto".into(),
        available_modes: vec![SessionMode {
            id: "auto".into(),
            name: "Auto".into(),
            description: Some("Phoenix runs the turn without asking for confirmation.".into()),
        }],
    }
}

pub fn session_info(session_id: &str, title: Option<String>) -> SessionInfo {
    SessionInfo {
        session_id: session_id.to_string(),
        title,
        updated_at: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::PermissionOutcome;
    use crate::rpc::parse_request;
    use futures_util::stream;

    #[derive(Default)]
    struct Scripted {
        wait_after_completion: bool,
        end_without_completion: bool,
        request_permission: bool,
        reported_permissions: Option<mpsc::UnboundedSender<oneshot::Receiver<PermissionOutcome>>>,
    }

    #[async_trait]
    impl AcpBackend for Scripted {
        async fn create_session(
            &self,
            _request: &SessionRequest,
        ) -> Result<SessionResponse, AcpError> {
            Ok(SessionResponse {
                session_id: "s1".into(),
                modes: Some(default_modes()),
                config_options: None,
            })
        }

        async fn load_session(
            &self,
            session_id: &str,
            _request: &SessionRequest,
        ) -> Result<SessionResponse, AcpError> {
            Ok(SessionResponse {
                session_id: session_id.to_string(),
                modes: None,
                config_options: None,
            })
        }

        async fn list_sessions(&self) -> Result<SessionListResponse, AcpError> {
            Ok(SessionListResponse {
                sessions: vec![session_info("s1", Some("First".into()))],
                next_cursor: None,
            })
        }

        async fn delete_session(&self, _session_id: &str) -> Result<(), AcpError> {
            Ok(())
        }

        async fn fork_session(&self, _session_id: &str) -> Result<String, AcpError> {
            Ok("s2".into())
        }

        async fn close_session(&self, _session_id: &str) -> Result<(), AcpError> {
            Ok(())
        }

        async fn prompt(
            &self,
            session_id: &str,
            _blocks: Vec<ContentBlock>,
        ) -> Result<AcpEventStream, AcpError> {
            if self.end_without_completion {
                return Ok(Box::pin(stream::empty::<AcpEvent>()));
            }
            if self.request_permission {
                let (respond, response) = oneshot::channel();
                if let Some(reported) = &self.reported_permissions {
                    if reported.send(response).is_err() {
                        tracing::debug!("the permission outcome receiver was dropped");
                    }
                }
                let request = RequestPermissionRequest {
                    session_id: session_id.to_string(),
                    tool_call: tool_call_status("t1", ToolCallStatus::Pending),
                    options: default_permission_options(),
                };
                let permission = stream::iter([AcpEvent::Permission { request, respond }]);
                return Ok(Box::pin(permission.chain(stream::pending::<AcpEvent>())));
            }
            let message = AcpEvent::Message {
                role: AcpRole::Agent,
                content: ContentBlock::Text { text: "hi".into() },
            };
            let completed = AcpEvent::Completed {
                stop_reason: StopReason::EndTurn,
                usage: Some(Usage {
                    total_tokens: 10,
                    input_tokens: 6,
                    output_tokens: 4,
                    thought_tokens: None,
                    cached_input_tokens: None,
                }),
            };
            let events = vec![message, completed];
            let events = stream::iter(events);
            if self.wait_after_completion {
                let completion_only = events.skip(1);
                Ok(Box::pin(completion_only.chain(stream::pending())))
            } else {
                Ok(Box::pin(events))
            }
        }

        async fn cancel(&self, _session_id: &str) -> Result<(), AcpError> {
            Ok(())
        }

        async fn read_text_file(&self, _request: &ReadTextFileRequest) -> Result<String, AcpError> {
            Ok("contents".into())
        }

        async fn write_text_file(&self, _path: &str, _content: &str) -> Result<(), AcpError> {
            Ok(())
        }
    }

    fn server() -> (AcpServer<Scripted>, mpsc::UnboundedReceiver<Outbound>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (AcpServer::new(Arc::new(Scripted::default()), tx), rx)
    }

    #[tokio::test]
    async fn initialize_reports_the_protocol_version() {
        let (server, mut rx) = server();
        server
            .handle(
                parse_request(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
                    .expect("parses"),
            )
            .await;
        let message = rx.recv().await.expect("a response");
        let Outbound::Response(response) = message else {
            panic!("expected a response");
        };
        let result = response.result.expect("a result");
        assert_eq!(result["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(result["agentInfo"]["name"], AGENT_NAME);
    }

    #[tokio::test]
    async fn session_new_returns_a_session_id() {
        let (server, mut rx) = server();
        server
            .handle(
                parse_request(
                    r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/tmp"}}"#,
                )
                .expect("parses"),
            )
            .await;
        let message = rx.recv().await.expect("a response");
        let Outbound::Response(response) = message else {
            panic!("expected a response");
        };
        assert_eq!(response.result.expect("a result")["sessionId"], "s1");
    }

    #[tokio::test]
    async fn an_unknown_method_is_reported() {
        let (server, mut rx) = server();
        server
            .handle(parse_request(r#"{"jsonrpc":"2.0","id":3,"method":"nope"}"#).expect("parses"))
            .await;
        let message = rx.recv().await.expect("a response");
        let Outbound::Response(response) = message else {
            panic!("expected a response");
        };
        let error = response.error.expect("an error");
        assert_eq!(error.code, code::METHOD_NOT_FOUND);
    }

    #[tokio::test]
    async fn a_prompt_streams_updates_and_answers() {
        let (server, mut rx) = server();
        server
            .handle(
                parse_request(
                    r#"{"jsonrpc":"2.0","id":4,"method":"session/prompt","params":{"sessionId":"s1","prompt":[{"type":"text","text":"hi"}]}}"#,
                )
                .expect("parses"),
            )
            .await;
        let first = rx.recv().await.expect("an update");
        let Outbound::Notification(notification) = first else {
            panic!("expected a notification");
        };
        assert_eq!(notification.method, method::SESSION_UPDATE);
        assert_eq!(
            notification.params["update"]["sessionUpdate"],
            "agent_message_chunk"
        );

        let second = rx.recv().await.expect("a response");
        let Outbound::Response(response) = second else {
            panic!("expected a response");
        };
        let result = response.result.expect("a result");
        assert_eq!(result["stopReason"], "end_turn");
        assert_eq!(result["usage"]["totalTokens"], 10);
    }

    #[tokio::test]
    async fn a_completed_prompt_does_not_wait_for_the_stream_to_close() -> Result<(), String> {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let server = AcpServer::new(
            Arc::new(Scripted {
                wait_after_completion: true,
                ..Scripted::default()
            }),
            tx,
        );
        let request = parse_request(
            r#"{"jsonrpc":"2.0","id":41,"method":"session/prompt","params":{"sessionId":"s1","prompt":[{"type":"text","text":"hi"}]}}"#,
        )
        .map_err(|error| error.1.to_string())?;

        tokio::time::timeout(std::time::Duration::from_secs(1), server.handle(request))
            .await
            .map_err(|_| "the completed prompt kept waiting on the open stream".to_string())?;
        let Some(Outbound::Response(response)) = rx.recv().await else {
            return Err("the completed prompt did not send a response".into());
        };
        let Some(result) = response.result else {
            return Err("the completed prompt response did not contain a result".into());
        };
        if result["stopReason"] != "end_turn" {
            return Err("the completed prompt returned the wrong stop reason".into());
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_prompt_stream_without_a_terminal_event_is_not_reported_as_success(
    ) -> Result<(), String> {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let server = AcpServer::new(
            Arc::new(Scripted {
                end_without_completion: true,
                ..Scripted::default()
            }),
            tx,
        );
        let request = parse_request(
            r#"{"jsonrpc":"2.0","id":42,"method":"session/prompt","params":{"sessionId":"s1","prompt":[{"type":"text","text":"hi"}]}}"#,
        )
        .map_err(|error| error.1.to_string())?;
        server.handle(request).await;

        let Some(Outbound::Response(response)) = rx.recv().await else {
            return Err("the ended prompt stream did not send a response".into());
        };
        let Some(error) = response.error else {
            return Err("the ended prompt stream was reported as a successful result".into());
        };
        if !error.message.contains("without a terminal event") {
            return Err("the ended prompt stream returned an unrelated error".into());
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_notification_is_not_answered() {
        let (server, mut rx) = server();
        server
            .handle(
                parse_request(r#"{"jsonrpc":"2.0","method":"session/cancel"}"#).expect("parses"),
            )
            .await;
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_permission_request_reaches_the_client() {
        let (server, mut rx) = server();
        let server = Arc::new(server);
        let request = RequestPermissionRequest {
            session_id: "s1".into(),
            tool_call: tool_call_status("t1", ToolCallStatus::Pending),
            options: default_permission_options(),
        };
        let resolver = server.clone();
        let handle = tokio::spawn(async move {
            let outcome = resolver.request_permission(request).await;
            outcome
        });
        let message = rx.recv().await.expect("a request");
        let Outbound::Request {
            id, method: name, ..
        } = message
        else {
            panic!("expected a request");
        };
        assert_eq!(name, method::SESSION_REQUEST_PERMISSION);
        let id = id.as_i64().expect("an id");
        server.resolve_permission(
            id,
            RequestPermissionResponse {
                outcome: PermissionOutcome::Selected {
                    option_id: "allow_once".into(),
                },
            },
        );
        let outcome = handle.await.expect("joins").expect("an outcome");
        assert_eq!(
            outcome,
            PermissionOutcome::Selected {
                option_id: "allow_once".into()
            }
        );
    }

    #[tokio::test]
    async fn a_cancelled_permission_waiter_removes_its_pending_request(
    ) -> std::result::Result<(), String> {
        let (server, mut rx) = server();
        let server = Arc::new(server);
        let request = RequestPermissionRequest {
            session_id: "s1".into(),
            tool_call: tool_call_status("t1", ToolCallStatus::Pending),
            options: default_permission_options(),
        };
        let waiter = server.clone();
        let task = tokio::spawn(async move { waiter.request_permission(request).await });

        let outbound = rx
            .recv()
            .await
            .ok_or_else(|| "permission request was not sent".to_string())?;
        let Outbound::Request { id, .. } = outbound else {
            return Err("expected an outbound permission request".into());
        };
        let request_id = id
            .as_i64()
            .ok_or_else(|| "outbound request ID was not an integer".to_string())?;
        let pending_before = server
            .state
            .pending
            .lock()
            .map_err(|_| "pending request registry was poisoned".to_string())?
            .len();
        assert_eq!(pending_before, 1);

        task.abort();
        if !matches!(task.await, Err(error) if error.is_cancelled()) {
            return Err("permission waiter was not cancelled".into());
        }
        let pending_after = server
            .state
            .pending
            .lock()
            .map_err(|_| "pending request registry was poisoned".to_string())?
            .len();
        assert_eq!(pending_after, 0);

        server.handle_response(request_id, None, None);
        assert!(server
            .state
            .pending
            .lock()
            .map_err(|_| "pending request registry was poisoned".to_string())?
            .is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn failed_permission_delivery_removes_its_pending_request(
    ) -> std::result::Result<(), String> {
        let (server, rx) = server();
        drop(rx);
        let request = RequestPermissionRequest {
            session_id: "s1".into(),
            tool_call: tool_call_status("t1", ToolCallStatus::Pending),
            options: default_permission_options(),
        };

        assert!(server.request_permission(request).await.is_err());
        let pending = server
            .state
            .pending
            .lock()
            .map_err(|_| "pending request registry was poisoned".to_string())?;
        assert!(pending.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn a_permission_request_can_be_denied_by_the_client() -> std::result::Result<(), String> {
        let (server, mut rx) = server();
        let server = Arc::new(server);
        let request = RequestPermissionRequest {
            session_id: "s1".into(),
            tool_call: tool_call_status("t1", ToolCallStatus::Pending),
            options: default_permission_options(),
        };
        let resolver = server.clone();
        let handle = tokio::spawn(async move { resolver.request_permission(request).await });
        let message = rx
            .recv()
            .await
            .ok_or_else(|| "the permission request was not sent".to_string())?;
        let Outbound::Request { id, .. } = message else {
            return Err("expected an outbound permission request".into());
        };
        let id = id
            .as_i64()
            .ok_or_else(|| "the permission request ID was not an integer".to_string())?;
        server.resolve_permission(
            id,
            RequestPermissionResponse {
                outcome: PermissionOutcome::Selected {
                    option_id: "reject_once".into(),
                },
            },
        );
        let outcome = handle
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())?;
        assert_eq!(
            outcome,
            PermissionOutcome::Selected {
                option_id: "reject_once".into()
            }
        );
        Ok(())
    }

    #[tokio::test]
    async fn cancelling_the_active_turn_resolves_a_pending_permission_request(
    ) -> std::result::Result<(), String> {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (reported_tx, mut reported_rx) = mpsc::unbounded_channel();
        let server = Arc::new(AcpServer::new(
            Arc::new(Scripted {
                request_permission: true,
                reported_permissions: Some(reported_tx),
                ..Scripted::default()
            }),
            tx,
        ));
        let prompt = parse_request(
            r#"{"jsonrpc":"2.0","id":50,"method":"session/prompt","params":{"sessionId":"s1","prompt":[{"type":"text","text":"hi"}]}}"#,
        )
        .map_err(|error| error.1.to_string())?;
        let prompt_server = server.clone();
        let prompt_task = tokio::spawn(async move { prompt_server.handle(prompt).await });

        let outbound = rx
            .recv()
            .await
            .ok_or_else(|| "the permission request was not sent".to_string())?;
        let Outbound::Request { id, .. } = outbound else {
            return Err("expected an outbound permission request".into());
        };
        let permission_id = id
            .as_i64()
            .ok_or_else(|| "the permission request ID was not an integer".to_string())?;
        let permission_answer = reported_rx
            .recv()
            .await
            .ok_or_else(|| "the permission responder was not reported".to_string())?;

        let cancel = parse_request(
            r#"{"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"s1"}}"#,
        )
        .map_err(|error| error.1.to_string())?;
        server.handle(cancel).await;

        tokio::time::timeout(std::time::Duration::from_secs(1), prompt_task)
            .await
            .map_err(|_| "the cancelled prompt task did not finish".to_string())?
            .map_err(|error| error.to_string())?;

        let response = rx
            .recv()
            .await
            .ok_or_else(|| "the cancelled prompt did not send a response".to_string())?;
        let Outbound::Response(response) = response else {
            return Err("expected the prompt response".into());
        };
        assert_eq!(response.id, json!(50));
        let result = response
            .result
            .ok_or_else(|| "the cancelled prompt response had no result".to_string())?;
        assert_eq!(result["stopReason"], "cancelled");
        if rx.try_recv().is_ok() {
            return Err("the cancelled prompt emitted more than one terminal event".into());
        }

        let answer = permission_answer
            .await
            .map_err(|_| "the permission responder was dropped without an answer".to_string())?;
        assert_eq!(answer, PermissionOutcome::Cancelled);
        server.handle_response(
            permission_id,
            Some(json!({"outcome": {"outcome": "selected", "optionId": "allow_once"}})),
            None,
        );
        if rx.try_recv().is_ok() {
            return Err("a late permission answer produced another outbound message".into());
        }
        assert!(server
            .state
            .pending
            .lock()
            .map_err(|_| "pending request registry was poisoned".to_string())?
            .is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn a_duplicate_permission_answer_is_harmless() -> std::result::Result<(), String> {
        let (server, mut rx) = server();
        let server = Arc::new(server);
        let request = RequestPermissionRequest {
            session_id: "s1".into(),
            tool_call: tool_call_status("t1", ToolCallStatus::Pending),
            options: default_permission_options(),
        };
        let resolver = server.clone();
        let handle = tokio::spawn(async move { resolver.request_permission(request).await });
        let message = rx
            .recv()
            .await
            .ok_or_else(|| "the permission request was not sent".to_string())?;
        let Outbound::Request { id, .. } = message else {
            return Err("expected an outbound permission request".into());
        };
        let id = id
            .as_i64()
            .ok_or_else(|| "the permission request ID was not an integer".to_string())?;
        server.resolve_permission(
            id,
            RequestPermissionResponse {
                outcome: PermissionOutcome::Selected {
                    option_id: "allow_once".into(),
                },
            },
        );
        server.resolve_permission(
            id,
            RequestPermissionResponse {
                outcome: PermissionOutcome::Cancelled,
            },
        );
        let outcome = handle
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())?;
        assert_eq!(
            outcome,
            PermissionOutcome::Selected {
                option_id: "allow_once".into()
            }
        );
        assert!(server
            .state
            .pending
            .lock()
            .map_err(|_| "pending request registry was poisoned".to_string())?
            .is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn failed_elicitation_delivery_removes_its_pending_request(
    ) -> std::result::Result<(), String> {
        let (server, rx) = server();
        drop(rx);
        let request = crate::protocol::ElicitationRequest {
            mode: crate::protocol::ElicitationMode {
                mode: "form".into(),
                scope: crate::protocol::ElicitationScope {
                    kind: "session".into(),
                    session_id: Some("s1".into()),
                },
            },
            message: "Which environment?".into(),
            schema: serde_json::json!({"type": "object"}),
        };

        assert!(server.request_elicitation(request).await.is_err());
        let pending = server
            .state
            .pending
            .lock()
            .map_err(|_| "pending request registry was poisoned".to_string())?;
        assert!(pending.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn an_elicitation_reaches_the_client_and_comes_back() {
        let (server, mut rx) = server();
        let server = Arc::new(server);
        let request = crate::protocol::ElicitationRequest {
            mode: crate::protocol::ElicitationMode {
                mode: "form".into(),
                scope: crate::protocol::ElicitationScope {
                    kind: "session".into(),
                    session_id: Some("s1".into()),
                },
            },
            message: "Which environment?".into(),
            schema: serde_json::json!({"type": "object"}),
        };
        let resolver = server.clone();
        let handle = tokio::spawn(async move { resolver.request_elicitation(request).await });
        let message = rx.recv().await.expect("a request");
        let Outbound::Request {
            id,
            method: name,
            params,
        } = message
        else {
            panic!("expected a request");
        };
        assert_eq!(name, method::ELICITATION_CREATE);
        assert_eq!(params["message"], "Which environment?");
        let id = id.as_i64().expect("an id");
        server.handle_response(
            id,
            Some(serde_json::json!({"action": "accept", "content": {"env": "staging"}})),
            None,
        );
        let outcome = handle.await.expect("joins").expect("an outcome");
        assert_eq!(
            outcome,
            crate::protocol::ElicitationOutcome::Accepted(serde_json::json!({"env": "staging"}))
        );
    }

    #[tokio::test]
    async fn a_declined_elicitation_is_recorded() {
        let (server, mut rx) = server();
        let server = Arc::new(server);
        let request = crate::protocol::ElicitationRequest {
            mode: crate::protocol::ElicitationMode {
                mode: "form".into(),
                scope: crate::protocol::ElicitationScope {
                    kind: "session".into(),
                    session_id: Some("s1".into()),
                },
            },
            message: "Which environment?".into(),
            schema: serde_json::json!({"type": "object"}),
        };
        let resolver = server.clone();
        let handle = tokio::spawn(async move { resolver.request_elicitation(request).await });
        let message = rx.recv().await.expect("a request");
        let Outbound::Request { id, .. } = message else {
            panic!("expected a request");
        };
        server.handle_response(
            id.as_i64().expect("an id"),
            Some(serde_json::json!({"action": "decline"})),
            None,
        );
        let outcome = handle.await.expect("joins").expect("an outcome");
        assert_eq!(outcome, crate::protocol::ElicitationOutcome::Declined);
    }

    async fn response_for(request: &str, use_core: bool) -> Option<Value> {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut server = AcpServer::new(Arc::new(Scripted::default()), tx);
        if use_core {
            server = server.with_use_core(true);
        }
        server
            .handle(parse_request(request).expect("a request"))
            .await;
        while let Ok(message) = rx.try_recv() {
            if let Outbound::Response(response) = message {
                return Some(serde_json::to_value(response).expect("serializes"));
            }
        }
        None
    }

    #[tokio::test]
    async fn core_and_legacy_paths_agree_method_by_method() {
        let requests = [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"authenticate","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"session/new","params":{"cwd":"/tmp"}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"session/load","params":{"sessionId":"s1"}}"#,
            r#"{"jsonrpc":"2.0","id":5,"method":"session/list","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":6,"method":"session/delete","params":{"sessionId":"s1"}}"#,
            r#"{"jsonrpc":"2.0","id":7,"method":"session/fork","params":{"sessionId":"s1"}}"#,
            r#"{"jsonrpc":"2.0","id":8,"method":"session/close","params":{"sessionId":"s1"}}"#,
            r#"{"jsonrpc":"2.0","id":9,"method":"session/set_mode","params":{"modeId":"auto"}}"#,
            r#"{"jsonrpc":"2.0","id":10,"method":"fs/read_text_file","params":{"path":"/tmp/a"}}"#,
            r#"{"jsonrpc":"2.0","id":11,"method":"fs/write_text_file","params":{"path":"/tmp/a","content":"x"}}"#,
            r#"{"jsonrpc":"2.0","id":12,"method":"terminal/create","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":13,"method":"elicitation/create","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":14,"method":"session/set_model","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":15,"method":"ping","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":16,"method":"nope","params":{}}"#,
        ];
        for request in requests {
            let legacy = response_for(request, false).await;
            let core = response_for(request, true).await;
            assert_eq!(legacy, core, "profile divergence for {request}");
        }
    }

    #[tokio::test]
    async fn core_path_uses_golden_initialize_and_profile_error_codes() {
        let initialize = response_for(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            true,
        )
        .await
        .expect("a response");
        let agent_capabilities = &initialize["result"]["agentCapabilities"];
        assert_eq!(initialize["result"]["protocolVersion"], json!(1));
        assert_eq!(agent_capabilities["loadSession"], json!(true));
        assert_eq!(agent_capabilities["sessionCapabilities"]["list"], json!({}));
        assert_eq!(
            agent_capabilities["promptCapabilities"]["image"],
            json!(true)
        );
        assert_eq!(
            agent_capabilities["promptCapabilities"]["audio"],
            json!(false)
        );
        assert_eq!(initialize["result"]["agentInfo"]["name"], json!("phoenix"));

        for (method, expected_code) in [
            ("terminal/create", code::INVALID_PARAMS),
            ("elicitation/create", code::INVALID_PARAMS),
            ("nope", code::METHOD_NOT_FOUND),
        ] {
            let response = response_for(
                &format!(r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{{}}}}"#),
                true,
            )
            .await
            .expect("a response");
            assert_eq!(response["error"]["code"], json!(expected_code), "{method}");
        }
    }

    #[tokio::test]
    async fn core_path_keeps_pending_permission_correlation() {
        let (server, mut rx) = server();
        let server = Arc::new(server.with_use_core(true));
        let request = RequestPermissionRequest {
            session_id: "s1".into(),
            tool_call: tool_call_status("t1", ToolCallStatus::Pending),
            options: default_permission_options(),
        };
        let resolver = server.clone();
        let handle = tokio::spawn(async move { resolver.request_permission(request).await });
        let Outbound::Request {
            id, method: name, ..
        } = rx.recv().await.expect("a request")
        else {
            panic!("expected a request");
        };
        assert_eq!(name, method::SESSION_REQUEST_PERMISSION);
        server.resolve_permission(
            id.as_i64().expect("an id"),
            RequestPermissionResponse {
                outcome: PermissionOutcome::Selected {
                    option_id: "allow_once".into(),
                },
            },
        );
        assert_eq!(
            handle.await.expect("joins").expect("an outcome"),
            PermissionOutcome::Selected {
                option_id: "allow_once".into()
            }
        );
    }
}
