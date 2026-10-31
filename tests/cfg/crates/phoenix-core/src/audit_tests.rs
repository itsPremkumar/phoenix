// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-core\src\audit.rs
// original inline module name: tests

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
