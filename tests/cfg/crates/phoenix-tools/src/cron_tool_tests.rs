// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\cron_tool.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_arguments_reject_anything_unexpected() {
        let error = CronArguments::parse(&json!({"action": "list", "surprise": 1}))
            .expect_err("an unexpected argument must be refused");
        assert!(error.contains("surprise"));
    }

    #[test]
    fn the_arguments_are_read() {
        let parsed = CronArguments::parse(&json!({
            "action": "create",
            "expression": "0 3 * * *",
            "prompt": "do the thing",
            "upcoming": 5
        }))
        .expect("parsed");
        assert_eq!(parsed.action, "create");
        assert_eq!(parsed.expression.as_deref(), Some("0 3 * * *"));
        assert_eq!(parsed.upcoming, Some(5));
    }

    #[test]
    fn an_action_is_required() {
        assert!(CronArguments::parse(&json!({})).is_err());
    }
