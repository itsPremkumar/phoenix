use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecurityBoundary {
    Trust,
    Origin,
    Tool,
    Permission,
    Egress,
    Filesystem,
    Secrets,
    Budget,
    Sandbox,
    Approval,
}

impl SecurityBoundary {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            SecurityBoundary::Trust => "trust",
            SecurityBoundary::Origin => "origin",
            SecurityBoundary::Tool => "tool",
            SecurityBoundary::Permission => "permission",
            SecurityBoundary::Egress => "egress",
            SecurityBoundary::Filesystem => "filesystem",
            SecurityBoundary::Secrets => "secrets",
            SecurityBoundary::Budget => "budget",
            SecurityBoundary::Sandbox => "sandbox",
            SecurityBoundary::Approval => "approval",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecurityDecision {
    Allowed,
    Denied,
    Escalated,
}

impl SecurityDecision {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            SecurityDecision::Allowed => "allowed",
            SecurityDecision::Denied => "denied",
            SecurityDecision::Escalated => "escalated",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityAuditEvent {
    pub boundary: SecurityBoundary,
    pub decision: SecurityDecision,
    pub subject: String,
    pub reason: String,
    pub occurred_at: String,
}

impl SecurityAuditEvent {
    pub fn allowed(
        boundary: SecurityBoundary,
        subject: impl Into<String>,
        reason: impl Into<String>,
        occurred_at: impl Into<String>,
    ) -> Self {
        Self {
            boundary,
            decision: SecurityDecision::Allowed,
            subject: subject.into(),
            reason: reason.into(),
            occurred_at: occurred_at.into(),
        }
    }

    pub fn denied(
        boundary: SecurityBoundary,
        subject: impl Into<String>,
        reason: impl Into<String>,
        occurred_at: impl Into<String>,
    ) -> Self {
        Self {
            boundary,
            decision: SecurityDecision::Denied,
            subject: subject.into(),
            reason: reason.into(),
            occurred_at: occurred_at.into(),
        }
    }

    #[must_use]
    pub fn is_denial(&self) -> bool {
        self.decision == SecurityDecision::Denied
    }
}

#[derive(Debug, Default)]
pub struct SecurityAuditTrail {
    events: std::sync::Mutex<Vec<SecurityAuditEvent>>,
}

impl SecurityAuditTrail {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&self, event: SecurityAuditEvent) {
        let mut events = self
            .events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        events.push(event);
    }

    pub fn events(&self) -> Vec<SecurityAuditEvent> {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn denials_at(&self, boundary: SecurityBoundary) -> Vec<SecurityAuditEvent> {
        self.events()
            .into_iter()
            .filter(|event| event.boundary == boundary && event.is_denial())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decision_names_the_boundary_and_the_verdict() {
        let event = SecurityAuditEvent::denied(
            SecurityBoundary::Origin,
            "shell_exec",
            "the automation origin forbids it",
            "2026-10-20T00:00:00Z",
        );
        assert_eq!(event.boundary, SecurityBoundary::Origin);
        assert_eq!(event.decision, SecurityDecision::Denied);
        assert!(event.is_denial());
    }

    #[test]
    fn the_trail_separates_the_denials_by_boundary() {
        let trail = SecurityAuditTrail::new();
        trail.record(SecurityAuditEvent::denied(
            SecurityBoundary::Origin,
            "shell_exec",
            "forbidden",
            "2026-10-20T00:00:00Z",
        ));
        trail.record(SecurityAuditEvent::denied(
            SecurityBoundary::Egress,
            "example.com",
            "private address",
            "2026-10-20T00:00:00Z",
        ));
        trail.record(SecurityAuditEvent::allowed(
            SecurityBoundary::Trust,
            "memory_read",
            "first party",
            "2026-10-20T00:00:00Z",
        ));

        assert_eq!(trail.denials_at(SecurityBoundary::Origin).len(), 1);
        assert_eq!(trail.denials_at(SecurityBoundary::Egress).len(), 1);
        assert_eq!(trail.denials_at(SecurityBoundary::Trust).len(), 0);
        assert_eq!(trail.events().len(), 3);
    }

    #[test]
    fn a_flat_kind_enum_could_not_answer_this() {
        let origin = SecurityAuditEvent::denied(
            SecurityBoundary::Origin,
            "shell_exec",
            "forbidden",
            "2026-10-20T00:00:00Z",
        );
        let egress = SecurityAuditEvent::denied(
            SecurityBoundary::Egress,
            "example.com",
            "private address",
            "2026-10-20T00:00:00Z",
        );
        assert_eq!(origin.decision, egress.decision);
        assert_ne!(origin.boundary, egress.boundary);
    }
}
