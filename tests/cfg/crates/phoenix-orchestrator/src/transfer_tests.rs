// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\transfer.rs
// original inline module name: tests

    use super::*;

    fn case(id: &str, group: &str, domain: &str, runtime: &str, schema: &str) -> TransferCase {
        TransferCase {
            id: id.into(),
            group: group.into(),
            domain: domain.into(),
            model: "m".into(),
            runtime: runtime.into(),
            tool_schema: schema.into(),
            task_ids: vec![],
            expires_at: None,
        }
    }

    #[test]
    fn a_suite_that_shares_nothing_is_clean() {
        let cases = vec![
            case("a", "g", "compilers", "wasm", "t1"),
            case("b", "g", "networks", "native", "t2"),
        ];
        let report = check_isolation(&cases, &[], 100);
        assert!(report.clean);
    }

    #[test]
    fn a_shared_domain_is_a_leak() {
        let cases = vec![
            case("a", "g", "compilers", "wasm", "t1"),
            case("b", "g", "compilers", "native", "t2"),
        ];
        let report = check_isolation(&cases, &[], 100);
        assert!(!report.clean);
        assert_eq!(report.domain_leaks, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn a_shared_runtime_and_tool_schema_are_leaks() {
        let cases = vec![
            case("a", "g", "one", "same", "same"),
            case("b", "g", "two", "same", "same"),
        ];
        let report = check_isolation(&cases, &[], 100);
        assert_eq!(report.runtime_leaks.len(), 2);
        assert_eq!(report.tool_schema_leaks.len(), 2);
    }

    #[test]
    fn an_expired_case_is_excluded_and_named() {
        let mut expired = case("a", "g", "one", "r1", "t1");
        expired.expires_at = Some(50);
        let report = check_isolation(&[expired], &[], 100);
        assert_eq!(report.expired, vec!["a".to_string()]);
        // An expired case is excluded, so it cannot leak with a live one.
        assert!(report.domain_leaks.is_empty());
    }

    #[test]
    fn a_case_that_uses_a_held_out_task_is_a_leak() {
        let mut leaky = case("a", "g", "one", "r1", "t1");
        leaky.task_ids = vec!["held-out-1".into()];
        let report = check_isolation(&[leaky], &["held-out-1".to_string()], 100);
        assert!(!report.clean);
        assert_eq!(report.held_out_leaks, vec!["a".to_string()]);
    }

    #[test]
    fn cases_in_different_comparisons_do_not_leak_into_each_other() {
        let cases = vec![
            case("a", "g1", "one", "r1", "t1"),
            case("b", "g2", "one", "r1", "t1"),
        ];
        assert!(check_isolation(&cases, &[], 100).clean);
    }
