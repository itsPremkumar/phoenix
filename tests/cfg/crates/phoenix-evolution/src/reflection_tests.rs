// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\reflection.rs
// original inline module name: tests

    use super::*;
    use crate::trace::TraceEvent;

    fn failing_trace(id: &str, error: &str) -> ExecutionTrace {
        let mut trace = ExecutionTrace::new(id, "cut a release", "skill");
        trace
            .events
            .push(TraceEvent::failure("tool.error", Some("shell_exec"), error));
        trace.success = false;
        trace
    }

    #[test]
    fn a_reflection_is_parsed_and_grounded() {
        let failures = vec![failing_trace("ex-1", "permission denied")];
        let reflections = ReflectionEngine::parse_reflections(
            "weakness: the skill never asks for approval\nproposed_change: add an approval step",
            &failures,
        );
        assert_eq!(reflections.len(), 1);
        assert_eq!(reflections[0].weakness, "the skill never asks for approval");
        assert!(reflections[0].is_grounded());
        assert_eq!(reflections[0].example_ids, vec!["ex-1".to_string()]);
    }

    #[test]
    fn a_reflection_without_evidence_is_not_grounded() {
        let reflections = ReflectionEngine::parse_reflections(
            "weakness: something feels off\nproposed_change: rewrite it",
            &[],
        );
        assert_eq!(reflections.len(), 1);
        assert!(!reflections[0].is_grounded());
    }

    #[test]
    fn the_deterministic_reflection_cites_the_repeated_error() {
        let failures = vec![
            failing_trace("ex-1", "permission denied"),
            failing_trace("ex-2", "permission denied"),
            failing_trace("ex-3", "timeout"),
        ];
        let reflections = deterministic_reflections(&failures);
        assert_eq!(reflections.len(), 2);
        let denied = reflections
            .iter()
            .find(|r| r.evidence.contains(&"permission denied".to_string()))
            .unwrap();
        assert_eq!(denied.example_ids.len(), 2);
        assert!(denied.is_grounded());
    }

    #[test]
    fn a_reflection_with_no_failures_produces_nothing() {
        assert!(deterministic_reflections(&[]).is_empty());
    }
