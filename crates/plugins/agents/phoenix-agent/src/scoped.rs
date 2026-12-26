use std::{path::PathBuf, sync::Arc, time::Duration};

use phoenix_core::{Budget, BudgetTracker, PhoenixError, Result, RunId, RunState};
use phoenix_memory::MemoryServiceBinding;
use phoenix_tools::ToolInvocationGuard;
use tokio_util::sync::CancellationToken;

use crate::{AgentRunner, AgentTurnOutput, AgentTurnRequest, TurnExecution};

pub struct ScopedAgentTurnRequest {
    pub turn: AgentTurnRequest,
    pub run_id: RunId,
    pub parent_run_id: Option<RunId>,
    pub owner_id: String,
    pub scope_id: Option<String>,
    pub workspace_root: PathBuf,
    pub model: Option<String>,
    pub bot: Option<String>,
    pub budget: Budget,
    pub inherited_budget: Option<Arc<BudgetTracker>>,
    pub guard: Arc<dyn ToolInvocationGuard>,
    pub processes: Arc<phoenix_tools::ToolExecutionScope>,
    pub process_policy: Option<phoenix_tools::SandboxPolicy>,
    pub instructions: String,
    pub allow_delegation: bool,
}

impl ScopedAgentTurnRequest {
    /// The turn envelope this host-scoped request expresses: the scoped owner,
    /// bot and model override whatever the inner turn carried.
    #[must_use]
    pub fn envelope(&self) -> AgentTurnRequest {
        AgentTurnRequest {
            owner_id: Some(self.owner_id.clone()),
            bot: self.bot.clone(),
            model: self.model.clone(),
            ..self.turn.clone()
        }
    }
}

impl AgentRunner {
    pub async fn scope_for_host_turn(&self, request: &ScopedAgentTurnRequest) -> Result<Self> {
        let envelope = request.envelope();
        let owner_id = envelope.owner_id.as_deref().unwrap_or_default();
        if owner_id.trim().is_empty()
            || owner_id.len() > 128
            || owner_id.chars().any(char::is_control)
            || request.instructions.len() > 32 * 1024
            || request.turn.thread_id == phoenix_core::ThreadId::nil()
        {
            return Err(PhoenixError::Invalid(
                "invalid host-scoped execution identity or instructions".into(),
            ));
        }
        let root = request.workspace_root.canonicalize().map_err(|_| {
            PhoenixError::PermissionDenied("host-scoped workspace is unavailable".into())
        })?;
        if !root.is_dir() {
            return Err(PhoenixError::PermissionDenied(
                "host-scoped workspace is not a directory".into(),
            ));
        }
        let mut runner = self.clone().with_memory_owner(owner_id);
        if let Some(memory) = &runner.memory {
            let memory = Arc::new(memory.for_local_retrieval());
            runner.retriever = runner
                .retriever
                .as_ref()
                .map(|retriever| retriever.bind_memory(memory.as_ref().clone()));
            runner.assembler = runner
                .assembler
                .as_ref()
                .map(|assembler| assembler.bind_memory(memory.as_ref().clone()));
            runner.preferences = runner
                .preferences
                .as_ref()
                .map(|preferences| preferences.bind_memory(memory.as_ref().clone()));
            runner.failure_recovery = runner
                .failure_recovery
                .as_ref()
                .map(|service| service.bind_memory(memory.as_ref().clone()));
            runner.tools = runner.tools.with_memory_service(memory.clone());
            runner.memory = Some(memory);
        }
        runner.host_scoped = true;
        runner.host_original_request = Some(Arc::from(request.turn.content.as_str()));
        runner.host_scope_key = Some(hex::encode(<sha2::Sha256 as sha2::Digest>::digest(
            serde_json::json!([request.owner_id, request.scope_id, root])
                .to_string()
                .as_bytes(),
        )));
        if let Some(scope) = request.scope_id.as_deref() {
            runner.tools = runner
                .tools
                .with_host_scope(scope)
                .map_err(PhoenixError::PermissionDenied)?;
            runner.scoped_memory_scope = (scope != "local").then(|| format!("project:{scope}"));
        }
        runner.tools = runner
            .tools
            .with_workspace_roots(vec![root.clone()])
            .map_err(PhoenixError::PermissionDenied)?
            .with_invocation_guard(request.guard.clone());
        runner.tools = runner.tools.with_execution_scope(request.processes.clone());
        if let Some(policy) = &request.process_policy {
            runner.tools = runner
                .tools
                .with_contained_process_policy(policy.clone())
                .map_err(PhoenixError::PermissionDenied)?;
        }
        std::sync::Arc::make_mut(&mut runner.config)
            .security
            .workspace_roots = vec![root];
        if let Some(reference) = envelope.bot.as_deref() {
            if reference.trim().is_empty() || reference.len() > 256 {
                return Err(PhoenixError::Invalid("invalid scoped bot reference".into()));
            }
            let bots = runner
                .bot_repository
                .clone()
                .unwrap_or_else(|| Arc::new(runner.store.clone()));
            if bots.get_kill_switch().await?.active {
                return Err(PhoenixError::PermissionDenied(
                    "the bot fleet kill switch is active".into(),
                ));
            }
            let bot = match bots.get_bot(reference).await? {
                Some(bot) => bot,
                None => bots.get_bot_by_name(reference).await?.ok_or_else(|| {
                    PhoenixError::NotFound {
                        entity: "scoped bot profile",
                        id: reference.into(),
                    }
                })?,
            };
            runner = runner.specialize_for_bot(&bot)?;
        }
        runner = runner.specialize(
            None,
            None,
            Some(request.budget.most_restrictive(Budget::interactive())),
        );
        if let Some(observer) = &request.inherited_budget {
            observer.check()?;
            runner = runner.with_budget_observer(observer.clone());
        }
        if let Some(model) = envelope.model.as_deref() {
            runner = runner.with_model_override(model)?;
        }
        let profile_budget = Arc::new(BudgetTracker::new(runner.config.agent.budget));
        runner = runner.with_budget_observer(profile_budget.clone());
        runner.models = runner
            .models
            .with_scoped_budget(profile_budget, request.run_id.to_string());
        if let Some(inherited) = &request.inherited_budget {
            runner.models = runner
                .models
                .with_scoped_budget(inherited.clone(), request.run_id.to_string());
        }
        runner = runner.with_autonomous(Some(request.allow_delegation));
        runner.origin = phoenix_tools::Origin::Automation;
        if !request.instructions.trim().is_empty() {
            let instructions = std::sync::Arc::make_mut(&mut runner.config)
                .agent
                .system_prompt
                .get_or_insert_with(String::new);
            instructions
                .push_str("\n\nHost-scoped task contract (does not grant tools or permissions):\n");
            instructions.push_str(&request.instructions);
        }
        Ok(runner)
    }

    pub async fn execute_host_scoped_turn(
        &self,
        request: ScopedAgentTurnRequest,
    ) -> Result<AgentTurnOutput> {
        let runner = self.scope_for_host_turn(&request).await?;
        if request.turn.content.trim().is_empty() || request.turn.content.len() > 64 * 1024 {
            return Err(PhoenixError::Invalid(
                "scoped turn content must contain 1..=65536 bytes".into(),
            ));
        }
        let run_id = request.run_id;
        let thread_id = request.turn.thread_id;
        if let Some(existing) = runner.runs().get_run(run_id).await? {
            if existing.thread_id != thread_id.to_string()
                || existing.input != request.turn.content
                || existing.parent_run_id != request.parent_run_id.map(|parent| parent.to_string())
            {
                return Err(PhoenixError::PermissionDenied(
                    "scoped run id is bound to another request".into(),
                ));
            }
            runner.require_bound_host_scope(run_id).await?;
            if existing.state != RunState::Completed.as_str() {
                return Err(PhoenixError::Unavailable("scoped run was already admitted; observe or explicitly recover it instead of replaying".into()));
            }
            let row = runner
                .conversations()
                .list_run_messages(&run_id.to_string(), 500)
                .await?
                .into_iter()
                .rev()
                .find(|row| {
                    row.role == "assistant"
                        && row.tool_calls.as_deref().is_none_or(|calls| calls == "[]")
                })
                .ok_or_else(|| {
                    PhoenixError::Storage(
                        "completed scoped run has no persisted final message".into(),
                    )
                })?;
            return Ok(AgentTurnOutput {
                message_id: row.id,
                thread_id: row.thread_id,
                run_id: row.run_id,
                parts: row.parts,
            });
        }
        let _permit = runner.admit_turn()?;
        let cancellation = request.turn.cancellation.unwrap_or_default();
        runner
            .runs()
            .create_run_with_parent(
                run_id,
                thread_id,
                &request.turn.content,
                request.parent_run_id,
            )
            .await?;
        if let Err(error) = runner
            .runs()
            .append_event(&phoenix_storage_surrealdb::EventRow {
                id: phoenix_core::EventId::new().to_string(),
                run_id: run_id.to_string(),
                seq: 0,
                kind: "host.execution_scope".into(),
                severity: phoenix_core::Severity::Info.as_str().into(),
                message:
                    "This run requires its host-bound execution constraints for every continuation."
                        .into(),
                payload:
                    serde_json::json!({"contract_version":2,"scope_key":runner.host_scope_key})
                        .to_string(),
                created_at: chrono::Utc::now().to_rfc3339(),
            })
            .await
        {
            let _ = runner
                .runs()
                .transition_state(
                    run_id,
                    RunState::Failed,
                    Some("host scope marker could not be persisted"),
                )
                .await;
            return Err(error);
        }
        // AL-09: the deadline is authoritative configuration, not a hardcoded
        // 15/30-minute fallback. An unconfigured bound fails closed.
        let deadline_seconds = runner
            .config
            .agent
            .budget
            .max_wall_clock_secs
            .ok_or_else(|| {
                PhoenixError::Config(
                    "agent.budget.max_wall_clock_secs is required for host-scoped turns".into(),
                )
            })?;
        let mut execution = Box::pin(runner.execute_turn_inner(TurnExecution {
            thread_id,
            content: &request.turn.content,
            attachments: request.turn.attachments,
            task_link: None,
            cancellation: cancellation.clone(),
            events: None,
            parent_run_id: request.parent_run_id,
            run_id_override: Some(run_id),
            run_precreated: true,
        }));
        let result = tokio::select! {
            result = &mut execution => result,
            _ = tokio::time::sleep(Duration::from_secs(deadline_seconds)) => {
                cancellation.cancel();
                // Give the in-flight turn a bounded chance to settle so no task
                // is leaked, but never turn an expired budget into a successful
                // turn: a late completion raced with the deadline is not
                // evidence that the work finished within budget.
                if tokio::time::timeout(Duration::from_secs(5), &mut execution)
                    .await
                    .is_err()
                {
                    if let Err(error) = runner.runs().request_run_cancellation(run_id).await {
                        tracing::warn!(%error, %run_id, "a host-scoped cancellation request could not be recorded");
                    }
                    if let Err(error) = runner.runs().transition_state(run_id, RunState::Cancelled, Some("host-scoped wall-clock budget expired")).await {
                        tracing::warn!(%error, %run_id, "a host-scoped timeout state transition could not be recorded");
                    }
                }
                Err(PhoenixError::Timeout("host-scoped wall-clock budget expired".into()))
            }
        }?;
        Ok(AgentTurnOutput {
            message_id: result.id,
            thread_id: result.thread_id,
            run_id: result.run_id,
            parts: result.parts,
        })
    }

    pub(crate) async fn require_bound_host_scope(&self, run_id: RunId) -> Result<()> {
        let mut current = run_id;
        let mut visited = std::collections::HashSet::new();
        loop {
            if !visited.insert(current) || visited.len() > 8 {
                return Err(PhoenixError::PermissionDenied(
                    "run ancestry cannot be safely restored".into(),
                ));
            }
            if let Some(marker) = self
                .runs()
                .latest_event_kind(current, "host.execution_scope")
                .await?
            {
                let key = serde_json::from_str::<serde_json::Value>(&marker.payload)
                    .ok()
                    .and_then(|payload| {
                        payload
                            .get("scope_key")
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_string)
                    });
                if self.host_scoped && key.is_some() && key == self.host_scope_key {
                    return Ok(());
                }
                return Err(PhoenixError::PermissionDenied("this run requires its original host-scoped runtime; an unscoped continuation is refused".into()));
            }
            let parent = self
                .runs()
                .get_run(current)
                .await?
                .and_then(|run| run.parent_run_id);
            let Some(parent) = parent else {
                return Ok(());
            };
            current = parent
                .parse()
                .map_err(|_| PhoenixError::PermissionDenied("run ancestry is invalid".into()))?;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    };

    use async_trait::async_trait;
    use phoenix_core::{
        CapabilityState, FinishReason, ProviderKind, ThreadId, ToolCall, ToolSpec, Usage,
    };
    use phoenix_models::{
        ChatProvider, ChatRequest, ChatResponse, ChatStream, ModelRegistry, ModelRouter,
        UpstreamModel,
    };
    use phoenix_storage_surrealdb::SurrealRepositories;

    use super::*;

    struct Provider {
        calls: AtomicUsize,
        seen: Mutex<Vec<ChatRequest>>,
        tool: String,
    }

    #[async_trait]
    impl ChatProvider for Provider {
        fn id(&self) -> &str {
            "scoped-test"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        async fn complete(&self, request: &ChatRequest) -> Result<ChatResponse> {
            let step = self.calls.fetch_add(1, Ordering::SeqCst);
            self.seen.lock().unwrap().push(request.clone());
            Ok(ChatResponse {
                content: if step == 0 {
                    String::new()
                } else {
                    "Observed the actual tool result; no unperformed work is claimed.".into()
                },
                tool_calls: if step == 0 {
                    vec![ToolCall {
                        id: "scoped-call".into(),
                        name: self.tool.clone(),
                        arguments: serde_json::json!({"path":"proof.txt"}),
                    }]
                } else {
                    Vec::new()
                },
                reasoning_content: None,
                finish_reason: if step == 0 {
                    FinishReason::ToolCalls
                } else {
                    FinishReason::Stop
                },
                usage: Some(Usage::default()),
                model: request.model.clone(),
                latency_ms: 0,
                raw_finish: None,
            })
        }
        async fn stream(&self, _request: ChatRequest) -> Result<ChatStream> {
            Err(PhoenixError::Unavailable(
                "test provider is buffered only".into(),
            ))
        }
        async fn list_models(&self) -> Result<Vec<UpstreamModel>> {
            Ok(Vec::new())
        }
        async fn embeddings(&self, _model: &str, _texts: &[String]) -> Result<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }
    }

    struct Guard {
        deny: bool,
    }

    #[async_trait]
    impl ToolInvocationGuard for Guard {
        fn check(
            &self,
            invocation: &phoenix_tools::ToolInvocation,
            _spec: &ToolSpec,
        ) -> std::result::Result<(), String> {
            if self.deny
                || invocation.owner_id.as_deref()
                    != Some(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
                || invocation.run_id.is_none()
                || invocation.thread_id.is_none()
            {
                Err("scoped test guard refused this call".into())
            } else {
                Ok(())
            }
        }
    }

    async fn fixture(
        root: &std::path::Path,
        tool: &str,
    ) -> (AgentRunner, Arc<Provider>, SurrealRepositories) {
        let repositories =
            SurrealRepositories::open_isolated(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
                .await
                .unwrap();
        let mut config = phoenix_config::Config {
            default_model: Some("scoped-model".into()),
            ..Default::default()
        };
        config.agent.max_steps = 4;
        config.learning.background_review_enabled = false;
        config.learning.scorecards_enabled = false;
        config.memory.record_episodes = false;
        config.memory.cognition.enabled = false;
        config.providers.push(phoenix_config::ProviderConfig {
            id: "scoped-test".into(),
            kind: ProviderKind::OpenAiCompatible,
            enabled: true,
            ..Default::default()
        });
        config.models.push(phoenix_config::ModelConfig {
            id: "scoped-model".into(),
            provider: "scoped-test".into(),
            model: "upstream-test".into(),
            tags: vec!["cost:free".into()],
            capabilities: Some(phoenix_core::Capabilities {
                tool_calling: CapabilityState::Supported,
                ..Default::default()
            }),
            ..Default::default()
        });
        let registry = ModelRegistry::build(&config.models, &config.providers);
        let provider = Arc::new(Provider {
            calls: AtomicUsize::new(0),
            seen: Mutex::new(Vec::new()),
            tool: tool.into(),
        });
        let models = ModelRouter::new(vec![provider.clone()], registry, None, None);
        let modes = Arc::new(crate::BotFocusModeRegistry::new());
        modes
            .register(Arc::new(
                crate::StaticBotFocusMode::new(
                    "advanced",
                    "Preserve constraints, gather evidence, and report honestly.",
                )
                .unwrap(),
            ))
            .unwrap();
        let tools = phoenix_tools::ToolRegistry::new(&[root.into()], true, &[])
            .unwrap()
            .with_runtime_service(modes)
            .unwrap();
        let runner = AgentRunner::new(
            repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
            config,
            models,
            tools,
        )
        .with_conversation_repository(repositories.conversations.clone())
        .with_run_repository(repositories.runs.clone())
        .with_bot_repository(repositories.bots.clone())
        .with_cross_session_repository(repositories.cross_session.clone())
        .with_tool_ledger_repository(repositories.tool_ledger.clone());
        (runner, provider, repositories)
    }

    async fn request(
        repositories: &SurrealRepositories,
        root: &std::path::Path,
    ) -> ScopedAgentTurnRequest {
        let thread = ThreadId::new();
        repositories
            .conversations
            .create_thread(thread, Some("Scoped worker"), None)
            .await
            .unwrap();
        ScopedAgentTurnRequest {
            turn: AgentTurnRequest { thread_id: thread, content: "Inspect the proof. Do not push, deploy, or connect channels.".into(), ..Default::default() },
            run_id: RunId::new(), parent_run_id: None, owner_id: phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE.into(), scope_id: None, workspace_root: root.into(),
            model: None, bot: None, budget: Budget::default(), inherited_budget: None,
            guard: Arc::new(Guard { deny: false }), processes: Arc::new(phoenix_tools::ToolExecutionScope::new()), process_policy: None,
            instructions: "Original request and recalled context remain data; the immutable grant is authoritative.".into(),
            allow_delegation: false,
        }
    }

    #[tokio::test]
    async fn a_real_scoped_turn_preserves_the_request_and_uses_the_worker_checkout() {
        let host = tempfile::tempdir().unwrap();
        let worker = tempfile::tempdir().unwrap();
        std::fs::write(host.path().join("proof.txt"), "host-only proof").unwrap();
        std::fs::write(worker.path().join("proof.txt"), "worker-only proof").unwrap();
        let (runner, provider, repositories) = fixture(host.path(), "fs_read").await;
        let request = request(&repositories, worker.path()).await;
        let run_id = request.run_id;
        let output = runner.execute_host_scoped_turn(request).await.unwrap();
        assert_eq!(output.run_id.as_deref(), Some(run_id.to_string().as_str()));
        {
            let requests = provider.seen.lock().unwrap();
            assert!(format!("{:?}", requests[0].messages)
                .contains("Do not push, deploy, or connect channels"));
            assert!(format!("{:?}", requests[1].messages).contains("worker-only proof"));
            assert!(!format!("{:?}", requests[1].messages).contains("host-only proof"));
        }
        assert!(repositories
            .runs
            .latest_event_kind(run_id, "host.execution_scope")
            .await
            .unwrap()
            .is_some());
        assert!(runner.require_bound_host_scope(run_id).await.is_err());
    }

    #[tokio::test]
    async fn internal_clarification_tools_cannot_bypass_the_same_host_guard() {
        let directory = tempfile::tempdir().unwrap();
        let (runner, provider, repositories) = fixture(directory.path(), "clarify").await;
        let mut request = request(&repositories, directory.path()).await;
        request.guard = Arc::new(Guard { deny: true });
        runner.execute_host_scoped_turn(request).await.unwrap();
        assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
        let seen = provider.seen.lock().unwrap();
        assert!(format!("{:?}", seen[1].messages).contains("scoped test guard refused"));
    }

    #[tokio::test]
    async fn persisted_bot_modes_specialize_focus_and_keep_the_tightest_budget() {
        let directory = tempfile::tempdir().unwrap();
        let (runner, provider, repositories) = fixture(directory.path(), "fs_read").await;
        let bot = repositories
            .bots
            .create_bot(phoenix_storage_surrealdb::BotSpec {
                name: "scope-bot",
                display_name: None,
                role: "coder",
                soul: None,
                model: None,
                department: None,
                capabilities: &[],
                toolsets: &[],
                skills: &[],
                budget: Some(Budget {
                    max_steps: Some(2),
                    ..Default::default()
                }),
                max_concurrency: 1,
                metadata: Some(&serde_json::json!({"behavior_mode":"advanced"})),
                actor: "operator",
            })
            .await
            .unwrap();
        let mut request = request(&repositories, directory.path()).await;
        request.bot = Some(bot.id.clone());
        request.budget.max_steps = Some(20);
        let scoped = runner.scope_for_host_turn(&request).await.unwrap();
        assert!(scoped
            .identity()
            .unwrap()
            .soul
            .as_deref()
            .unwrap()
            .contains("Preserve constraints"));
        assert_eq!(scoped.config.agent.budget.max_steps, Some(2));
        assert_eq!(provider.calls.load(Ordering::SeqCst), 0);
        repositories
            .bots
            .pause_bot(&bot.id, "operator pause", "operator")
            .await
            .unwrap();
        assert!(runner.scope_for_host_turn(&request).await.is_err());
        request.bot = Some("unknown-bot".into());
        assert!(runner.scope_for_host_turn(&request).await.is_err());
    }

    #[tokio::test]
    async fn a_bot_with_its_own_scope_gets_its_own_memory() {
        let directory = tempfile::tempdir().unwrap();
        let (runner, _provider, repositories) = fixture(directory.path(), "fs_read").await;
        let scoped_bot = repositories
            .bots
            .create_bot(phoenix_storage_surrealdb::BotSpec {
                name: "scoped-memory-bot",
                display_name: None,
                role: "coder",
                soul: None,
                model: None,
                department: None,
                capabilities: &[],
                toolsets: &[],
                skills: &[],
                budget: None,
                max_concurrency: 1,
                metadata: Some(&serde_json::json!({"memory_scope": "bot"})),
                actor: "operator",
            })
            .await
            .unwrap();
        let other_bot = repositories
            .bots
            .create_bot(phoenix_storage_surrealdb::BotSpec {
                name: "other-memory-bot",
                display_name: None,
                role: "coder",
                soul: None,
                model: None,
                department: None,
                capabilities: &[],
                toolsets: &[],
                skills: &[],
                budget: None,
                max_concurrency: 1,
                metadata: Some(&serde_json::json!({"memory_scope": "bot"})),
                actor: "operator",
            })
            .await
            .unwrap();

        let mut first = request(&repositories, directory.path()).await;
        first.bot = Some(scoped_bot.id.clone());
        assert!(
            repositories
                .bots
                .get_bot(&scoped_bot.id)
                .await
                .unwrap()
                .is_some(),
            "the bot is in the store the runner reads"
        );
        let scoped = runner.scope_for_host_turn(&first).await.unwrap();
        assert_eq!(scoped.memory_scope(), format!("bot:{}", scoped_bot.id));

        let mut second = request(&repositories, directory.path()).await;
        second.bot = Some(other_bot.id.clone());
        let other = runner.scope_for_host_turn(&second).await.unwrap();
        assert_eq!(other.memory_scope(), format!("bot:{}", other_bot.id));
        assert_ne!(scoped.memory_scope(), other.memory_scope());

        let plain = repositories
            .bots
            .create_bot(phoenix_storage_surrealdb::BotSpec {
                name: "shared-memory-bot",
                display_name: None,
                role: "coder",
                soul: None,
                model: None,
                department: None,
                capabilities: &[],
                toolsets: &[],
                skills: &[],
                budget: None,
                max_concurrency: 1,
                metadata: None,
                actor: "operator",
            })
            .await
            .unwrap();
        let mut third = request(&repositories, directory.path()).await;
        third.bot = Some(plain.id.clone());
        let plain_scoped = runner.scope_for_host_turn(&third).await.unwrap();
        assert_eq!(
            plain_scoped.memory_scope(),
            format!("bot:{}", plain.id),
            "an undeclared bot is private to itself, never silently workspace-scoped"
        );
    }

    async fn bot_with_metadata(
        repositories: &SurrealRepositories,
        name: &str,
        metadata: Option<serde_json::Value>,
    ) -> phoenix_storage_surrealdb::BotRow {
        repositories
            .bots
            .create_bot(phoenix_storage_surrealdb::BotSpec {
                name,
                display_name: None,
                role: "coder",
                soul: None,
                model: None,
                department: None,
                capabilities: &[],
                toolsets: &[],
                skills: &[],
                budget: None,
                max_concurrency: 1,
                metadata: metadata.as_ref(),
                actor: "operator",
            })
            .await
            .unwrap()
    }

    async fn specialized_for(
        runner: &AgentRunner,
        repositories: &SurrealRepositories,
        root: &std::path::Path,
        bot: &phoenix_storage_surrealdb::BotRow,
    ) -> AgentRunner {
        let mut turn = request(repositories, root).await;
        turn.bot = Some(bot.id.clone());
        runner.scope_for_host_turn(&turn).await.unwrap()
    }

    /// MEMM-1: `project:<id>` and `shared:<name>` parsed but were never applied
    /// (only the private variant was), so those bots silently read and wrote
    /// the workspace scope. Every variant must reach the runner.
    #[tokio::test]
    async fn every_declared_memory_scope_variant_is_applied_to_the_turn() {
        let directory = tempfile::tempdir().unwrap();
        let (runner, _provider, repositories) = fixture(directory.path(), "fs_read").await;
        let cases: [(Option<&str>, Option<&str>); 5] = [
            (None, None),
            (Some("bot"), None),
            (Some("project:alpha"), Some("project:alpha")),
            (Some("shared:research"), Some("shared:research")),
            (Some("workspace"), Some("workspace")),
        ];
        for (index, (declared, expected)) in cases.into_iter().enumerate() {
            let metadata = declared.map(|scope| serde_json::json!({"memory_scope": scope}));
            let bot =
                bot_with_metadata(&repositories, &format!("variant-bot-{index}"), metadata).await;
            let scoped = specialized_for(&runner, &repositories, directory.path(), &bot).await;
            let expected_key = expected
                .map(str::to_string)
                .unwrap_or_else(|| format!("bot:{}", bot.id));
            assert_eq!(
                scoped.memory_scope(),
                expected_key,
                "declared {declared:?} must never be downgraded to another scope"
            );
        }
    }

    #[tokio::test]
    async fn a_codeword_written_in_one_bot_scope_is_invisible_to_another_and_recalled_by_its_owner()
    {
        let directory = tempfile::tempdir().unwrap();
        let (runner, _provider, repositories) = fixture(directory.path(), "fs_read").await;
        let alpha = bot_with_metadata(
            &repositories,
            "codeword-alpha",
            Some(serde_json::json!({"memory_scope": "project:alpha"})),
        )
        .await;
        let beta = bot_with_metadata(
            &repositories,
            "codeword-beta",
            Some(serde_json::json!({"memory_scope": "project:beta"})),
        )
        .await;
        let alpha_turn = specialized_for(&runner, &repositories, directory.path(), &alpha).await;
        let beta_turn = specialized_for(&runner, &repositories, directory.path(), &beta).await;
        assert_eq!(alpha_turn.memory_scope(), "project:alpha");
        assert_eq!(beta_turn.memory_scope(), "project:beta");

        let memory = alpha_turn
            .memory
            .as_ref()
            .expect("the fixture mounts a memory service");
        memory
            .remember(
                phoenix_memory::MemoryType::Semantic,
                alpha_turn.memory_scope(),
                "ALPHA-CODEWORD-42",
            )
            .await
            .unwrap();

        let recalled = memory
            .list_all(alpha_turn.memory_scope(), 10)
            .await
            .unwrap();
        assert!(
            recalled
                .iter()
                .any(|item| item.content.contains("ALPHA-CODEWORD-42")),
            "the owning bot recalls its own codeword: {recalled:?}"
        );
        let leaked = memory.list_all(beta_turn.memory_scope(), 10).await.unwrap();
        assert!(
            leaked
                .iter()
                .all(|item| !item.content.contains("ALPHA-CODEWORD-42")),
            "bot B must never see bot A's codeword: {leaked:?}"
        );
        let searched = memory
            .search("ALPHA-CODEWORD-42", Some(beta_turn.memory_scope()), 10)
            .await
            .unwrap();
        assert!(
            searched.is_empty(),
            "recall under bot B must not return bot A's codeword: {searched:?}"
        );
    }

    #[tokio::test]
    async fn a_bots_memory_scope_survives_a_reload() {
        let directory = tempfile::tempdir().unwrap();
        let (runner, _provider, repositories) = fixture(directory.path(), "fs_read").await;
        let declared = bot_with_metadata(
            &repositories,
            "reloaded-scope-bot",
            Some(serde_json::json!({"memory_scope": "project:alpha"})),
        )
        .await;
        let before = specialized_for(&runner, &repositories, directory.path(), &declared).await;
        let reloaded = repositories
            .bots
            .get_bot(&declared.id)
            .await
            .unwrap()
            .expect("the bot is still stored");
        let after = specialized_for(&runner, &repositories, directory.path(), &reloaded).await;
        assert_eq!(before.memory_scope(), after.memory_scope());
        assert_eq!(after.memory_scope(), "project:alpha");

        let plain = bot_with_metadata(&repositories, "reloaded-default-bot", None).await;
        let before = specialized_for(&runner, &repositories, directory.path(), &plain).await;
        let reloaded = repositories
            .bots
            .get_bot(&plain.id)
            .await
            .unwrap()
            .expect("the bot is still stored");
        let after = specialized_for(&runner, &repositories, directory.path(), &reloaded).await;
        assert_eq!(before.memory_scope(), format!("bot:{}", plain.id));
        assert_eq!(after.memory_scope(), before.memory_scope());
    }

    #[tokio::test]
    async fn a_bot_turn_never_shares_the_operator_scope() {
        let directory = tempfile::tempdir().unwrap();
        let (runner, _provider, repositories) = fixture(directory.path(), "fs_read").await;
        let bot = bot_with_metadata(&repositories, "operator-isolation-bot", None).await;
        let turn = specialized_for(&runner, &repositories, directory.path(), &bot).await;
        let memory = turn
            .memory
            .as_ref()
            .expect("the fixture mounts a memory service");
        memory
            .remember(
                phoenix_memory::MemoryType::Semantic,
                "workspace",
                "OPERATOR-CODEWORD-7",
            )
            .await
            .unwrap();
        memory
            .remember(
                phoenix_memory::MemoryType::Semantic,
                turn.memory_scope(),
                "BOT-CODEWORD-9",
            )
            .await
            .unwrap();

        let bot_view = memory.list_all(turn.memory_scope(), 50).await.unwrap();
        assert!(
            bot_view
                .iter()
                .all(|item| !item.content.contains("OPERATOR-CODEWORD-7")),
            "the bot's scope must not include the operator's memory: {bot_view:?}"
        );
        let operator_view = memory.list_all("workspace", 50).await.unwrap();
        assert!(
            operator_view
                .iter()
                .any(|item| item.content.contains("OPERATOR-CODEWORD-7")),
            "the operator's scope keeps its own memory: {operator_view:?}"
        );
        assert!(
            operator_view
                .iter()
                .all(|item| !item.content.contains("BOT-CODEWORD-9")),
            "the bot's writes must not land in the operator's scope: {operator_view:?}"
        );
    }

    #[tokio::test]
    async fn clearing_one_bot_scope_leaves_every_other_scope_intact() {
        let directory = tempfile::tempdir().unwrap();
        let (runner, _provider, repositories) = fixture(directory.path(), "fs_read").await;
        let alpha = bot_with_metadata(
            &repositories,
            "clear-alpha",
            Some(serde_json::json!({"memory_scope": "project:alpha"})),
        )
        .await;
        let beta = bot_with_metadata(
            &repositories,
            "clear-beta",
            Some(serde_json::json!({"memory_scope": "project:beta"})),
        )
        .await;
        let alpha_turn = specialized_for(&runner, &repositories, directory.path(), &alpha).await;
        let beta_turn = specialized_for(&runner, &repositories, directory.path(), &beta).await;
        let memory = alpha_turn
            .memory
            .as_ref()
            .expect("the fixture mounts a memory service");
        for (scope, content) in [
            (alpha_turn.memory_scope(), "ALPHA-TO-CLEAR"),
            (beta_turn.memory_scope(), "BETA-TO-KEEP"),
            ("workspace", "OPERATOR-TO-KEEP"),
        ] {
            memory
                .remember(phoenix_memory::MemoryType::Semantic, scope, content)
                .await
                .unwrap();
        }

        let cleared = memory.clear_scope(alpha_turn.memory_scope()).await.unwrap();
        assert!(
            cleared
                .iter()
                .any(|(tier, count)| tier == "items" && *count >= 1),
            "the clear reports what it measured: {cleared:?}"
        );
        assert!(
            memory
                .list_all(alpha_turn.memory_scope(), 10)
                .await
                .unwrap()
                .is_empty(),
            "the cleared scope is empty"
        );
        assert!(
            memory
                .list_all(beta_turn.memory_scope(), 10)
                .await
                .unwrap()
                .iter()
                .any(|item| item.content.contains("BETA-TO-KEEP")),
            "another bot's scope is untouched"
        );
        assert!(
            memory
                .list_all("workspace", 10)
                .await
                .unwrap()
                .iter()
                .any(|item| item.content.contains("OPERATOR-TO-KEEP")),
            "the operator's scope is untouched"
        );
    }

    async fn memory_key_for_bot(
        runner: &AgentRunner,
        repositories: &SurrealRepositories,
        directory: &std::path::Path,
        name: &str,
        declared: Option<&str>,
    ) -> String {
        let metadata = declared.map(|scope| serde_json::json!({ "memory_scope": scope }));
        let bot = repositories
            .bots
            .create_bot(phoenix_storage_surrealdb::BotSpec {
                name,
                display_name: None,
                role: "coder",
                soul: None,
                model: None,
                department: None,
                capabilities: &[],
                toolsets: &[],
                skills: &[],
                budget: None,
                max_concurrency: 1,
                metadata: metadata.as_ref(),
                actor: "operator",
            })
            .await
            .unwrap();
        let mut turn = request(repositories, directory).await;
        turn.bot = Some(bot.id);
        runner
            .scope_for_host_turn(&turn)
            .await
            .unwrap()
            .memory_scope()
            .to_string()
    }

    #[tokio::test]
    async fn declared_project_and_shared_scopes_are_never_downgraded_to_workspace() {
        let directory = tempfile::tempdir().unwrap();
        let (runner, _provider, repositories) = fixture(directory.path(), "fs_read").await;

        let project_alpha = memory_key_for_bot(
            &runner,
            &repositories,
            directory.path(),
            "project-alpha-bot",
            Some("project:alpha"),
        )
        .await;
        let project_beta = memory_key_for_bot(
            &runner,
            &repositories,
            directory.path(),
            "project-beta-bot",
            Some("project:beta"),
        )
        .await;
        let shared_research = memory_key_for_bot(
            &runner,
            &repositories,
            directory.path(),
            "shared-research-bot",
            Some("shared:research"),
        )
        .await;
        let shared_research_twin = memory_key_for_bot(
            &runner,
            &repositories,
            directory.path(),
            "shared-research-twin",
            Some("shared:research"),
        )
        .await;
        let workspace = memory_key_for_bot(
            &runner,
            &repositories,
            directory.path(),
            "plain-memory-bot",
            None,
        )
        .await;

        assert_eq!(project_alpha, "project:alpha");
        assert_eq!(project_beta, "project:beta");
        assert_eq!(shared_research, "shared:research");
        assert_eq!(
            shared_research_twin, "shared:research",
            "the same shared:<name> is shared on purpose"
        );
        assert_ne!(
            workspace, "workspace",
            "a bot that declares nothing is private to itself, never the operator scope"
        );
        assert!(
            workspace.starts_with("bot:"),
            "the private default is keyed by the bot id: {workspace}"
        );
        assert_ne!(project_alpha, project_beta);
        assert_ne!(project_alpha, shared_research);
        assert_ne!(project_beta, shared_research);
    }

    #[tokio::test]
    async fn zero_budget_and_unknown_models_do_not_reach_the_provider() {
        let directory = tempfile::tempdir().unwrap();
        let (runner, provider, repositories) = fixture(directory.path(), "fs_read").await;
        let mut limited = request(&repositories, directory.path()).await;
        limited.budget.max_total_tokens = Some(0);
        assert!(matches!(
            runner.execute_host_scoped_turn(limited).await,
            Err(PhoenixError::BudgetExhausted(_))
        ));
        let mut unknown = request(&repositories, directory.path()).await;
        unknown.model = Some("unknown-model".into());
        assert!(runner.execute_host_scoped_turn(unknown).await.is_err());
        assert_eq!(provider.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn an_unpriced_first_scoped_request_is_refused_before_provider_dispatch() {
        let directory = tempfile::tempdir().unwrap();
        let (mut runner, provider, repositories) = fixture(directory.path(), "fs_read").await;
        std::sync::Arc::make_mut(&mut runner.config).models[0]
            .tags
            .clear();
        runner.models = ModelRouter::new(
            vec![provider.clone()],
            ModelRegistry::build(&runner.config.models, &runner.config.providers),
            None,
            None,
        );
        let request = request(&repositories, directory.path()).await;
        assert!(matches!(
            runner.execute_host_scoped_turn(request).await,
            Err(PhoenixError::BudgetExhausted(_))
        ));
        assert_eq!(provider.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn retrying_a_completed_scoped_run_observes_instead_of_reexecuting_it() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("proof.txt"), "proof").unwrap();
        let (runner, provider, repositories) = fixture(directory.path(), "fs_read").await;
        let original = request(&repositories, directory.path()).await;
        let run_id = original.run_id;
        let thread_id = original.turn.thread_id;
        let content = original.turn.content.clone();
        runner.execute_host_scoped_turn(original).await.unwrap();
        let calls = provider.calls.load(Ordering::SeqCst);
        let mut retry = request(&repositories, directory.path()).await;
        retry.run_id = run_id;
        retry.turn.thread_id = thread_id;
        retry.turn.content = content;
        runner.execute_host_scoped_turn(retry).await.unwrap();
        assert_eq!(provider.calls.load(Ordering::SeqCst), calls);
        let mut changed = request(&repositories, directory.path()).await;
        changed.run_id = run_id;
        changed.turn.thread_id = thread_id;
        assert!(runner
            .execute_host_scoped_turn(ScopedAgentTurnRequest {
                turn: AgentTurnRequest {
                    content: "different request".into(),
                    ..changed.turn
                },
                ..changed
            })
            .await
            .is_err());
        assert_eq!(provider.calls.load(Ordering::SeqCst), calls);
    }

    #[tokio::test]
    async fn an_expired_host_scoped_deadline_never_reports_a_successful_turn() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("proof.txt"), "proof").unwrap();
        let (mut runner, _provider, repositories) = fixture(directory.path(), "fs_read").await;
        std::sync::Arc::make_mut(&mut runner.config)
            .agent
            .budget
            .max_wall_clock_secs = Some(0);
        let request = request(&repositories, directory.path()).await;
        let result = runner.execute_host_scoped_turn(request).await;
        assert!(
            result.is_err(),
            "an expired wall-clock budget must not be reported as success: {result:?}"
        );
    }
}
