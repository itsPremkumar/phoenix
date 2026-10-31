// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-events\src\audit.rs
// original inline module name: tests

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
