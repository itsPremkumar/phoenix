// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\generator.rs
// original inline module name: tests

    use super::*;
    use crate::trace::TraceEvent;

    #[test]
    fn a_candidate_is_parsed() {
        let proposal = CandidateGenerator::parse_candidate(
            "rationale: the failure was a missing step\nbody:\n---\nname: x\ndescription: y\n---\n\nDo it properly.",
        )
        .unwrap();
        assert_eq!(proposal.rationale, "the failure was a missing step");
        assert!(proposal.body.contains("Do it properly"));
        assert!(proposal.body.contains("name: x"));
    }

    #[test]
    fn a_candidate_without_a_body_is_discarded() {
        assert!(CandidateGenerator::parse_candidate("rationale: only a rationale").is_none());
        assert!(CandidateGenerator::parse_candidate("").is_none());
    }

    #[test]
    fn the_prompt_carries_the_failures_and_not_the_examples() {
        let mut trace = ExecutionTrace::new("ex-1", "cut a release", "skill");
        trace.events.push(TraceEvent::failure(
            "tool.error",
            Some("shell_exec"),
            "permission denied",
        ));
        let prompt = CandidateGenerator::candidate_prompt("current body", &[trace], &[], 0);
        assert!(prompt.contains("permission denied"));
        assert!(prompt.contains("current body"));
    }
