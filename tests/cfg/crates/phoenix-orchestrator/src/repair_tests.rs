// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\repair.rs
// original inline module name: tests

    use super::*;
    use std::cell::RefCell;

    #[test]
    fn the_loop_stops_when_the_tests_pass() {
        let mut calls = 0;
        let mut outcome = TestOutcome::failed("assertion failed: expected 1, got 2");
        let result = run_loop(
            "loop-1",
            &RepairConfig {
                test_command: "cargo test".into(),
                max_iterations: 3,
            },
            &mut |_| {
                calls += 1;
                std::mem::replace(&mut outcome, TestOutcome::passed("test result: ok"))
            },
            &mut |_| true,
        );
        assert!(result.fixed);
        assert!(!result.handed_off);
        assert_eq!(calls, 2);
        assert_eq!(result.iterations.len(), 2);
    }

    #[test]
    fn the_loop_is_bounded() {
        let result = run_loop(
            "loop-1",
            &RepairConfig {
                test_command: "cargo test".into(),
                max_iterations: 2,
            },
            &mut |_| TestOutcome::failed("assertion failed"),
            &mut |_| true,
        );
        assert!(!result.fixed);
        assert!(result.handed_off);
        assert_eq!(result.iterations.len(), 2);
        assert!(result.reason.contains("ran out of attempts"));
    }

    #[test]
    fn a_sandbox_refusal_is_handed_over_rather_than_retried() {
        let mut attempts = 0;
        let result = run_loop(
            "loop-1",
            &RepairConfig::default(),
            &mut |_| {
                attempts += 1;
                TestOutcome::failed("permission denied: outside the sandbox")
            },
            &mut |_| true,
        );
        assert_eq!(attempts, 1);
        assert!(result.handed_off);
        assert_eq!(
            result.iterations[0].failure_class.as_deref(),
            Some("sandbox_denied")
        );
    }

    #[test]
    fn an_unknown_cause_is_handed_over() {
        let result = run_loop(
            "loop-1",
            &RepairConfig::default(),
            &mut |_| TestOutcome::failed("something entirely new happened"),
            &mut |_| true,
        );
        assert!(result.handed_off);
        assert_eq!(
            result.iterations[0].failure_class.as_deref(),
            Some("unknown")
        );
    }

    #[test]
    fn the_loop_does_not_ask_for_a_fix_it_cannot_justify() {
        let fixes = RefCell::new(Vec::new());
        let result = run_loop(
            "loop-1",
            &RepairConfig::default(),
            &mut |_| TestOutcome::failed("the disk is on fire"),
            &mut |fix| {
                fixes.borrow_mut().push(fix.clone());
                true
            },
        );
        assert!(fixes.borrow().is_empty());
        assert!(result.handed_off);
    }
