// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\lifecycle.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_request_to_check_dispatches_a_verification() {
        let directive = evaluate("Check that the parser handles the empty input");
        assert_eq!(directive.intent, TurnIntent::Verification);
        assert!(directive.dispatch_verification);
    }

    #[test]
    fn a_polite_request_to_check_dispatches_a_verification() {
        let directive = evaluate("please verify that the migration applied");
        assert_eq!(directive.intent, TurnIntent::Verification);
        assert!(directive.dispatch_verification);
    }

    #[test]
    fn a_make_sure_request_dispatches_a_verification() {
        let directive = evaluate("Make sure the suite is green before we push");
        assert_eq!(directive.intent, TurnIntent::Verification);
        assert!(directive.dispatch_verification);
    }

    #[test]
    fn an_incidental_mention_does_not_dispatch_a_verification() {
        let directive = evaluate("the check that the build passes is broken");
        assert_eq!(directive.intent, TurnIntent::Incidental);
        assert!(!directive.dispatch_verification);
    }

    #[test]
    fn a_mention_of_a_past_failure_does_not_dispatch_a_verification() {
        let directive = evaluate("the verify step failed earlier, I moved on");
        assert_eq!(directive.intent, TurnIntent::Incidental);
        assert!(!directive.dispatch_verification);
    }

    #[test]
    fn a_plain_question_is_a_question() {
        let directive = evaluate("what does the parser do with an empty file?");
        assert_eq!(directive.intent, TurnIntent::Question);
        assert!(!directive.dispatch_verification);
    }

    #[test]
    fn a_plain_directive_is_a_directive() {
        let directive = evaluate("add a test for the empty input");
        assert_eq!(directive.intent, TurnIntent::Directive);
        assert!(!directive.dispatch_verification);
    }

    #[test]
    fn a_question_about_the_agent_is_meta() {
        let directive = evaluate("who are you?");
        assert_eq!(directive.intent, TurnIntent::Meta);
    }
