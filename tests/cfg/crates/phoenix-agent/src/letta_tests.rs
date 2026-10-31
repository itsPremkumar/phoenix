// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\letta.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_well_formed_answer_is_read() {
        let text = r#"{"proposals":[{"kind":"block","label":"human","value":"The operator prefers pnpm.","reason":"Said twice."}]}"#;
        let proposals = parse_dream_proposals(text);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].label, "human");
        assert_eq!(proposals[0].value, "The operator prefers pnpm.");
        assert_eq!(proposals[0].reason, "Said twice.");
