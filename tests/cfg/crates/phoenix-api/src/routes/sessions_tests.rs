// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\sessions.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn decisions_are_parsed_and_everything_else_is_refused() {
        for accepted in ["accept", "approve", "deliver", "  ACCEPT  "] {
            assert_eq!(parse_decision(accepted), Some(true), "{accepted} accepts");
        }
        for refused in ["refuse", "reject", "deny", "Deny"] {
            assert_eq!(parse_decision(refused), Some(false), "{refused} refuses");
        }
        for unknown in ["maybe", "", "acceptt", "delivered"] {
            assert_eq!(parse_decision(unknown), None, "{unknown} is not a decision");
        }
