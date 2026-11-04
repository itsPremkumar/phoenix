//! Structured execution events.
//!
//! Events are the audit spine of Phoenix: every state change, model request, tool invocation,
//! approval and recovery action is appended to `run_events`. Payloads are produced by callers
//! and MUST already be redacted — the observability crate provides the redaction helpers and
//! the storage layer stores what it is given.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::{AgentId, EventId, GoalId, RunId, TaskId, ThreadId};

/// Severity used for filtering and alerting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Debug,
    Info,
    Warn,
    Error,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Debug => "debug",
            Severity::Info => "info",
            Severity::Warn => "warn",
            Severity::Error => "error",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "debug" => Severity::Debug,
            "info" => Severity::Info,
            "warn" => Severity::Warn,
            "error" => Severity::Error,
            _ => return None,
        })
    }
}

/// The kind of thing that happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    RunCreated,
    RunStateChanged,
    RunResumed,
    PlanCreated,
    PlanRevised,
    StepStarted,
    ModelRequest,
    ModelResponse,
    ModelRetry,
    ModelFallback,
    ToolCallRequested,
    ToolCallCompleted,
    ToolCallDenied,
    ToolCallFailed,
    /// Live progress of a tool that is still running — the MCP
    /// `notifications/progress` relay, throttled.
    ToolProgress,
    TurnDiff,
    ApprovalRequested,
    ApprovalDecided,
    VerificationStarted,
    VerificationPassed,
    VerificationFailed,
    MemoryWritten,
    MemoryRetrieved,
    MemoryConsolidated,
    GoalCreated,
    GoalStateChanged,
    TaskCreated,
    TaskStateChanged,
    AgentSpawned,
    AgentFinished,
    AgentProgress,
    ArtifactCreated,
    CheckpointSaved,
    RecoveryStarted,
    RecoverySucceeded,
    RecoveryFailed,
    SidecarStarted,
    SidecarStopped,
    McpConnected,
    McpToolDiscovered,
    BudgetWarning,
    Cancelled,
    /// A self-heal action was taken: a phantom tool call was corrected, a repetition was
    /// broken, a provider rotation was continued.
    SelfHeal,
    /// A scheduled job fired.
    CronFired,
    /// A message arrived on or was delivered to a messaging channel.
    ChannelMessage,
    /// A decision was served from the decision cache.
    DecisionCached,
    /// A change to a workspace directive file was proposed.
    BrainProposal,
    Error,
    Log,
}

impl EventKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            EventKind::RunCreated => "run.created",
            EventKind::RunStateChanged => "run.state_changed",
            EventKind::RunResumed => "run.resumed",
            EventKind::PlanCreated => "plan.created",
            EventKind::PlanRevised => "plan.revised",
            EventKind::StepStarted => "step.started",
            EventKind::ModelRequest => "model.request",
            EventKind::ModelResponse => "model.response",
            EventKind::ModelRetry => "model.retry",
            EventKind::ModelFallback => "model.fallback",
            EventKind::ToolCallRequested => "tool.requested",
            EventKind::ToolCallCompleted => "tool.completed",
            EventKind::ToolCallDenied => "tool.denied",
            EventKind::ToolCallFailed => "tool.failed",
            EventKind::ToolProgress => "tool.progress",
            EventKind::TurnDiff => "turn.diff",
            EventKind::ApprovalRequested => "approval.requested",
            EventKind::ApprovalDecided => "approval.decided",
            EventKind::VerificationStarted => "verification.started",
            EventKind::VerificationPassed => "verification.passed",
            EventKind::VerificationFailed => "verification.failed",
            EventKind::MemoryWritten => "memory.written",
            EventKind::MemoryRetrieved => "memory.retrieved",
            EventKind::MemoryConsolidated => "memory.consolidated",
            EventKind::GoalCreated => "goal.created",
            EventKind::GoalStateChanged => "goal.state_changed",
            EventKind::TaskCreated => "task.created",
            EventKind::TaskStateChanged => "task.state_changed",
            EventKind::AgentSpawned => "agent.spawned",
            EventKind::AgentFinished => "agent.finished",
            EventKind::AgentProgress => "agent.progress",
            EventKind::ArtifactCreated => "artifact.created",
            EventKind::CheckpointSaved => "checkpoint.saved",
            EventKind::RecoveryStarted => "recovery.started",
            EventKind::RecoverySucceeded => "recovery.succeeded",
            EventKind::RecoveryFailed => "recovery.failed",
            EventKind::SidecarStarted => "sidecar.started",
            EventKind::SidecarStopped => "sidecar.stopped",
            EventKind::McpConnected => "mcp.connected",
            EventKind::McpToolDiscovered => "mcp.tool_discovered",
            EventKind::BudgetWarning => "budget.warning",
            EventKind::Cancelled => "run.cancelled",
            EventKind::SelfHeal => "self_heal",
            EventKind::CronFired => "cron.fired",
            EventKind::ChannelMessage => "channel.message",
            EventKind::DecisionCached => "decision.cached",
            EventKind::BrainProposal => "brain.proposal",
            EventKind::Error => "error",
            EventKind::Log => "log",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "run.created" => EventKind::RunCreated,
            "run.state_changed" => EventKind::RunStateChanged,
            "run.resumed" => EventKind::RunResumed,
            "plan.created" => EventKind::PlanCreated,
            "plan.revised" => EventKind::PlanRevised,
            "step.started" => EventKind::StepStarted,
            "model.request" => EventKind::ModelRequest,
            "model.response" => EventKind::ModelResponse,
            "model.retry" => EventKind::ModelRetry,
            "model.fallback" => EventKind::ModelFallback,
            "tool.requested" => EventKind::ToolCallRequested,
            "tool.completed" => EventKind::ToolCallCompleted,
            "tool.denied" => EventKind::ToolCallDenied,
            "tool.failed" => EventKind::ToolCallFailed,
            "tool.progress" => EventKind::ToolProgress,
            "turn.diff" => EventKind::TurnDiff,
            "approval.requested" => EventKind::ApprovalRequested,
            "approval.decided" => EventKind::ApprovalDecided,
            "verification.started" => EventKind::VerificationStarted,
            "verification.passed" => EventKind::VerificationPassed,
            "verification.failed" => EventKind::VerificationFailed,
            "memory.written" => EventKind::MemoryWritten,
            "memory.retrieved" => EventKind::MemoryRetrieved,
            "memory.consolidated" => EventKind::MemoryConsolidated,
            "goal.created" => EventKind::GoalCreated,
            "goal.state_changed" => EventKind::GoalStateChanged,
            "task.created" => EventKind::TaskCreated,
            "task.state_changed" => EventKind::TaskStateChanged,
            "agent.spawned" => EventKind::AgentSpawned,
            "agent.finished" => EventKind::AgentFinished,
            "agent.progress" => EventKind::AgentProgress,
            "artifact.created" => EventKind::ArtifactCreated,
            "checkpoint.saved" => EventKind::CheckpointSaved,
            "recovery.started" => EventKind::RecoveryStarted,
            "recovery.succeeded" => EventKind::RecoverySucceeded,
            "recovery.failed" => EventKind::RecoveryFailed,
            "sidecar.started" => EventKind::SidecarStarted,
            "sidecar.stopped" => EventKind::SidecarStopped,
            "mcp.connected" => EventKind::McpConnected,
            "mcp.tool_discovered" => EventKind::McpToolDiscovered,
            "budget.warning" => EventKind::BudgetWarning,
            "run.cancelled" => EventKind::Cancelled,
            "self_heal" => EventKind::SelfHeal,
            "cron.fired" => EventKind::CronFired,
            "channel.message" => EventKind::ChannelMessage,
            "decision.cached" => EventKind::DecisionCached,
            "brain.proposal" => EventKind::BrainProposal,
            "error" => EventKind::Error,
            "log" => EventKind::Log,
            _ => return None,
        })
    }
}

/// A single event row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhoenixEvent {
    pub id: EventId,
    /// Monotonic per-run sequence number, assigned by the storage layer.
    pub seq: i64,
    pub at: DateTime<Utc>,
    pub kind: EventKind,
    pub severity: Severity,
    pub message: String,
    #[serde(default)]
    pub payload: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<RunId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_id: Option<GoalId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<TaskId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<AgentId>,
}

impl PhoenixEvent {
    pub fn new(kind: EventKind, severity: Severity, message: impl Into<String>) -> Self {
        Self {
            id: EventId::new(),
            seq: 0,
            at: Utc::now(),
            kind,
            severity,
            message: message.into(),
            payload: Value::Null,
            run_id: None,
            thread_id: None,
            goal_id: None,
            task_id: None,
            agent_id: None,
        }
    }

    pub fn info(kind: EventKind, message: impl Into<String>) -> Self {
        Self::new(kind, Severity::Info, message)
    }

    pub fn error(kind: EventKind, message: impl Into<String>) -> Self {
        Self::new(kind, Severity::Error, message)
    }

    pub fn with_payload(mut self, payload: Value) -> Self {
        self.payload = payload;
        self
    }

    pub fn with_run(mut self, run_id: RunId) -> Self {
        self.run_id = Some(run_id);
        self
    }

    pub fn with_thread(mut self, thread_id: ThreadId) -> Self {
        self.thread_id = Some(thread_id);
        self
    }

    pub fn with_task(mut self, task_id: TaskId) -> Self {
        self.task_id = Some(task_id);
        self
    }

    pub fn with_goal(mut self, goal_id: GoalId) -> Self {
        self.goal_id = Some(goal_id);
        self
    }

    pub fn with_agent(mut self, agent_id: AgentId) -> Self {
        self.agent_id = Some(agent_id);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_kind_strings_round_trip() {
        for kind in [
            EventKind::RunCreated,
            EventKind::ToolCallCompleted,
            EventKind::TurnDiff,
            EventKind::VerificationFailed,
            EventKind::RecoverySucceeded,
        ] {
            assert_eq!(EventKind::parse(kind.as_str()), Some(kind));
        }
    }

    #[test]
    fn unknown_event_kind_is_not_silently_mapped() {
        assert_eq!(EventKind::parse("nonsense"), None);
    }

    #[test]
    fn builders_attach_correlation_ids() {
        let run = RunId::new();
        let thread = ThreadId::new();
        let ev = PhoenixEvent::info(EventKind::RunCreated, "started")
            .with_run(run)
            .with_thread(thread);
        assert_eq!(ev.run_id, Some(run));
        assert_eq!(ev.thread_id, Some(thread));
        assert_eq!(ev.severity, Severity::Info);
    }
}
