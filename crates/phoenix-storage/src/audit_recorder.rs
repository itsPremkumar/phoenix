//! The audit recorder: the runtime's side of the audit contract.
//!
//! The recorder is deliberately thin. It turns the facts the runtime already knows into
//! audit events and appends them to the stream. It never inspects content: the summary is
//! built from names and counts, never from a prompt, an argument or a reply.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use crate::{AuditReadRepository, Store};
use phoenix_core::{AuditActor, AuditEvent, AuditKind, AuditOutcome};

/// Records audit events for one process.
#[derive(Clone)]
pub struct AuditRecorder {
    repository: Arc<dyn AuditReadRepository>,
    /// The owner the events are attributed to.
    owner_id: String,
    /// The sequence counter of this recorder, used for replay deduplication.
    sequence: Arc<AtomicI64>,
}

impl AuditRecorder {
    /// Plugin identity for the host-owned audit stream capability.
    pub const PLUGIN_ID: &'static str = "phoenix.observability.audit";
    /// Runtime-service key used to inject the selected backend into agent runners.
    pub const SERVICE: &'static str = "phoenix.audit.recorder";

    /// Build a recorder over a store.
    pub fn new(store: Store) -> Self {
        Self::with_repository(Arc::new(store), "local")
    }

    /// Build a recorder over a backend-neutral audit repository.
    ///
    /// The repository receives the owner id with every append. A SQLite-backed
    /// repository ignores it; an owner-scoped backend persists and enforces it.
    pub fn with_repository(
        repository: Arc<dyn AuditReadRepository>,
        owner_id: impl Into<String>,
    ) -> Self {
        Self {
            repository,
            owner_id: owner_id.into(),
            sequence: Arc::new(AtomicI64::new(0)),
        }
    }

    /// Rebind this recorder to one authenticated owner while sharing its replay
    /// sequence with the original recorder.
    pub fn scoped_to(&self, owner_id: &str) -> Self {
        Self {
            repository: self.repository.clone(),
            owner_id: owner_id.to_string(),
            sequence: self.sequence.clone(),
        }
    }

    /// The next sequence number.
    fn next_sequence(&self) -> i64 {
        self.sequence.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Record one event.
    ///
    /// The append is best-effort: an audit failure must never break the work it records.
    pub async fn record(&self, mut event: AuditEvent) {
        if event.source_sequence == 0 {
            event.source_sequence = self.next_sequence();
        }
        if let Err(error) = self.repository.append(&self.owner_id, &event).await {
            tracing::warn!(
                kind = event.kind.as_str(),
                action = %event.action,
                source_id = %event.source_id,
                source_sequence = event.source_sequence,
                %error,
                "audit event could not be persisted"
            );
        }
    }

    /// Record the start of an agent run.
    pub async fn run_started(&self, run_id: &str, agent_id: Option<String>) {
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
        self.record(event).await;
    }

    /// Record the end of an agent run.
    pub async fn run_finished(
        &self,
        run_id: &str,
        outcome: AuditOutcome,
        agent_id: Option<String>,
        summary: impl Into<String>,
    ) {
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
        self.record(event).await;
    }

    /// Record the start of a tool action.
    pub async fn tool_started(
        &self,
        run_id: &str,
        tool_name: &str,
        tool_call_id: &str,
        agent_id: Option<String>,
    ) {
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
        self.record(event).await;
    }

    /// Record the end of a tool action.
    pub async fn tool_finished(
        &self,
        run_id: &str,
        tool_name: &str,
        tool_call_id: &str,
        outcome: AuditOutcome,
        agent_id: Option<String>,
    ) {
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
        self.record(event).await;
    }

    /// Record a message that entered the system.
    pub async fn message_inbound(&self, session_id: &str, run_id: Option<&str>, channel: &str) {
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
        self.record(event).await;
    }

    /// Record a message that left the system.
    pub async fn message_outbound(&self, session_id: &str, run_id: Option<&str>, channel: &str) {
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
        self.record(event).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn the_recorder_appends_the_events_the_runtime_produces() {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("audit.db")).unwrap();
        let recorder = AuditRecorder::new(store.clone());
        recorder.run_started("run_1", None).await;
        recorder
            .tool_started("run_1", "fs_read", "call_1", None)
            .await;
        recorder
            .tool_finished("run_1", "fs_read", "call_1", AuditOutcome::Succeeded, None)
            .await;
        recorder
            .run_finished("run_1", AuditOutcome::Succeeded, None, "the run finished")
            .await;

        let events = store.list_audit_events(0, 10, None).await.unwrap();
        assert_eq!(events.len(), 4);
        assert_eq!(events[0].kind, "agent_run");
        assert_eq!(events[0].outcome, "started");
        assert_eq!(events[1].kind, "tool_action");
        assert_eq!(events[1].tool_name.as_deref(), Some("fs_read"));
        assert_eq!(events[3].outcome, "succeeded");
    }

    #[tokio::test]
    async fn an_audit_event_holds_no_content() {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("audit.db")).unwrap();
        let recorder = AuditRecorder::new(store.clone());
        recorder
            .message_inbound("thr_1", Some("run_1"), "web")
            .await;
        let events = store.list_audit_events(0, 10, None).await.unwrap();
        let summary = events[0].summary.clone();
        assert!(!summary.contains("hello"));
        assert!(summary.contains("web"));
    }
}
