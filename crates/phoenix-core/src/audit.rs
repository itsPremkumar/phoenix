//! The durable audit contract.
//!
//! Phoenix already records *run events*: a per-run log of what happened, with rich payloads.
//! The audit stream is a second, deliberately narrower view of the same world:
//!
//! * **Metadata only.** An audit event records *that* something happened and how it ended,
//!   not the content. A prompt, a tool argument or a model reply is not in the audit stream.
//! * **Cross-run and cursor-addressable.** An operator can read "everything since cursor N"
//!   across every run, which is what an incident review needs.
//! * **A stable outcome taxonomy.** `started`, `succeeded`, `failed`, `cancelled`,
//!   `timed_out`, `blocked`, `unknown`. The vocabulary does not change with the code.
//! * **Replay-safe.** Every event carries a source identity and a sequence number, so an
//!   event that is recorded twice is stored once.

use serde::{Deserialize, Serialize};

/// The schema version of the audit contract.
pub const AUDIT_SCHEMA_VERSION: u32 = 1;

/// What kind of thing the event records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditKind {
    /// An agent run.
    AgentRun,
    /// A tool action.
    ToolAction,
    /// A message.
    Message,
}

impl AuditKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            AuditKind::AgentRun => "agent_run",
            AuditKind::ToolAction => "tool_action",
            AuditKind::Message => "message",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "agent_run" => AuditKind::AgentRun,
            "tool_action" => AuditKind::ToolAction,
            "message" => AuditKind::Message,
            _ => return None,
        })
    }
}

/// How the recorded thing ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditOutcome {
    /// The thing began.
    Started,
    /// The thing finished normally.
    Succeeded,
    /// The thing failed.
    Failed,
    /// The thing was cancelled.
    Cancelled,
    /// The thing ran out of time.
    TimedOut,
    /// The thing was refused before it ran.
    Blocked,
    /// The outcome could not be determined.
    Unknown,
}

impl AuditOutcome {
    pub fn as_str(&self) -> &'static str {
        match self {
            AuditOutcome::Started => "started",
            AuditOutcome::Succeeded => "succeeded",
            AuditOutcome::Failed => "failed",
            AuditOutcome::Cancelled => "cancelled",
            AuditOutcome::TimedOut => "timed_out",
            AuditOutcome::Blocked => "blocked",
            AuditOutcome::Unknown => "unknown",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "started" => AuditOutcome::Started,
            "succeeded" => AuditOutcome::Succeeded,
            "failed" => AuditOutcome::Failed,
            "cancelled" => AuditOutcome::Cancelled,
            "timed_out" => AuditOutcome::TimedOut,
            "blocked" => AuditOutcome::Blocked,
            "unknown" => AuditOutcome::Unknown,
            _ => return None,
        })
    }

    /// Whether the outcome means the thing did not complete its work.
    pub fn is_failure(self) -> bool {
        matches!(
            self,
            AuditOutcome::Failed | AuditOutcome::Cancelled | AuditOutcome::TimedOut
        )
    }
}

/// Who performed the recorded thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditActor {
    /// An agent did it.
    Agent,
    /// The runtime did it.
    System,
    /// A person did it.
    User,
}

impl AuditActor {
    pub fn as_str(&self) -> &'static str {
        match self {
            AuditActor::Agent => "agent",
            AuditActor::System => "system",
            AuditActor::User => "user",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "agent" => AuditActor::Agent,
            "system" => AuditActor::System,
            "user" => AuditActor::User,
            _ => return None,
        })
    }
}

/// One audit event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEvent {
    /// The stable identifier of the event.
    pub id: String,
    /// When the event happened, as an RFC 3339 timestamp.
    pub at: String,
    /// What kind of thing the event records.
    pub kind: AuditKind,
    /// How the thing ended.
    pub outcome: AuditOutcome,
    /// The action within the kind, for example `agent.run.finished`.
    pub action: String,
    /// Who performed the thing.
    pub actor: AuditActor,
    /// The identity of the actor.
    pub actor_id: String,
    /// The agent the thing belongs to, when there is one.
    pub agent_id: Option<String>,
    /// The session the thing belongs to, when there is one.
    pub session_id: Option<String>,
    /// The run the thing belongs to, when there is one.
    pub run_id: Option<String>,
    /// The tool the thing concerns, for a tool action.
    pub tool_name: Option<String>,
    /// The tool call the thing concerns, for a tool action.
    pub tool_call_id: Option<String>,
    /// A one-line, content-free description.
    pub summary: String,
    /// The trusted source of the event, used for replay deduplication.
    pub source_id: String,
    /// The event's position within its source.
    pub source_sequence: i64,
}

impl AuditEvent {
    /// Build an event with a generated identity.
    pub fn new(
        kind: AuditKind,
        outcome: AuditOutcome,
        action: impl Into<String>,
        source_id: impl Into<String>,
        source_sequence: i64,
    ) -> Self {
        Self {
            id: format!("aud_{}", uuid::Uuid::new_v4().simple()),
            at: chrono::Utc::now().to_rfc3339(),
            kind,
            outcome,
            action: action.into(),
            actor: AuditActor::System,
            actor_id: "phoenix".into(),
            agent_id: None,
            session_id: None,
            run_id: None,
            tool_name: None,
            tool_call_id: None,
            summary: String::new(),
            source_id: source_id.into(),
            source_sequence,
        }
    }

    /// Attach the run the event belongs to.
    pub fn with_run(mut self, run_id: impl Into<String>) -> Self {
        self.run_id = Some(run_id.into());
        self
    }

    /// Attach the session the event belongs to.
    pub fn with_session(mut self, session_id: impl Into<String>) -> Self {
        self.session_id = Some(session_id.into());
        self
    }

    /// Attach the agent the event belongs to.
    pub fn with_agent(mut self, agent_id: impl Into<String>) -> Self {
        self.agent_id = Some(agent_id.into());
        self
    }

    /// Attach the actor.
    pub fn with_actor(mut self, actor: AuditActor, actor_id: impl Into<String>) -> Self {
        self.actor = actor;
        self.actor_id = actor_id.into();
        self
    }

    /// Attach a one-line description.
    pub fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = summary.into();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outcome_vocabulary_is_stable() {
        for outcome in [
            AuditOutcome::Started,
            AuditOutcome::Succeeded,
            AuditOutcome::Failed,
            AuditOutcome::Cancelled,
            AuditOutcome::TimedOut,
            AuditOutcome::Blocked,
            AuditOutcome::Unknown,
        ] {
            assert_eq!(AuditOutcome::parse(outcome.as_str()), Some(outcome));
        }
    }

    #[test]
    fn the_kind_and_actor_vocabularies_are_stable() {
        for kind in [
            AuditKind::AgentRun,
            AuditKind::ToolAction,
            AuditKind::Message,
        ] {
            assert_eq!(AuditKind::parse(kind.as_str()), Some(kind));
        }
        for actor in [AuditActor::Agent, AuditActor::System, AuditActor::User] {
            assert_eq!(AuditActor::parse(actor.as_str()), Some(actor));
        }
    }

    #[test]
    fn an_unknown_value_is_not_silently_mapped() {
        assert_eq!(AuditOutcome::parse("nonsense"), None);
        assert_eq!(AuditKind::parse("nonsense"), None);
        assert_eq!(AuditActor::parse("nonsense"), None);
    }

    #[test]
    fn only_the_terminal_failures_count_as_failures() {
        assert!(AuditOutcome::Failed.is_failure());
        assert!(AuditOutcome::Cancelled.is_failure());
        assert!(AuditOutcome::TimedOut.is_failure());
        assert!(!AuditOutcome::Blocked.is_failure());
        assert!(!AuditOutcome::Succeeded.is_failure());
    }
}
