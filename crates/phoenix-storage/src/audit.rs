//! Recovered backend-neutral contracts; no database implementation.

use phoenix_core::{AuditActor, AuditEvent, AuditKind, AuditOutcome};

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
        }
    }
}
