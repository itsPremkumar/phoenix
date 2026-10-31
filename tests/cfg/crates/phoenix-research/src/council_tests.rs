// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-research\src\council.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_claim_the_ground_truth_settles_is_decided() {
        let beliefs = check_beliefs(
            &["Phoenix runs on Windows".to_string()],
            &["Fact one\nsupports: phoenix runs on windows".to_string()],
        );
        assert_eq!(beliefs[0].status, BeliefStatus::Supported);
        assert!(beliefs[0].evidence.is_some());
    }

    #[test]
    fn a_claim_the_ground_truth_does_not_cover_is_unknown() {
        let beliefs = check_beliefs(
            &["The moon is made of cheese".to_string()],
            &["Fact one\nsupports: phoenix runs on windows".to_string()],
        );
        assert_eq!(beliefs[0].status, BeliefStatus::Unknown);
    }

    #[test]
    fn a_contradiction_is_reported() {
        let beliefs = check_beliefs(
            &["Phoenix runs on Linux".to_string()],
            &["Fact one\ncontradicts: phoenix runs on linux".to_string()],
        );
        assert_eq!(beliefs[0].status, BeliefStatus::Contradicted);
    }

    #[test]
    fn a_perspective_that_could_not_answer_is_reported() {
        let council = Council {
            question: "is it?".into(),
            verdicts: vec![Verdict {
                model: "a".into(),
                stance: Stance::Supports,
                reason: "because".into(),
                ok: false,
                error: Some("rate limited".into()),
            }],
            supporting: 0,
            opposing: 0,
            unsure: 0,
            failed: 1,
            consensus: false,
            redactions: Vec::new(),
        };
        let text = council.to_text();
        assert!(text.contains("failed: rate limited"));
        assert!(text.contains("consensus: false"));
