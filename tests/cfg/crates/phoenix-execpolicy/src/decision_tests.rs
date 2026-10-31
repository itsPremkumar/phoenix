// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-execpolicy\src\decision.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn decisions_parse_from_their_literals() {
        assert_eq!(Decision::parse("allow").unwrap(), Decision::Allow);
        assert_eq!(Decision::parse("prompt").unwrap(), Decision::Prompt);
        assert_eq!(Decision::parse("forbidden").unwrap(), Decision::Forbidden);
    }

    #[test]
    fn invalid_decisions_report_the_codex_message() {
        let error = Decision::parse("deny").unwrap_err();
        assert_eq!(error.to_string(), "invalid decision: deny");
    }

    #[test]
    fn strictest_decision_is_the_maximum() {
        let mut decisions = [Decision::Prompt, Decision::Allow, Decision::Forbidden];
        decisions.sort();
        assert_eq!(
            decisions,
            [Decision::Allow, Decision::Prompt, Decision::Forbidden]
        );
        assert_eq!(
            decisions.iter().copied().max().unwrap(),
            Decision::Forbidden
        );
    }

    #[test]
    fn decisions_render_lowercase_in_json() {
        assert_eq!(
            serde_json::to_string(&Decision::Allow).unwrap(),
            "\"allow\""
        );
        assert_eq!(
            serde_json::to_string(&Decision::Forbidden).unwrap(),
            "\"forbidden\""
        );
    }
