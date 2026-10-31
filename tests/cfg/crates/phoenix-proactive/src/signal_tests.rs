// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-proactive\src\signal.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn severity_orders_and_parses() {
        assert!(Severity::Urgent > Severity::Notable);
        assert!(Severity::Notable > Severity::Info);
        assert_eq!(Severity::parse("urgent"), Some(Severity::Urgent));
        assert_eq!(Severity::parse("nope"), None);
    }

    #[test]
    fn new_signal_takes_default_severity_and_cannot_quiet_it() {
        let signal = Signal::new(SignalKind::ApprovalWaiting, "approval-waiting", "one waiting");
        assert_eq!(signal.severity, Severity::Urgent);
        let quieted = signal.with_severity(Severity::Info);
        assert_eq!(quieted.severity, Severity::Urgent);
        let raised = Signal::new(SignalKind::RunCompleted, "run-done", "done")
            .with_severity(Severity::Urgent);
        assert_eq!(raised.severity, Severity::Urgent);
    }

    #[test]
    fn autonomous_eligibility_is_narrow() {
        assert!(SignalKind::RunFailed.autonomous_eligible());
        assert!(!SignalKind::ApprovalWaiting.autonomous_eligible());
        assert!(!SignalKind::RunCompleted.autonomous_eligible());
    }
