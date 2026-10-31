// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\guardian.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_valid_answer_is_honoured() {
        assert_eq!(
            parse_guardian_decision("{\"decision\": \"approve\"}").unwrap(),
            GuardianDecision::Approved
        );
        assert_eq!(
            parse_guardian_decision(
                "```json\n{\"decision\": \"reject\", \"reason\": \"nope\"}\n```"
            )
            .unwrap(),
            GuardianDecision::Rejected("nope".into())
        );
    }

    #[test]
    fn an_unusable_answer_rejects() {
        for answer in [
            "",
            "looks good to me",
            "{\"verdict\": \"approve\"}",
            "{oops",
        ] {
            let decision = parse_guardian_decision(answer).unwrap();
            assert!(
                !decision.is_approved(),
                "expected a rejection for {answer:?}"
            );
        }
