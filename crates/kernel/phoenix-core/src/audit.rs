use serde::{Deserialize, Serialize};

pub const AUDIT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditKind {
    AgentRun,
    ToolAction,
    Message,
}

impl AuditKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            AuditKind::AgentRun => "agent_run",
            AuditKind::ToolAction => "tool_action",
            AuditKind::Message => "message",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "agent_run" => AuditKind::AgentRun,
            "tool_action" => AuditKind::ToolAction,
            "message" => AuditKind::Message,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditOutcome {
    Started,
    Succeeded,
    Failed,
    Cancelled,
    TimedOut,
    Blocked,
    Unknown,
}

impl AuditOutcome {
    #[must_use]
    pub fn as_str(self) -> &'static str {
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

    #[must_use]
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

    #[must_use]
    pub fn is_failure(self) -> bool {
        matches!(
            self,
            AuditOutcome::Failed | AuditOutcome::Cancelled | AuditOutcome::TimedOut
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditActor {
    Agent,
    System,
    User,
}

impl AuditActor {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            AuditActor::Agent => "agent",
            AuditActor::System => "system",
            AuditActor::User => "user",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "agent" => AuditActor::Agent,
            "system" => AuditActor::System,
            "user" => AuditActor::User,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEvent {
    pub id: String,
    pub at: String,
    pub kind: AuditKind,
    pub outcome: AuditOutcome,
    pub action: String,
    pub actor: AuditActor,
    pub actor_id: String,
    pub agent_id: Option<String>,
    pub session_id: Option<String>,
    pub run_id: Option<String>,
    pub tool_name: Option<String>,
    pub tool_call_id: Option<String>,
    pub summary: String,
    pub source_id: String,
    pub source_sequence: i64,
    /// Optional structured payload carried by the legacy `append_audit`
    /// endpoint. `default` keeps old serialized events decodable and
    /// `skip_serializing_if` keeps the unset wire shape identical to before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

impl AuditEvent {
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
            detail: None,
        }
    }

    #[must_use]
    pub fn with_run(mut self, run_id: impl Into<String>) -> Self {
        self.run_id = Some(run_id.into());
        self
    }

    #[must_use]
    pub fn with_session(mut self, session_id: impl Into<String>) -> Self {
        self.session_id = Some(session_id.into());
        self
    }

    #[must_use]
    pub fn with_agent(mut self, agent_id: impl Into<String>) -> Self {
        self.agent_id = Some(agent_id.into());
        self
    }

    #[must_use]
    pub fn with_actor(mut self, actor: AuditActor, actor_id: impl Into<String>) -> Self {
        self.actor = actor;
        self.actor_id = actor_id.into();
        self
    }

    #[must_use]
    pub fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = summary.into();
        self
    }

    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<serde_json::Value>) -> Self {
        self.detail = Some(detail.into());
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

    #[test]
    fn detail_is_wire_compatible_and_round_trips() {
        let plain = AuditEvent::new(
            AuditKind::Message,
            AuditOutcome::Succeeded,
            "message.sent",
            "wire-source",
            1,
        );
        assert_eq!(plain.detail, None, "the constructor leaves detail unset");

        let plain_json = serde_json::to_value(&plain).expect("event serializes");
        assert!(
            plain_json.get("detail").is_none(),
            "unset detail is absent from the wire shape"
        );
        let decoded: AuditEvent =
            serde_json::from_value(plain_json).expect("legacy payload without detail decodes");
        assert_eq!(decoded.detail, None);

        let with_detail = plain.with_detail(serde_json::json!({"tool": "search", "hits": 3}));
        let json = serde_json::to_value(&with_detail).expect("detailed event serializes");
        assert_eq!(
            json["detail"],
            serde_json::json!({"tool": "search", "hits": 3})
        );
        let decoded: AuditEvent = serde_json::from_value(json).expect("detailed payload decodes");
        assert_eq!(decoded.detail, with_detail.detail);
    }
}
