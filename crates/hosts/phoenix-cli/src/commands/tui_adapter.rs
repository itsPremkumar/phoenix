//! Host-side runtime composition for the `phoenix tui` command.
//!
//! [`TuiRuntimeAdapter`] owns process composition — the store, the model
//! router, the plugin-hosted tooling, and the guardian approval reviewer — and
//! implements [`phoenix_tui_session::TuiSession`] over them. The terminal
//! driver consumes the session contract, never the runtime types, so the
//! presentation layer has one versioned seam and approval decisions keep
//! flowing through the same policy and audit path as every other execution
//! surface.

use anyhow::Result;
use async_trait::async_trait;
use phoenix_agent::AgentRunner;
use phoenix_config::Config;
use phoenix_core::ThreadId;
use phoenix_storage_surrealdb::Store;
use phoenix_tui_session::{
    TuiApprovalDecision, TuiApprovalRequest, TuiEventStream, TuiRunSnapshot, TuiRunState,
    TuiSession, TuiSessionError, TuiSessionErrorKind, TuiStreamEvent,
};
use std::sync::{Arc, Mutex};

/// Composed runtime services consumed by the CLI terminal interface.
pub(crate) struct TuiRuntimeAdapter {
    agent: AgentRunner,
    store: Store,
    known_models: Vec<String>,
    default_model: Option<String>,
    /// The cancellation token of the turn started by the last `submit`.
    active_turn: Arc<Mutex<Option<Arc<tokio_util::sync::CancellationToken>>>>,
    _plugin_host: phoenix_plugins::PluginHost,
    _statuses: Vec<phoenix_plugins::PluginStatus>,
}

impl TuiRuntimeAdapter {
    /// Construct the model, tool, approval, and storage services used by the current CLI TUI.
    pub(crate) async fn build(config: &Config) -> Result<Self> {
        let (store, _ephemeral) = crate::exec::open_store(config, false).await?;
        let usage_sink = Arc::new(crate::usage::StoreUsageSink::new(store.clone()));
        let models = phoenix_models::build_router(config, Some(usage_sink), None)
            .map_err(|error| anyhow::anyhow!("cannot build the model router: {error}"))?;
        let (tools, plugin_host, statuses) =
            crate::setup::build_tooling(config, store.clone(), false)
                .await
                .map_err(|error| anyhow::anyhow!("cannot assemble tools: {error}"))?;
        Ok(Self::compose(
            store,
            config.clone(),
            models,
            (tools, plugin_host, statuses),
        ))
    }

    /// Wire one composed set of services into a session. Split from
    /// [`Self::build`] so tests can compose the same session over a scripted
    /// provider and an ephemeral store.
    fn compose(
        store: Store,
        config: Config,
        models: phoenix_models::ModelRouter,
        tooling: (
            phoenix_tools::ToolRegistry,
            phoenix_plugins::PluginHost,
            Vec<phoenix_plugins::PluginStatus>,
        ),
    ) -> Self {
        let (tools, plugin_host, statuses) = tooling;
        let reviewer = crate::setup::guardian_approval_reviewer(&config, &models);
        let mut agent = AgentRunner::new(store.clone(), config.clone(), models, tools);
        if let Some(reviewer) = reviewer {
            agent = agent.with_approval_reviewer(reviewer);
        }
        let mut known_models = Vec::new();
        for model in &config.models {
            known_models.push(model.id.clone());
            known_models.extend(model.aliases.iter().cloned());
        }
        Self {
            agent,
            store,
            known_models,
            default_model: config.default_model.clone(),
            active_turn: Arc::new(Mutex::new(None)),
            _plugin_host: plugin_host,
            _statuses: statuses,
        }
    }

    pub(crate) fn agent_and_store(&mut self) -> (&mut AgentRunner, &Store) {
        (&mut self.agent, &self.store)
    }
}

/// Map one runtime stream event onto the session contract. `None` for events
/// with no presentation meaning (`ContextFragments`).
fn stream_event_from_runtime(event: phoenix_agent::AgentStreamEvent) -> Option<TuiStreamEvent> {
    match event {
        phoenix_agent::AgentStreamEvent::Started { run_id } => {
            Some(TuiStreamEvent::Started { run_id })
        }
        phoenix_agent::AgentStreamEvent::TextDelta { run_id, text } => {
            Some(TuiStreamEvent::TextDelta { run_id, text })
        }
        phoenix_agent::AgentStreamEvent::ToolCallStarted {
            run_id,
            call_id,
            tool,
            ..
        } => Some(TuiStreamEvent::ToolCallStarted {
            run_id,
            call_id,
            tool,
        }),
        phoenix_agent::AgentStreamEvent::ToolCallCompleted {
            run_id,
            call_id,
            tool,
            is_error,
            output,
            ..
        } => Some(TuiStreamEvent::ToolCallCompleted {
            run_id,
            call_id,
            tool,
            is_error,
            output,
        }),
        phoenix_agent::AgentStreamEvent::TurnDiff {
            run_id,
            unified_diff,
        } => Some(TuiStreamEvent::TurnDiff {
            run_id,
            unified_diff,
        }),
        phoenix_agent::AgentStreamEvent::Completed {
            message_id, run_id, ..
        } => Some(TuiStreamEvent::Completed { message_id, run_id }),
        phoenix_agent::AgentStreamEvent::Error { message, cancelled } => {
            Some(TuiStreamEvent::Error { message, cancelled })
        }
        phoenix_agent::AgentStreamEvent::ContextFragments { .. } => None,
    }
}

fn approval_request_from_row(
    row: &phoenix_storage_surrealdb::records::core_records::ApprovalRow,
) -> TuiApprovalRequest {
    TuiApprovalRequest {
        id: row.id.clone(),
        tool: row.tool.clone(),
        args_json: row.args_json.clone(),
        thread_id: row.thread_id.clone(),
    }
}

fn session_error(error: &phoenix_core::PhoenixError) -> TuiSessionError {
    TuiSessionError::new(TuiSessionErrorKind::Runtime, error.public_message())
}

#[async_trait]
impl TuiSession for TuiRuntimeAdapter {
    fn known_models(&self) -> Vec<String> {
        self.known_models.clone()
    }

    fn default_model(&self) -> Option<String> {
        self.default_model.clone()
    }

    fn set_model(&mut self, model: &str) -> Result<(), TuiSessionError> {
        if model.is_empty() {
            return Err(TuiSessionError::new(
                TuiSessionErrorKind::InvalidModel,
                "usage: /model <name>",
            ));
        }
        if !self.known_models.is_empty() && !self.known_models.iter().any(|known| known == model) {
            return Err(TuiSessionError::new(
                TuiSessionErrorKind::UnknownModel,
                format!("unknown model `{model}`; `/model` shows the current one"),
            ));
        }
        self.agent = self.agent.specialize(None, Some(model.to_string()), None);
        Ok(())
    }

    fn submit(
        &mut self,
        thread_id: ThreadId,
        prompt: String,
    ) -> Result<TuiEventStream, TuiSessionError> {
        let token = Arc::new(tokio_util::sync::CancellationToken::new());
        *self
            .active_turn
            .lock()
            .expect("the active-turn lock is not poisoned") = Some(Arc::clone(&token));
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<TuiStreamEvent>();
        let turn_agent = self.agent.clone();
        let active_turn = Arc::clone(&self.active_turn);
        tokio::spawn(async move {
            let turn_token = (*token).clone();
            let mut stream =
                turn_agent.execute_turn_stream_cancellable(thread_id, prompt, turn_token);
            while let Some(event) = stream.recv().await {
                let Some(event) = stream_event_from_runtime(event) else {
                    continue;
                };
                if tx.send(event).is_err() {
                    break;
                }
            }
            // The turn ended; a later `cancel` must not pretend to stop a
            // newer turn, so only this turn's token is retired.
            let mut active = active_turn
                .lock()
                .expect("the active-turn lock is not poisoned");
            if active
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &token))
            {
                *active = None;
            }
        });
        Ok(rx)
    }

    fn cancel(&self) {
        if let Some(token) = self
            .active_turn
            .lock()
            .expect("the active-turn lock is not poisoned")
            .as_ref()
        {
            token.cancel();
        }
    }

    async fn pending_approvals(
        &self,
        limit: usize,
    ) -> Result<Vec<TuiApprovalRequest>, TuiSessionError> {
        self.store
            .list_pending_approvals(limit)
            .await
            .map(|rows| rows.iter().map(approval_request_from_row).collect())
            .map_err(|error| session_error(&error))
    }

    async fn decide_approval(
        &self,
        id: &str,
        allow: bool,
        actor: &str,
    ) -> Result<TuiApprovalDecision, TuiSessionError> {
        let approval_id: phoenix_core::ApprovalId = id.parse().map_err(|_| {
            TuiSessionError::new(
                TuiSessionErrorKind::Runtime,
                format!("invalid approval id `{id}`"),
            )
        })?;
        self.store
            .decide_tool_approval(approval_id, allow, actor, None, None)
            .await
            .map(|row| TuiApprovalDecision {
                id: row.id,
                state: row.state,
            })
            .map_err(|error| session_error(&error))
    }

    async fn run_snapshot(
        &self,
        thread_id: ThreadId,
    ) -> Result<Option<TuiRunSnapshot>, TuiSessionError> {
        let runs = self
            .store
            .list_runs_for_thread(thread_id, 1)
            .await
            .map_err(|error| session_error(&error))?;
        Ok(runs.first().map(|run| TuiRunSnapshot {
            run_id: run.id.clone(),
            state: match run.state.as_str() {
                "completed" => TuiRunState::Completed,
                "failed" => TuiRunState::Failed,
                "cancelled" => TuiRunState::Cancelled,
                other => TuiRunState::Other(other.to_string()),
            },
        }))
    }

    async fn usage_report(
        &self,
        run: Option<&str>,
        limit: usize,
    ) -> Result<Vec<String>, TuiSessionError> {
        let records = self
            .store
            .list_usage_records(run.map(str::to_string), limit)
            .await
            .map_err(|error| session_error(&error))?;
        let report = crate::insights::build(&records);
        Ok(crate::insights::render(&report)
            .lines()
            .map(str::to_string)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    // The tests below execute real agent turns, and the turn pipeline requires
    // a multi-thread runtime (a current-thread `#[tokio::test]` deadlocks it —
    // the production driver and `phoenix exec` already run multi-threaded), so
    // every turn-running test declares the multi-thread flavor explicitly.
    use super::*;
    use async_trait::async_trait;
    use phoenix_models::{ChatProvider, ChatRequest, ChatResponse, ChatStream, ModelRegistry};
    use phoenix_storage_surrealdb::Store;
    use std::collections::VecDeque;
    use std::sync::Mutex as StdMutex;
    use tempfile::tempdir;

    /// A scripted provider: one streamed answer per call, so a turn completes
    /// without any configured external model.
    struct ScriptedProvider {
        responses: StdMutex<VecDeque<String>>,
    }

    #[async_trait]
    impl ChatProvider for ScriptedProvider {
        fn id(&self) -> &str {
            "mock"
        }
        fn kind(&self) -> phoenix_core::ProviderKind {
            phoenix_core::ProviderKind::OpenAiCompatible
        }
        async fn complete(&self, _request: &ChatRequest) -> phoenix_core::Result<ChatResponse> {
            let content = self
                .responses
                .lock()
                .expect("the scripted queue lock is not poisoned")
                .pop_front()
                .ok_or_else(|| phoenix_core::PhoenixError::Internal("script exhausted".into()))?;
            Ok(scripted_response(&content))
        }
        async fn stream(&self, _request: ChatRequest) -> phoenix_core::Result<ChatStream> {
            let content = self
                .responses
                .lock()
                .expect("the scripted queue lock is not poisoned")
                .pop_front()
                .ok_or_else(|| phoenix_core::PhoenixError::Internal("script exhausted".into()))?;
            let chunks = vec![phoenix_models::ChatChunk {
                delta_text: content,
                finish_reason: Some(phoenix_core::FinishReason::Stop),
                ..Default::default()
            }];
            Ok(Box::pin(futures_util::stream::iter(
                chunks.into_iter().map(Ok),
            )))
        }
        async fn list_models(&self) -> phoenix_core::Result<Vec<phoenix_models::UpstreamModel>> {
            Ok(Vec::new())
        }
        async fn embeddings(
            &self,
            _model: &str,
            _texts: &[String],
        ) -> phoenix_core::Result<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }
    }

    fn scripted_response(content: &str) -> ChatResponse {
        ChatResponse {
            content: content.into(),
            tool_calls: Vec::new(),
            reasoning_content: None,
            finish_reason: phoenix_core::FinishReason::Stop,
            usage: phoenix_core::Usage::default(),
            model: "mock-model".into(),
            latency_ms: 1,
            raw_finish: None,
        }
    }

    /// Compose a real session over an ephemeral store and a scripted provider:
    /// the same wiring `build` performs, minus the process-level config.
    fn compose_session<P: ChatProvider + 'static>(
        store: Store,
        provider: Arc<P>,
    ) -> TuiRuntimeAdapter {
        let mut config = Config::default();
        config.default_model = Some("mock-model-id".into());
        config.providers.push(phoenix_config::ProviderConfig {
            id: "mock".into(),
            kind: phoenix_core::ProviderKind::OpenAiCompatible,
            ..Default::default()
        });
        config.models.push(phoenix_config::ModelConfig {
            id: "mock-model-id".into(),
            provider: "mock".into(),
            model: "mock-model".into(),
            ..Default::default()
        });
        let registry = ModelRegistry::build(&config.models, &config.providers);
        let adapter: Arc<dyn ChatProvider> = provider;
        let models = phoenix_models::ModelRouter::new(vec![adapter], registry, None, None);
        let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).unwrap();
        let plugin_host = phoenix_plugins::PluginHost::new();
        TuiRuntimeAdapter::compose(store, config, models, (tools, plugin_host, Vec::new()))
    }

    fn session_with_responses(responses: &[&str]) -> TuiRuntimeAdapter {
        let dir = tempdir().expect("the temp store directory creates");
        let store = Store::new(&dir.path().join("phoenix.db")).expect("the store opens");
        let provider = Arc::new(ScriptedProvider {
            responses: StdMutex::new(responses.iter().map(|content| (*content).into()).collect()),
        });
        compose_session(store, provider)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_turn_streams_through_the_contract_and_persists_a_terminal_run() {
        let mut session = session_with_responses(&["streamed answer"]);
        let thread_id = ThreadId::new();
        store_thread(&session.store, thread_id).await;
        let mut stream = session
            .submit(thread_id, "hello".into())
            .expect("the turn starts");
        let mut text = String::new();
        let mut saw_completed = false;
        while let Some(event) = stream.recv().await {
            match event {
                TuiStreamEvent::TextDelta { text: delta, .. } => text.push_str(&delta),
                TuiStreamEvent::Completed { .. } => saw_completed = true,
                TuiStreamEvent::Error { message, .. } => panic!("unexpected error: {message}"),
                _ => {}
            }
        }
        assert_eq!(text, "streamed answer");
        assert!(saw_completed, "the turn ends with the completed event");
        let snapshot = session
            .run_snapshot(thread_id)
            .await
            .expect("the snapshot reads")
            .expect("the run persisted");
        assert_eq!(snapshot.state, TuiRunState::Completed);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelling_the_active_turn_ends_it_cancelled() {
        // The provider's stream never yields, so the cancel is what ends the
        // turn; the agent's request loop selects on the cancellation token.
        struct StallingProvider;

        #[async_trait]
        impl ChatProvider for StallingProvider {
            fn id(&self) -> &str {
                "mock"
            }
            fn kind(&self) -> phoenix_core::ProviderKind {
                phoenix_core::ProviderKind::OpenAiCompatible
            }
            async fn complete(&self, _request: &ChatRequest) -> phoenix_core::Result<ChatResponse> {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
            }
            async fn stream(&self, _request: ChatRequest) -> phoenix_core::Result<ChatStream> {
                Ok(Box::pin(futures_util::stream::pending()))
            }
            async fn list_models(
                &self,
            ) -> phoenix_core::Result<Vec<phoenix_models::UpstreamModel>> {
                Ok(Vec::new())
            }
            async fn embeddings(
                &self,
                _model: &str,
                _texts: &[String],
            ) -> phoenix_core::Result<Vec<Vec<f32>>> {
                Ok(Vec::new())
            }
        }

        let dir = tempdir().expect("the temp store directory creates");
        let store = Store::new(&dir.path().join("phoenix.db")).expect("the store opens");
        let mut session = compose_session(store, Arc::new(StallingProvider));
        let thread_id = ThreadId::new();
        store_thread(&session.store, thread_id).await;
        let mut stream = session
            .submit(thread_id, "slow turn".into())
            .expect("the turn starts");
        // Give the turn a moment to park, then cancel it.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        session.cancel();
        let mut saw_cancelled_error = false;
        while let Some(event) = stream.recv().await {
            if let TuiStreamEvent::Error {
                cancelled: true, ..
            } = event
            {
                saw_cancelled_error = true;
            }
        }
        assert!(
            saw_cancelled_error,
            "the cancelled turn reports an interrupted error"
        );
        let snapshot = session
            .run_snapshot(thread_id)
            .await
            .expect("the snapshot reads")
            .expect("the run persisted");
        assert_eq!(snapshot.state, TuiRunState::Cancelled);
    }

    /// The approval path is the store's policy path: create a pending
    /// approval, list it through the session, decide it as the TUI does, and
    /// verify the persisted decision.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn approval_decisions_flow_through_the_store_policy_path() {
        let session = session_with_responses(&["unused"]);
        let thread_id = ThreadId::new();
        store_thread(&session.store, thread_id).await;
        let run_id: phoenix_core::RunId =
            "run_88888888-8888-7888-8888-888888888888".parse().unwrap();
        session
            .store
            .create_run(run_id, thread_id, "parked call")
            .await
            .unwrap();
        // The store only parks an approval on an active, uncancelled run; the
        // legal path there is created → ready → running.
        session
            .store
            .update_run_state(run_id, phoenix_core::RunState::Ready)
            .await
            .unwrap();
        session
            .store
            .update_run_state(run_id, phoenix_core::RunState::Running)
            .await
            .unwrap();
        let approval_id: phoenix_core::ApprovalId =
            "apr_88888888-8888-7888-8888-888888888888".parse().unwrap();
        let row = session
            .store
            .create_tool_approval(
                approval_id,
                run_id,
                thread_id,
                "call_1",
                "shell_exec",
                "{\"command\":\"rm -rf /\"}",
                "digest",
                "high",
                "unmatched destructive rule",
                "2999-01-01T00:00:00Z",
                "{}",
            )
            .await
            .unwrap();
        assert_eq!(row.state, "pending");

        // The session lists it for the operator.
        let pending = session
            .pending_approvals(10)
            .await
            .expect("the listing reads");
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].tool, "shell_exec");
        assert_eq!(
            pending[0].args_json.as_deref(),
            Some("{\"command\":\"rm -rf /\"}")
        );
        assert_eq!(
            pending[0].thread_id.as_deref(),
            Some(thread_id.to_string().as_str())
        );

        // The TUI's decision records the actor through the store's policy path.
        let decision = session
            .decide_approval(&pending[0].id, false, "tui")
            .await
            .expect("the decision records");
        assert_eq!(decision.state, "denied");
        // The decision is persisted: the approval is no longer pending.
        let pending = session
            .pending_approvals(10)
            .await
            .expect("the listing reads");
        assert!(pending.is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn model_selection_validates_against_the_configuration() {
        let mut session = session_with_responses(&["answer"]);
        assert_eq!(
            session.known_models(),
            vec!["mock-model-id".to_string()],
            "the known models come from the configuration"
        );
        assert_eq!(session.default_model().as_deref(), Some("mock-model-id"));
        session
            .set_model("mock-model-id")
            .expect("a known model applies");
        let unknown = session
            .set_model("nope")
            .expect_err("an unknown model fails");
        assert_eq!(unknown.kind, TuiSessionErrorKind::UnknownModel);
        assert_eq!(
            unknown.message,
            "unknown model `nope`; `/model` shows the current one"
        );
        let empty = session.set_model("").expect_err("an empty name fails");
        assert_eq!(empty.kind, TuiSessionErrorKind::InvalidModel);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_usage_report_renders_host_insights() {
        let session = session_with_responses(&["answer"]);
        // With no usage records the report is the host's empty-report text.
        let lines = session
            .usage_report(None, 200)
            .await
            .expect("the report renders");
        assert!(
            lines
                .iter()
                .any(|line| line.contains("No provider usage has been recorded yet")),
            "the empty report renders: {lines:?}"
        );
        let _ = lines;
    }

    async fn store_thread(store: &Store, thread_id: ThreadId) {
        store
            .create_thread(thread_id, Some("tui adapter test"), None)
            .await
            .expect("the thread creates");
    }
}
