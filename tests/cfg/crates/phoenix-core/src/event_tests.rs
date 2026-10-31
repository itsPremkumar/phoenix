// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-core\src\event.rs
// original inline module name: tests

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
