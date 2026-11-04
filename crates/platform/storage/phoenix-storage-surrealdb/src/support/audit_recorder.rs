//! Audit event construction and recording through the shared audit repository.

use crate::AuditReadRepository;
use phoenix_core::{AuditActor, AuditEvent, AuditKind, AuditOutcome};
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

#[derive(Clone)]
pub struct AuditRecorder {
    repository: Arc<dyn AuditReadRepository>,
    owner_id: String,
    sequence: Arc<AtomicI64>,
}

impl AuditRecorder {
    /// Use the already-open primary audit repository; no database is opened here.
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
            sequence: Arc::new(AtomicI64::new(0)),
        }
    }
    pub fn scoped_to(&self, owner_id: &str) -> Self {
        Self {
            repository: self.repository.clone(),
            owner_id: owner_id.to_string(),
            sequence: self.sequence.clone(),
        }
    }
    fn next_sequence(&self) -> i64 {
        self.sequence.fetch_add(1, Ordering::Relaxed) + 1
    }
    pub async fn record(&self, mut event: AuditEvent) {
        if event.source_sequence == 0 {
            event.source_sequence = self.next_sequence();
        }
        if let Err(error) = self.repository.append(&self.owner_id, &event).await {
            tracing :: warn ! (kind = event . kind . as_str () , action = % event . action , source_id = % event . source_id , source_sequence = event . source_sequence , % error , "audit event could not be persisted");
        }
    }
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

/// Plugin boundary that exposes the primary-store audit recorder to host services.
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
