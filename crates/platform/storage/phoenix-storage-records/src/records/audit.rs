use phoenix_core::{AuditActor, AuditEvent, AuditKind, AuditOutcome};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRow {
    pub seq: i64,
    pub id: String,
    pub at: String,
    pub kind: String,
    pub outcome: String,
    pub action: String,
    pub actor: String,
    pub actor_id: String,
    pub agent_id: Option<String>,
    pub session_id: Option<String>,
    pub run_id: Option<String>,
    pub tool_name: Option<String>,
    pub tool_call_id: Option<String>,
    pub summary: String,
    pub source_id: String,
    pub source_sequence: i64,
    /// Bounded, redacted JSON text produced by the storage read path. The raw
    /// (possibly secret-bearing) detail is never exposed through this row.
    pub detail: Option<String>,
}

impl AuditRow {
    pub fn to_event(&self) -> AuditEvent {
        AuditEvent {
            id: self.id.clone(),
            at: self.at.clone(),
            kind: AuditKind::parse(&self.kind).unwrap_or(AuditKind::AgentRun),
            outcome: AuditOutcome::parse(&self.outcome).unwrap_or(AuditOutcome::Unknown),
            action: self.action.clone(),
            actor: AuditActor::parse(&self.actor).unwrap_or(AuditActor::System),
            actor_id: self.actor_id.clone(),
            agent_id: self.agent_id.clone(),
            session_id: self.session_id.clone(),
            run_id: self.run_id.clone(),
            tool_name: self.tool_name.clone(),
            tool_call_id: self.tool_call_id.clone(),
            summary: self.summary.clone(),
            source_id: self.source_id.clone(),
            source_sequence: self.source_sequence,
            detail: self.detail.as_deref().map(|detail| {
                serde_json::from_str::<Value>(detail)
                    .unwrap_or_else(|_| Value::String(detail.to_string()))
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(detail: Option<String>) -> AuditRow {
        AuditRow {
            seq: 1,
            id: "aud_test".into(),
            at: "2026-01-02T03:04:05Z".into(),
            kind: "agent_run".into(),
            outcome: "started".into(),
            action: "run.started".into(),
            actor: "system".into(),
            actor_id: "phoenix".into(),
            agent_id: None,
            session_id: None,
            run_id: None,
            tool_name: None,
            tool_call_id: None,
            summary: String::new(),
            source_id: "test".into(),
            source_sequence: 1,
            detail,
        }
    }

    #[test]
    fn to_event_restores_a_read_detail() {
        let event = row(Some(r#"{"tool":"search","hits":3}"#.to_string())).to_event();
        assert_eq!(
            event.detail,
            Some(serde_json::json!({"tool": "search", "hits": 3}))
        );
    }

    #[test]
    fn to_event_without_detail_stays_none() {
        assert_eq!(row(None).to_event().detail, None);
    }
}
