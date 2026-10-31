// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\error.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn failure_classes_are_bounded_and_stable() {
        assert_eq!(
            SubagentError::Cancelled("r1".into()).failure_class(),
            "cancelled"
        );
        assert_eq!(
            SubagentError::VerificationRefused("r1".into(), "no evidence".into()).failure_class(),
            "verification"
        );
        assert_eq!(
            SubagentError::BudgetExceeded("too deep".into()).failure_class(),
            "budget"
        );
        assert_eq!(
            SubagentError::ExecutionFailed {
                run_id: "r1".into(),
                message: "boom".into()
            }
            .failure_class(),
            "execution"
        );
        assert_eq!(SubagentError::Store("x".into()).failure_class(), "internal");
    }

    #[test]
    fn only_pre_start_refusals_allow_retrying_siblings() {
        assert!(SubagentError::NotRegistered {
            kind: "preset",
            name: "x".into(),
            reason: "missing".into()
        }
        .refused_before_start());
        assert!(!SubagentError::ExecutionFailed {
            run_id: "r".into(),
            message: "late".into()
        }
        .refused_before_start());
    }
