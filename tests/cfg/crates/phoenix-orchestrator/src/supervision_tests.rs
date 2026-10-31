// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\supervision.rs
// original inline module name: tests

    use super::*;

    fn call(tool: &str, digest: &str, failed: bool) -> ObservedCall {
        ObservedCall {
            tool: tool.to_string(),
            argument_digest: digest.to_string(),
            failed,
            denied: false,
        }
    }

    #[test]
    fn the_same_call_three_times_is_a_loop() {
        let findings = supervise(
            &[
                call("fs_read", "a", false),
                call("fs_read", "a", false),
                call("fs_read", "a", false),
            ],
            None,
        );
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, "loop");
    }

    #[test]
    fn half_of_the_calls_failing_is_thrash() {
        let findings = supervise(
            &[
                call("a", "1", true),
                call("b", "2", true),
                call("c", "3", true),
                call("d", "4", false),
                call("e", "5", false),
            ],
            None,
        );
        assert!(findings.iter().any(|finding| finding.kind == "thrash"));
    }

    #[test]
    fn a_run_that_wandered_is_reported() {
        let findings = supervise(&[], Some(0.8));
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, "drift");
    }

    #[test]
    fn a_healthy_run_has_no_findings() {
        let findings = supervise(
            &[
                call("a", "1", false),
                call("b", "2", false),
                call("c", "3", false),
                call("d", "4", false),
            ],
            Some(0.1),
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn there_are_seven_execution_modes() {
        assert_eq!(ExecutionMode::all().len(), 7);
        for mode in ExecutionMode::all() {
            assert!(ExecutionMode::parse(mode.as_str()).is_some());
            assert!(!mode.meaning().is_empty());
        }
    }
