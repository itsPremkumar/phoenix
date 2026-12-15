use crate::AuditReadRepository;
use phoenix_core::{AuditActor, AuditEvent, AuditKind, AuditOutcome, Result};
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_surreal_engine::SurrealError;
use std::sync::Arc;

// S-13: SurrealDB transaction conflicts under burst load are transient. Three
// attempts with 10/50/250 ms backoff bound the wait while giving a contending
// writer time to commit. Non-conflict errors are never retried.
const AUDIT_CONFLICT_RETRY_MS: [u64; 3] = [10, 50, 250];

fn is_retryable_conflict(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    [
        "write conflict",
        "transaction conflict",
        "can be retried",
        "concurrent transaction",
        "too many concurrent",
        "version_conflict",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

#[derive(Clone)]
pub struct AuditRecorder {
    repository: Arc<dyn AuditReadRepository>,
    owner_id: String,
}

impl AuditRecorder {
    pub fn new(store: crate::Store) -> Self {
        Self::with_repository(store.repositories().audit.clone(), store.owner_id())
    }

    pub const PLUGIN_ID: &'static str = "phoenix.observability.audit";
    pub const SERVICE: &'static str = "phoenix.audit.recorder";
    pub fn with_repository(
        repository: Arc<dyn AuditReadRepository>,
        owner_id: impl Into<String>,
    ) -> Self {
        Self {
            repository,
            owner_id: owner_id.into(),
        }
    }
    pub fn scoped_to(&self, owner_id: &str) -> Self {
        Self {
            repository: self.repository.clone(),
            owner_id: owner_id.to_string(),
        }
    }
    /// A zero `source_sequence` means "allocate from the durable counter".
    /// The recorder deliberately keeps no process-local counter: after a
    /// restart an atomic would replay `(source_id, seq)` keys that the UNIQUE
    /// index silently drops. The repository allocates the next value in the
    /// same transaction as the row (S-06).
    ///
    /// S-13: retry only retryable write conflicts, at most three attempts with
    /// 10/50/250 ms backoff. Every other error (and a conflict that survives
    /// the third attempt) is returned to the caller instead of being swallowed.
    pub async fn record_or_fail(&self, event: AuditEvent) -> Result<i64> {
        // The last array entry would only delay a fourth attempt, which the
        // three-attempt bound never makes; keep the attempt count unchanged.
        let mut delays = AUDIT_CONFLICT_RETRY_MS
            .iter()
            .copied()
            .take(AUDIT_CONFLICT_RETRY_MS.len() - 1);
        loop {
            match self.repository.append(&self.owner_id, &event).await {
                Ok(seq) => return Ok(seq),
                Err(error) if is_retryable_conflict(&error.to_string()) => {
                    let Some(delay_ms) = delays.next() else {
                        return Err(SurrealError::Transaction(
                            "retry budget exhausted for audit event append".into(),
                        )
                        .into());
                    };
                    tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// Kept for callers that used the checked API; now bounded-retry aware.
    pub async fn record_checked(&self, event: AuditEvent) -> Result<i64> {
        self.record_or_fail(event).await
    }

    /// Log and propagate. Callers that can act on a failed audit write must
    /// use this result (or `record_or_fail`) rather than discarding it.
    pub async fn record(&self, event: AuditEvent) -> Result<i64> {
        let kind = event.kind.as_str().to_string();
        let source_id = event.source_id.clone();
        let source_sequence = event.source_sequence;
        let result = self.record_or_fail(event).await;
        if let Err(error) = &result {
            tracing::warn!(
                %kind,
                %source_id,
                source_sequence,
                %error,
                "audit event could not be persisted"
            );
        }
        result
    }
    pub async fn run_started(&self, run_id: &str, agent_id: Option<String>) -> Result<i64> {
        let mut event = AuditEvent::new(
            AuditKind::AgentRun,
            AuditOutcome::Started,
            "agent.run.started",
            format!("run:{run_id}"),
            0,
        )
        .with_run(run_id)
        .with_actor(AuditActor::Agent, agent_id.as_deref().unwrap_or("phoenix"))
        .with_summary("the run started");
        if let Some(agent_id) = agent_id.as_deref() {
            event = event.with_agent(agent_id);
        }
        self.record(event).await
    }
    pub async fn run_finished(
        &self,
        run_id: &str,
        outcome: AuditOutcome,
        agent_id: Option<String>,
        summary: impl Into<String>,
    ) -> Result<i64> {
        let event = AuditEvent::new(
            AuditKind::AgentRun,
            outcome,
            "agent.run.finished",
            format!("run:{run_id}"),
            0,
        )
        .with_run(run_id)
        .with_actor(AuditActor::Agent, agent_id.as_deref().unwrap_or("phoenix"))
        .with_summary(summary);
        self.record(event).await
    }
    pub async fn tool_started(
        &self,
        run_id: &str,
        tool_name: &str,
        tool_call_id: &str,
        agent_id: Option<String>,
    ) -> Result<i64> {
        let event = AuditEvent::new(
            AuditKind::ToolAction,
            AuditOutcome::Started,
            "tool.action.started",
            format!("tool:{tool_call_id}"),
            0,
        )
        .with_run(run_id)
        .with_actor(AuditActor::Agent, agent_id.as_deref().unwrap_or("phoenix"))
        .with_summary(format!("the tool {tool_name} started"));
        let mut event = event;
        event.tool_name = Some(tool_name.to_string());
        event.tool_call_id = Some(tool_call_id.to_string());
        self.record(event).await
    }
    pub async fn tool_finished(
        &self,
        run_id: &str,
        tool_name: &str,
        tool_call_id: &str,
        outcome: AuditOutcome,
        agent_id: Option<String>,
    ) -> Result<i64> {
        let mut event = AuditEvent::new(
            AuditKind::ToolAction,
            outcome,
            "tool.action.finished",
            format!("tool:{tool_call_id}"),
            0,
        )
        .with_run(run_id)
        .with_actor(AuditActor::Agent, agent_id.as_deref().unwrap_or("phoenix"))
        .with_summary(format!("the tool {tool_name} finished"));
        event.tool_name = Some(tool_name.to_string());
        event.tool_call_id = Some(tool_call_id.to_string());
        self.record(event).await
    }
    pub async fn message_inbound(
        &self,
        session_id: &str,
        run_id: Option<&str>,
        channel: &str,
    ) -> Result<i64> {
        let event = AuditEvent::new(
            AuditKind::Message,
            AuditOutcome::Started,
            "message.inbound",
            format!("message:in:{session_id}:{channel}"),
            0,
        )
        .with_session(session_id)
        .with_actor(AuditActor::User, "operator")
        .with_summary(format!("a message arrived on {channel}"));
        let mut event = event;
        if let Some(run_id) = run_id {
            event = event.with_run(run_id);
        }
        self.record(event).await
    }
    pub async fn message_outbound(
        &self,
        session_id: &str,
        run_id: Option<&str>,
        channel: &str,
    ) -> Result<i64> {
        let event = AuditEvent::new(
            AuditKind::Message,
            AuditOutcome::Succeeded,
            "message.outbound",
            format!("message:out:{session_id}:{channel}"),
            0,
        )
        .with_session(session_id)
        .with_actor(AuditActor::Agent, "phoenix")
        .with_summary(format!("a message was sent on {channel}"));
        let mut event = event;
        if let Some(run_id) = run_id {
            event = event.with_run(run_id);
        }
        self.record(event).await
    }
}

pub struct AuditRecorderPlugin {
    manifest: PluginManifest,
    service: Arc<AuditRecorder>,
}

impl AuditRecorderPlugin {
    pub fn new(service: Arc<AuditRecorder>) -> Self {
        let mut manifest = PluginManifest::new(AuditRecorder::PLUGIN_ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("observability", "audit"));
        manifest.capabilities.push("audit.record".into());
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self { manifest, service }
    }

    pub fn service(&self) -> &Arc<AuditRecorder> {
        &self.service
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for AuditRecorderPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(AuditRecorder::SERVICE, self.service.clone())
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use phoenix_core::PhoenixError;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Repository stub: the first `fail_conflicts` appends return `error`,
    /// every later append succeeds with its attempt number as the seq.
    struct FlakyRepository {
        attempts: AtomicUsize,
        fail_conflicts: usize,
        error: String,
    }

    impl FlakyRepository {
        fn new(fail_conflicts: usize, error: &str) -> Self {
            Self {
                attempts: AtomicUsize::new(0),
                fail_conflicts,
                error: error.to_owned(),
            }
        }
    }

    #[async_trait]
    impl AuditReadRepository for FlakyRepository {
        async fn append(&self, _owner_id: &str, _event: &AuditEvent) -> Result<i64> {
            let attempt = self.attempts.fetch_add(1, Ordering::SeqCst) + 1;
            if attempt <= self.fail_conflicts {
                return Err(PhoenixError::Storage(self.error.clone()));
            }
            Ok(attempt as i64)
        }
        async fn list_after(
            &self,
            _after: i64,
            _limit: usize,
            _kind: Option<AuditKind>,
        ) -> Result<Vec<crate::AuditRow>> {
            Ok(Vec::new())
        }
        async fn list_recent(&self, _limit: usize) -> Result<Vec<crate::AuditRow>> {
            Ok(Vec::new())
        }
        async fn latest_cursor(&self) -> Result<i64> {
            Ok(0)
        }
        async fn get(&self, _id: &str) -> Result<Option<crate::AuditRow>> {
            Ok(None)
        }
        async fn list_after_for_owner(
            &self,
            _owner_id: &str,
            _after: i64,
            _limit: usize,
            _kind: Option<AuditKind>,
        ) -> Result<Vec<crate::AuditRow>> {
            Ok(Vec::new())
        }
        async fn list_recent_for_owner(
            &self,
            _owner_id: &str,
            _limit: usize,
        ) -> Result<Vec<crate::AuditRow>> {
            Ok(Vec::new())
        }
        async fn latest_cursor_for_owner(&self, _owner_id: &str) -> Result<i64> {
            Ok(0)
        }
        async fn get_for_owner(
            &self,
            _owner_id: &str,
            _id: &str,
        ) -> Result<Option<crate::AuditRow>> {
            Ok(None)
        }
    }

    fn event() -> AuditEvent {
        AuditEvent::new(
            AuditKind::AgentRun,
            AuditOutcome::Started,
            "audit.retry.test",
            "retry-source",
            0,
        )
    }

    #[tokio::test]
    async fn bounded_retry_recovers_from_transient_conflicts() {
        let repository = Arc::new(FlakyRepository::new(
            2,
            "transaction conflict: can be retried",
        ));
        let recorder = AuditRecorder::with_repository(repository.clone(), "owner-a");
        let seq = recorder
            .record_or_fail(event())
            .await
            .expect("conflicts resolve within three attempts");
        assert_eq!(seq, 3);
        assert_eq!(repository.attempts.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn persistent_conflicts_fail_after_three_attempts_and_are_visible() {
        let repository = Arc::new(FlakyRepository::new(usize::MAX, "write conflict"));
        let recorder = AuditRecorder::with_repository(repository.clone(), "owner-a");
        assert!(recorder.record(event()).await.is_err());
        assert_eq!(repository.attempts.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn non_retryable_errors_are_not_retried_and_are_visible() {
        let repository = Arc::new(FlakyRepository::new(
            usize::MAX,
            "audit event id is already in use",
        ));
        let recorder = AuditRecorder::with_repository(repository.clone(), "owner-a");
        let event = event();
        assert!(recorder.record_checked(event.clone()).await.is_err());
        assert!(recorder.run_started("run-1", None).await.is_err());
        assert_eq!(repository.attempts.load(Ordering::SeqCst), 2);
    }

    /// The bounded audit retry used to end in `unreachable!`: a persistent
    /// conflict exhausted the loop and panicked. The last attempt must return
    /// the typed exhaustion error instead.
    #[tokio::test]
    async fn an_exhausted_retry_returns_an_error_instead_of_panicking() {
        let repository = Arc::new(FlakyRepository::new(usize::MAX, "write conflict"));
        let recorder = AuditRecorder::with_repository(repository.clone(), "owner-a");
        let error = recorder
            .record_or_fail(event())
            .await
            .expect_err("an exhausted retry returns an error");
        assert!(
            error
                .to_string()
                .contains("retry budget exhausted for audit event append"),
            "the terminal is a typed error, not a panic: {error}"
        );
        assert_eq!(repository.attempts.load(Ordering::SeqCst), 3);
    }
}
