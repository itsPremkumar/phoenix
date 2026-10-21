//! The security audit event.
//!
//! A flat kind enum cannot answer the question a security review asks: *where was the
//! boundary, and which way was it decided?* "PermissionDenied" does not say whether
//! the denial was at the tool boundary, the egress boundary, or the trust boundary, and
//! those have very different causes.
//!
//! So a security audit event names a **boundary** and a **decision** separately. The
//! boundary is where the check happened. The decision is which way it went. The pair
//! is what makes the audit answerable.

use serde::{Deserialize, Serialize};

/// Where a security check happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecurityBoundary {
    /// The trust class of the caller.
    Trust,
    /// The per-origin gate matrix.
    Origin,
    /// The tool's own policy.
    Tool,
    /// The permission policy.
    Permission,
    /// The network egress policy.
    Egress,
    /// The filesystem jail.
    Filesystem,
    /// The secret store.
    Secrets,
    /// The budget.
    Budget,
    /// The sandbox.
    Sandbox,
    /// The approval gate.
    Approval,
}

impl SecurityBoundary {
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

/// How the check went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecurityDecision {
    /// The check passed.
    Allowed,
    /// The check refused.
    Denied,
    /// The check asked a human.
    Escalated,
}

impl SecurityDecision {
    pub fn as_str(&self) -> &'static str {
        match self {
            SecurityDecision::Allowed => "allowed",
            SecurityDecision::Denied => "denied",
            SecurityDecision::Escalated => "escalated",
        }
    }
}

/// A security decision, recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityAuditEvent {
    /// Where the check happened.
    pub boundary: SecurityBoundary,
    /// How it went.
    pub decision: SecurityDecision,
    /// What was being checked. A capability name, a host, a path.
    pub subject: String,
    /// Why, in one line.
    pub reason: String,
    /// When it happened.
    pub occurred_at: String,
}

impl SecurityAuditEvent {
    /// A decision that allowed something.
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

    /// A decision that refused something.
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

    /// Whether the decision refused something.
    pub fn is_denial(&self) -> bool {
        self.decision == SecurityDecision::Denied
    }
}

/// The audit trail.
#[derive(Debug, Default)]
pub struct SecurityAuditTrail {
    events: std::sync::Mutex<Vec<SecurityAuditEvent>>,
}

impl SecurityAuditTrail {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a decision.
    pub fn record(&self, event: SecurityAuditEvent) {
        let mut events = self
            .events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        events.push(event);
    }

    /// Every recorded decision.
    pub fn events(&self) -> Vec<SecurityAuditEvent> {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// The denials at one boundary.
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
        assert!(trail.denials_at(SecurityBoundary::Trust).is_empty());
        assert_eq!(trail.events().len(), 3);
    }

    #[test]
    fn a_flat_kind_enum_could_not_answer_this() {
        // The point of the boundary/decision pair: an origin denial and an egress
        // denial are both denials, and they have different causes.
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
