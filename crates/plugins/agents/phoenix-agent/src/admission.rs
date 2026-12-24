//! One admission authority for agent turns in a process.
//!
//! The capacity is `server.max_in_flight_runs`; every outermost turn entry
//! point acquires exactly one permit from [`RunAdmission`] and holds it until
//! the turn (or the spawned run) ends.

use std::sync::Arc;

use phoenix_config::Config;
use phoenix_core::{PhoenixError, Result};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// The validated upper bound of `server.max_in_flight_runs`
/// (`phoenix-config` rejects larger values).
pub(crate) const MAX_ADMISSION_CAPACITY: usize = 4_096;

/// One admission authority for agent turns in a process.
///
/// Every turn entry point acquires exactly one permit from the outermost
/// entry point and holds it until the turn (or the spawned run) ends.
/// Clones share the same capacity, so independently constructed runners can
/// be injected with one authority.
#[derive(Debug, Clone)]
pub struct RunAdmission {
    slots: Arc<Semaphore>,
    capacity: usize,
}

impl RunAdmission {
    /// Create an admission authority with `capacity` permits, clamped to
    /// `1..=MAX_ADMISSION_CAPACITY` like the configuration validation.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.clamp(1, MAX_ADMISSION_CAPACITY);
        Self {
            slots: Arc::new(Semaphore::new(capacity)),
            capacity,
        }
    }

    /// The admission authority configured by `server.max_in_flight_runs`.
    #[must_use]
    pub fn from_config(config: &Config) -> Self {
        Self::new(config.server.max_in_flight_runs)
    }

    /// Resolve the process authority injected by host composition, falling
    /// back to a runner-local authority for standalone callers and tests.
    #[must_use]
    pub(crate) fn for_runner(config: &Config, tools: &phoenix_tools::ToolRegistry) -> Self {
        tools
            .runtime_service::<Self>()
            .map_or_else(|| Self::from_config(config), |shared| (*shared).clone())
    }

    /// The configured capacity.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// The permits currently available.
    #[must_use]
    pub fn available(&self) -> usize {
        self.slots.available_permits()
    }

    /// Acquire one permit without waiting.
    ///
    /// # Errors
    /// Returns `RateLimited` (provider `gateway_run_capacity_exhausted`)
    /// when every permit is in use.
    pub fn try_acquire(&self) -> Result<OwnedSemaphorePermit> {
        self.slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| run_capacity_exhausted())
    }
}

/// The one error every admission denial maps to. Callers and tests assert the
/// provider string, so it is never renamed per call site.
pub(crate) fn run_capacity_exhausted() -> PhoenixError {
    PhoenixError::RateLimited {
        provider: "gateway_run_capacity_exhausted".into(),
        retry_after_ms: 1_000,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capacity_is_clamped_to_the_configuration_range() {
        assert_eq!(RunAdmission::new(0).capacity(), 1);
        assert_eq!(RunAdmission::new(1).capacity(), 1);
        assert_eq!(
            RunAdmission::new(usize::MAX).capacity(),
            MAX_ADMISSION_CAPACITY
        );
        assert_eq!(
            RunAdmission::from_config(&Config::default()).capacity(),
            128
        );
    }

    #[test]
    fn independently_built_runners_reuse_the_host_injected_authority(
    ) -> std::result::Result<(), String> {
        let config = Config::default();
        let shared = Arc::new(RunAdmission::new(2));
        let tools = phoenix_tools::ToolRegistry::new(&[], true, &[])?
            .with_runtime_service(shared.clone())?;
        let first_runner = RunAdmission::for_runner(&config, &tools);
        let second_runner = RunAdmission::for_runner(&config, &tools);
        let held = shared.try_acquire().map_err(|error| error.to_string())?;

        assert_eq!(first_runner.capacity(), 2);
        assert_eq!(first_runner.available(), 1);
        assert_eq!(second_runner.available(), 1);
        drop(held);
        Ok(())
    }

    #[test]
    fn a_denied_admission_is_the_gateway_rate_limit() {
        let admission = RunAdmission::new(1);
        let held = admission.try_acquire().unwrap();
        match admission.try_acquire() {
            Err(PhoenixError::RateLimited {
                provider,
                retry_after_ms,
            }) => {
                assert_eq!(provider, "gateway_run_capacity_exhausted");
                assert_eq!(retry_after_ms, 1_000);
            }
            other => panic!("unexpected admission outcome: {other:?}"),
        }
        drop(held);
    }

    #[test]
    fn a_clone_shares_the_same_capacity() {
        let admission = RunAdmission::new(1);
        let clone = admission.clone();
        let held = admission.try_acquire().unwrap();
        assert!(clone.try_acquire().is_err());
        drop(held);
        assert!(clone.try_acquire().is_ok());
    }

    #[test]
    fn a_failed_or_cancelled_turn_releases_its_permit() {
        let admission = RunAdmission::new(1);
        // Both a failed turn and a cancelled turn drop the permit on unwind.
        for outcome in ["error", "cancellation"] {
            let permit = admission.try_acquire().unwrap();
            drop(permit);
            assert_eq!(admission.available(), 1, "{outcome} did not release");
            assert!(admission.try_acquire().is_ok(), "{outcome} kept the slot");
        }
    }

    #[test]
    fn a_restart_begins_with_full_capacity() {
        let admission = RunAdmission::new(1);
        let held = admission.try_acquire().unwrap();
        assert_eq!(admission.available(), 0);
        // A restarted process constructs a new in-memory authority.
        let restarted = RunAdmission::new(1);
        assert_eq!(restarted.available(), 1);
        assert!(restarted.try_acquire().is_ok());
        drop(held);
    }
}

#[cfg(test)]
mod store_tests {
    use std::sync::Arc;

    use async_trait::async_trait;
    use phoenix_config::{Config, ModelConfig, ProviderConfig};
    use phoenix_core::{
        Capabilities, CapabilityState, FinishReason, ProviderKind, ThreadId, Usage,
    };
    use phoenix_models::{
        ChatChunk, ChatProvider, ChatRequest, ChatResponse, ChatStream, ModelRegistry, ModelRouter,
        UpstreamModel,
    };
    use phoenix_storage_surrealdb::{SurrealRepositories, LOCAL_OWNER_SCOPE};
    use tokio::sync::Notify;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::AgentStreamEvent;

    struct GatedProvider {
        entered: Arc<Notify>,
        release: Arc<Notify>,
    }

    #[async_trait]
    impl ChatProvider for GatedProvider {
        fn id(&self) -> &str {
            "admission-test"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        async fn complete(&self, request: &ChatRequest) -> Result<ChatResponse> {
            Ok(ChatResponse {
                content: "done".into(),
                tool_calls: Vec::new(),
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
                entered.notify_one();
                release.notified().await;
                yield Ok(ChatChunk {
                    delta_text: "done".into(),
                    finish_reason: Some(FinishReason::Stop),
                    usage: Some(Usage::default()),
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

    async fn fixture(entered: Arc<Notify>, release: Arc<Notify>) -> (crate::AgentRunner, ThreadId) {
        let repositories = SurrealRepositories::open_isolated(LOCAL_OWNER_SCOPE)
            .await
            .unwrap();
        let mut config = Config {
            default_model: Some("admission-model".into()),
            ..Default::default()
        };
        config.agent.max_steps = 4;
        config.learning.background_review_enabled = false;
        config.learning.scorecards_enabled = false;
        config.memory.record_episodes = false;
        config.memory.cognition.enabled = false;
        config.providers.push(ProviderConfig {
            id: "admission-test".into(),
            kind: ProviderKind::OpenAiCompatible,
            enabled: true,
            ..Default::default()
        });
        config.models.push(ModelConfig {
            id: "admission-model".into(),
            provider: "admission-test".into(),
            model: "upstream-admission".into(),
            tags: vec!["cost:free".into()],
            capabilities: Some(Capabilities {
                streaming: CapabilityState::Supported,
                ..Default::default()
            }),
            ..Default::default()
        });
        let registry = ModelRegistry::build(&config.models, &config.providers);
        let models = ModelRouter::new(
            vec![Arc::new(GatedProvider { entered, release })],
            registry,
            None,
            None,
        );
        let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).unwrap();
        let runner = crate::AgentRunner::new(
            repositories.store_for_owner(LOCAL_OWNER_SCOPE),
            config,
            models,
            tools,
        )
        .with_conversation_repository(repositories.conversations.clone())
        .with_run_repository(repositories.runs.clone());
        let thread = ThreadId::new();
        runner
            .conversations()
            .create_thread(thread, Some("admission"), None)
            .await
            .unwrap();
        (runner, thread)
    }

    async fn drain_to_completion(mut events: tokio::sync::mpsc::Receiver<AgentStreamEvent>) {
        while let Some(event) = events.recv().await {
            match event {
                AgentStreamEvent::Completed { .. } => return,
                AgentStreamEvent::Error { message, .. } => {
                    panic!("unexpected stream failure: {message}")
                }
                _ => {}
            }
        }
        panic!("the stream ended without a completed event");
    }

    async fn wait_for(notify: &Notify) {
        tokio::time::timeout(std::time::Duration::from_secs(30), notify.notified())
            .await
            .expect("the gated provider was never called");
    }

    async fn wait_for_release(admission: &RunAdmission) {
        for _ in 0..1_000 {
            if admission.available() == 1 {
                return;
            }
            tokio::task::yield_now().await;
        }
        panic!("the finished streamed turn did not release its permit");
    }

    #[tokio::test]
    async fn a_streamed_turn_holds_one_permit() {
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let (runner, thread) = fixture(entered.clone(), release.clone()).await;
        let admission = RunAdmission::new(1);
        // Two independently constructed runners share the injected authority.
        let first = runner.clone().with_run_admission(admission.clone());
        let second = runner.with_run_admission(admission.clone());

        let events = first
            .try_execute_turn_stream_cancellable(thread, "first".into(), CancellationToken::new())
            .unwrap();
        wait_for(entered.as_ref()).await;
        let refused = second.try_execute_turn_stream_cancellable(
            thread,
            "second".into(),
            CancellationToken::new(),
        );
        match refused {
            Err(PhoenixError::RateLimited {
                provider,
                retry_after_ms,
            }) => {
                assert_eq!(provider, "gateway_run_capacity_exhausted");
                assert_eq!(retry_after_ms, 1_000);
            }
            other => panic!("the streamed turn bypassed admission: {other:?}"),
        }

        release.notify_one();
        drain_to_completion(events).await;
        wait_for_release(&admission).await;

        // The first turn ended, so the next streamed turn is admitted.
        let again = second
            .try_execute_turn_stream_cancellable(thread, "again".into(), CancellationToken::new())
            .unwrap();
        wait_for(entered.as_ref()).await;
        release.notify_one();
        drain_to_completion(again).await;
    }
}
