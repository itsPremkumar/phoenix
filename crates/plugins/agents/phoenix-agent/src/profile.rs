//! Named runner profiles and the one turn envelope that applies them.
//!
//! A profile is the policy half of a turn (origin, owner requirement,
//! delegation); the envelope is the data half (owner, bot, model). Both are
//! applied in exactly one place, [`AgentRunner::apply_turn_envelope`].

use phoenix_core::{PhoenixError, Result};
use phoenix_storage_surrealdb::BotRow;
use phoenix_tools::Origin;
use serde::{Deserialize, Serialize};

use crate::{AgentRunner, AgentTurnRequest};

/// The named transport profile of one agent turn.
///
/// The origin table encodes the gate policy: no background or automation
/// profile may keep `Origin::LoopRun`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunnerProfile {
    /// CLI, TUI and interactive API chat.
    #[default]
    Interactive,
    /// An inbound channel turn.
    Channel,
    /// A subagent or managed task worker.
    ManagedWorker,
    /// A claimed task execution.
    TaskWorker,
    /// The cron scheduler.
    Scheduler,
    /// An automation job.
    Automation,
    /// Autopilot, proactive work or a workflow node.
    BackgroundWorker,
    /// A planner inside the interactive loop.
    Planner,
    /// A harness rollout.
    Evaluation,
    /// An evolution skill evaluation.
    SkillEvaluation,
}

impl RunnerProfile {
    /// Every named profile, in declaration order.
    pub const ALL: [Self; 10] = [
        Self::Interactive,
        Self::Channel,
        Self::ManagedWorker,
        Self::TaskWorker,
        Self::Scheduler,
        Self::Automation,
        Self::BackgroundWorker,
        Self::Planner,
        Self::Evaluation,
        Self::SkillEvaluation,
    ];

    /// The wire name (also the serde representation).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Interactive => "interactive",
            Self::Channel => "channel",
            Self::ManagedWorker => "managed_worker",
            Self::TaskWorker => "task_worker",
            Self::Scheduler => "scheduler",
            Self::Automation => "automation",
            Self::BackgroundWorker => "background_worker",
            Self::Planner => "planner",
            Self::Evaluation => "evaluation",
            Self::SkillEvaluation => "skill_evaluation",
        }
    }

    /// The tool-invocation origin this profile runs under.
    #[must_use]
    pub fn origin(self) -> Origin {
        match self {
            Self::Interactive | Self::Planner => Origin::LoopRun,
            Self::Channel => Origin::Product,
            Self::ManagedWorker
            | Self::TaskWorker
            | Self::Scheduler
            | Self::Automation
            | Self::BackgroundWorker
            | Self::Evaluation
            | Self::SkillEvaluation => Origin::Automation,
        }
    }

    /// Whether a turn under this profile must carry an owner.
    #[must_use]
    pub fn requires_owner(self) -> bool {
        matches!(
            self,
            Self::Channel
                | Self::ManagedWorker
                | Self::TaskWorker
                | Self::Scheduler
                | Self::Automation
                | Self::BackgroundWorker
        )
    }

    /// Whether a turn under this profile may delegate to subagents.
    #[must_use]
    pub fn allows_delegation(self) -> bool {
        matches!(
            self,
            Self::Interactive | Self::ManagedWorker | Self::Planner
        )
    }

    /// Reject an envelope whose profile requires an owner but has none.
    ///
    /// # Errors
    /// Returns `Invalid` naming the profile when the owner is missing or
    /// blank.
    pub fn validate_owner(self, owner_id: Option<&str>) -> Result<()> {
        if self.requires_owner() && owner_id.is_none_or(|owner| owner.trim().is_empty()) {
            return Err(PhoenixError::Invalid(format!(
                "profile {} requires an owner",
                self.as_str()
            )));
        }
        Ok(())
    }
}

impl AgentRunner {
    /// Apply a turn request's profile, owner, bot and model exactly once.
    ///
    /// `with_memory_owner` replaces the owner scope instead of nesting it, so
    /// the envelope must be applied once, at the outermost turn boundary.
    ///
    /// # Errors
    /// - `Invalid` when the profile requires an owner and none is given, or
    ///   when the requested model is unknown.
    /// - `Config` when a bot is requested and no bot repository is mounted.
    /// - `NotFound` when the bot reference resolves to no bot.
    /// - `PermissionDenied` when the bot is inactive, paused or archived, or
    ///   the bot fleet kill switch is active.
    /// - `Unavailable` when the requested model's provider is disabled.
    pub async fn apply_turn_envelope(&self, request: &AgentTurnRequest) -> Result<Self> {
        request
            .profile
            .validate_owner(request.owner_id.as_deref())?;
        let mut runner = self.clone().with_origin(request.profile.origin());
        if let Some(owner_id) = request.owner_id.as_deref() {
            runner = runner.with_memory_owner(owner_id);
        }
        if let Some(reference) = request.bot.as_deref() {
            let bot = runner.resolve_envelope_bot(reference).await?;
            runner = runner.specialize_for_bot(&bot)?;
        }
        if let Some(model) = request.model.as_deref() {
            runner = runner.with_model_override(model)?;
        }
        if !request.profile.allows_delegation() {
            runner = runner.with_autonomous(Some(false));
        }
        Ok(runner)
    }

    async fn resolve_envelope_bot(&self, reference: &str) -> Result<BotRow> {
        let reference = reference.trim();
        if reference.is_empty() || reference.len() > 256 {
            return Err(PhoenixError::Invalid("invalid bot reference".into()));
        }
        let bots = self.bot_repository.clone().ok_or_else(|| {
            PhoenixError::Config("bot specialization requires a bot repository".into())
        })?;
        if bots.get_kill_switch().await?.active {
            return Err(PhoenixError::PermissionDenied(
                "the bot fleet kill switch is active".into(),
            ));
        }
        match bots.get_bot(reference).await? {
            Some(bot) => Ok(bot),
            None => bots
                .get_bot_by_name(reference)
                .await?
                .ok_or_else(|| PhoenixError::NotFound {
                    entity: "bot",
                    id: reference.into(),
                }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_profile_has_its_origin() {
        assert_eq!(RunnerProfile::ALL.len(), 10);
        let expected = [
            (RunnerProfile::Interactive, Origin::LoopRun),
            (RunnerProfile::Channel, Origin::Product),
            (RunnerProfile::ManagedWorker, Origin::Automation),
            (RunnerProfile::TaskWorker, Origin::Automation),
            (RunnerProfile::Scheduler, Origin::Automation),
            (RunnerProfile::Automation, Origin::Automation),
            (RunnerProfile::BackgroundWorker, Origin::Automation),
            (RunnerProfile::Planner, Origin::LoopRun),
            (RunnerProfile::Evaluation, Origin::Automation),
            (RunnerProfile::SkillEvaluation, Origin::Automation),
        ];
        for (profile, origin) in expected {
            assert_eq!(profile.origin(), origin, "{profile:?}");
        }
        // The invariant that matters now: no background profile stays a loop run.
        for profile in RunnerProfile::ALL {
            if profile.requires_owner()
                || matches!(
                    profile,
                    RunnerProfile::Evaluation | RunnerProfile::SkillEvaluation
                )
            {
                assert_ne!(profile.origin(), Origin::LoopRun, "{profile:?}");
            }
        }
    }

    #[test]
    fn a_profile_that_requires_an_owner_refuses_without_one() {
        for profile in RunnerProfile::ALL {
            assert!(profile.validate_owner(Some("owner-a")).is_ok());
            if profile.requires_owner() {
                let error = profile.validate_owner(None).unwrap_err();
                assert!(
                    matches!(&error, PhoenixError::Invalid(message) if message.contains(profile.as_str())),
                    "{profile:?}: {error:?}"
                );
                assert!(profile.validate_owner(Some("  ")).is_err());
            } else {
                assert!(profile.validate_owner(None).is_ok(), "{profile:?}");
            }
        }
    }

    #[test]
    fn evaluation_profiles_disable_delegation() {
        assert!(!RunnerProfile::Evaluation.allows_delegation());
        assert!(!RunnerProfile::SkillEvaluation.allows_delegation());
        assert!(RunnerProfile::Interactive.allows_delegation());
        assert!(RunnerProfile::ManagedWorker.allows_delegation());
        assert!(RunnerProfile::Planner.allows_delegation());
        for profile in [
            RunnerProfile::Channel,
            RunnerProfile::TaskWorker,
            RunnerProfile::Scheduler,
            RunnerProfile::Automation,
            RunnerProfile::BackgroundWorker,
        ] {
            assert!(!profile.allows_delegation(), "{profile:?}");
        }
    }

    #[test]
    fn the_profile_wire_names_round_trip() {
        for profile in RunnerProfile::ALL {
            let encoded = serde_json::to_string(&profile).unwrap();
            assert_eq!(encoded, format!("\"{}\"", profile.as_str()));
            let decoded: RunnerProfile = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, profile);
        }
    }
}

#[cfg(test)]
mod store_tests {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    };

    use async_trait::async_trait;
    use phoenix_config::{Config, ModelConfig, ProviderConfig};
    use phoenix_core::{
        Capabilities, CapabilityState, FinishReason, ProviderKind, ThreadId, ToolCall, ToolSpec,
        Usage,
    };
    use phoenix_models::{
        ChatChunk, ChatProvider, ChatRequest, ChatResponse, ChatStream, ModelRegistry, ModelRouter,
        UpstreamModel,
    };
    use phoenix_storage_surrealdb::{BotSpec, SurrealRepositories, LOCAL_OWNER_SCOPE};
    use phoenix_tools::{ToolInvocation, ToolInvocationGuard};
    use tokio::sync::Notify;
    use tokio_util::sync::CancellationToken;

    use super::*;

    struct EnvelopeProvider {
        calls: AtomicUsize,
        tool: Option<String>,
        entered: Option<Arc<Notify>>,
        release: Option<Arc<Notify>>,
    }

    #[async_trait]
    impl ChatProvider for EnvelopeProvider {
        fn id(&self) -> &str {
            "envelope-test"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        async fn complete(&self, request: &ChatRequest) -> Result<ChatResponse> {
            let step = self.calls.fetch_add(1, Ordering::SeqCst);
            let tool_calls = match (&self.tool, step % 2) {
                (Some(tool), 0) => vec![ToolCall {
                    id: "envelope-call".into(),
                    name: tool.clone(),
                    arguments: serde_json::json!({"path": "proof.txt"}),
                }],
                _ => Vec::new(),
            };
            Ok(ChatResponse {
                content: if tool_calls.is_empty() {
                    "done".into()
                } else {
                    String::new()
                },
                tool_calls,
                reasoning_content: None,
                finish_reason: FinishReason::Stop,
                usage: Some(Usage::default()),
                model: request.model.clone(),
                latency_ms: 0,
                raw_finish: None,
            })
        }
        async fn stream(&self, _request: ChatRequest) -> Result<ChatStream> {
            let entered = self.entered.clone();
            let release = self.release.clone();
            Ok(Box::pin(async_stream::stream! {
                if let (Some(entered), Some(release)) = (entered, release) {
                    entered.notify_one();
                    release.notified().await;
                }
                yield Ok(ChatChunk {
                    delta_text: "done".into(),
                    finish_reason: Some(FinishReason::Stop),
                    ..Default::default()
                });
            }))
        }
        async fn list_models(&self) -> Result<Vec<UpstreamModel>> {
            Ok(Vec::new())
        }
        async fn embeddings(&self, _model: &str, _texts: &[String]) -> Result<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }
    }

    #[derive(Default)]
    struct RecordingGuard {
        origins: Mutex<Vec<Origin>>,
    }

    impl ToolInvocationGuard for RecordingGuard {
        fn check(
            &self,
            invocation: &ToolInvocation,
            _spec: &ToolSpec,
        ) -> std::result::Result<(), String> {
            self.origins
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(invocation.origin);
            Ok(())
        }
    }

    fn provider(tool: Option<&str>) -> Arc<EnvelopeProvider> {
        Arc::new(EnvelopeProvider {
            calls: AtomicUsize::new(0),
            tool: tool.map(str::to_string),
            entered: None,
            release: None,
        })
    }

    async fn fixture(
        root: &std::path::Path,
        provider: Arc<EnvelopeProvider>,
        guard: Option<Arc<RecordingGuard>>,
    ) -> (AgentRunner, SurrealRepositories) {
        let repositories = SurrealRepositories::open_isolated(LOCAL_OWNER_SCOPE)
            .await
            .unwrap();
        let mut config = Config {
            default_model: Some("envelope-model".into()),
            ..Default::default()
        };
        config.agent.max_steps = 4;
        config.learning.background_review_enabled = false;
        config.learning.scorecards_enabled = false;
        config.memory.record_episodes = false;
        config.memory.cognition.enabled = false;
        config.providers.push(ProviderConfig {
            id: "envelope-test".into(),
            kind: ProviderKind::OpenAiCompatible,
            enabled: true,
            ..Default::default()
        });
        config.models.push(ModelConfig {
            id: "envelope-model".into(),
            provider: "envelope-test".into(),
            model: "upstream-envelope".into(),
            tags: vec!["cost:free".into()],
            capabilities: Some(Capabilities {
                tool_calling: CapabilityState::Supported,
                streaming: CapabilityState::Supported,
                ..Default::default()
            }),
            ..Default::default()
        });
        let registry = ModelRegistry::build(&config.models, &config.providers);
        let models = ModelRouter::new(vec![provider], registry, None, None);
        let mut tools = phoenix_tools::ToolRegistry::new(&[root.to_path_buf()], true, &[]).unwrap();
        if let Some(guard) = guard {
            tools = tools.with_invocation_guard(guard);
        }
        let runner = AgentRunner::new(
            repositories.store_for_owner(LOCAL_OWNER_SCOPE),
            config,
            models,
            tools,
        )
        .with_conversation_repository(repositories.conversations.clone())
        .with_run_repository(repositories.runs.clone())
        .with_bot_repository(repositories.bots.clone());
        (runner, repositories)
    }

    #[tokio::test]
    async fn the_envelope_owner_owns_the_run_row() {
        let dir = tempfile::tempdir().unwrap();
        let (runner, repositories) = fixture(dir.path(), provider(None), None).await;
        let owner = "envelope-owner-a";
        let request = AgentTurnRequest {
            thread_id: ThreadId::new(),
            content: "hello".into(),
            owner_id: Some(owner.into()),
            ..Default::default()
        };
        let scoped = runner.apply_turn_envelope(&request).await.unwrap();
        let thread = request.thread_id;
        scoped
            .conversations()
            .create_thread(thread, Some("owned"), None)
            .await
            .unwrap();
        scoped
            .execute_turn_cancellable(thread, "hello", Vec::new(), CancellationToken::new())
            .await
            .unwrap();
        let owned = repositories
            .store_for_owner(owner)
            .list_runs_for_thread(thread, 10)
            .await
            .unwrap();
        assert_eq!(owned.len(), 1, "the owner's repository sees the run");
        let other = repositories
            .store_for_owner("envelope-owner-b")
            .list_runs_for_thread(thread, 10)
            .await;
        assert!(
            matches!(
                other,
                Err(PhoenixError::NotFound {
                    entity: "thread",
                    ..
                })
            ),
            "another owner must not see the run: {other:?}"
        );
        let run_id = owned[0].id.parse().unwrap();
        assert!(repositories
            .store_for_owner("envelope-owner-b")
            .get_run(run_id)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn an_envelope_model_is_recorded_on_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let (runner, repositories) = fixture(dir.path(), provider(None), None).await;
        let thread = ThreadId::new();
        runner
            .conversations()
            .create_thread(thread, Some("model"), None)
            .await
            .unwrap();
        let request = AgentTurnRequest {
            thread_id: thread,
            content: "hello".into(),
            model: Some("envelope-model".into()),
            ..Default::default()
        };
        let scoped = runner.apply_turn_envelope(&request).await.unwrap();
        scoped
            .execute_turn_cancellable(thread, "hello", Vec::new(), CancellationToken::new())
            .await
            .unwrap();
        let runs = repositories
            .runs
            .list_runs_for_thread(thread, 10)
            .await
            .unwrap();
        assert_eq!(runs[0].model.as_deref(), Some("envelope-model"));
    }

    #[tokio::test]
    async fn an_inactive_bot_is_refused_with_permission_denied() {
        let dir = tempfile::tempdir().unwrap();
        let (runner, repositories) = fixture(dir.path(), provider(None), None).await;
        let bot = repositories
            .bots
            .create_bot(BotSpec {
                name: "envelope-bot",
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
        let active = runner
            .apply_turn_envelope(&AgentTurnRequest {
                bot: Some(bot.id.clone()),
                ..Default::default()
            })
            .await
            .unwrap();
        let expected: phoenix_core::AgentId = bot.id.parse().unwrap();
        assert_eq!(active.identity().unwrap().agent_id, expected);

        let unknown = runner
            .apply_turn_envelope(&AgentTurnRequest {
                bot: Some("no-such-bot".into()),
                ..Default::default()
            })
            .await;
        assert!(matches!(
            unknown,
            Err(PhoenixError::NotFound { entity: "bot", .. })
        ));

        let mut bare = runner.clone();
        bare.bot_repository = None;
        let missing_repository = bare
            .apply_turn_envelope(&AgentTurnRequest {
                bot: Some(bot.id.clone()),
                ..Default::default()
            })
            .await;
        assert!(matches!(missing_repository, Err(PhoenixError::Config(_))));

        repositories
            .bots
            .pause_bot(&bot.id, "operator pause", "operator")
            .await
            .unwrap();
        let paused = runner
            .apply_turn_envelope(&AgentTurnRequest {
                bot: Some(bot.id.clone()),
                ..Default::default()
            })
            .await;
        assert!(
            matches!(&paused, Err(PhoenixError::PermissionDenied(message)) if message.contains("not active")),
            "unexpected bot refusal: {:?}",
            paused.as_ref().err()
        );

        repositories
            .bots
            .set_kill_switch(true, Some("drill"), "operator")
            .await
            .unwrap();
        let stopped = runner
            .apply_turn_envelope(&AgentTurnRequest {
                bot: Some(bot.id.clone()),
                ..Default::default()
            })
            .await;
        assert!(
            matches!(&stopped, Err(PhoenixError::PermissionDenied(message)) if message.contains("kill switch")),
            "unexpected bot refusal: {:?}",
            stopped.as_ref().err()
        );
    }

    #[tokio::test]
    async fn a_profile_origin_reaches_the_tool_invocation() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("proof.txt"), "proof").unwrap();
        let guard = Arc::new(RecordingGuard::default());
        let (runner, _repositories) =
            fixture(dir.path(), provider(Some("fs_read")), Some(guard.clone())).await;
        let thread = ThreadId::new();
        runner
            .conversations()
            .create_thread(thread, Some("origin"), None)
            .await
            .unwrap();
        let automation = runner
            .apply_turn_envelope(&AgentTurnRequest {
                thread_id: thread,
                content: "read proof.txt".into(),
                profile: RunnerProfile::Automation,
                owner_id: Some(LOCAL_OWNER_SCOPE.into()),
                ..Default::default()
            })
            .await
            .unwrap();
        automation
            .execute_turn_cancellable(
                thread,
                "read proof.txt",
                Vec::new(),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        let after_automation = guard
            .origins
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        assert!(
            !after_automation.is_empty(),
            "the automation turn never invoked the tool"
        );
        assert!(
            after_automation
                .iter()
                .all(|origin| *origin == Origin::Automation),
            "{after_automation:?}"
        );

        let interactive = runner
            .apply_turn_envelope(&AgentTurnRequest {
                thread_id: thread,
                content: "read proof.txt".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        interactive
            .execute_turn_cancellable(
                thread,
                "read proof.txt",
                Vec::new(),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        let all = guard
            .origins
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        assert!(
            all.len() > after_automation.len(),
            "the interactive turn never invoked the tool"
        );
        assert!(
            all.iter()
                .skip(after_automation.len())
                .all(|origin| *origin == Origin::LoopRun),
            "{all:?}"
        );
    }
}
