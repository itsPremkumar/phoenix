// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\report.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_namespace_carries_the_setting() {
        let namespace = Namespace {
            benchmark: "demo".to_string(),
            substrate: "phoenix".to_string(),
            mode: "agg".to_string(),
            k: 2,
            seed: Some(7),
            tag: "run".to_string(),
        };
        assert_eq!(namespace.as_namespace(), "demo-phoenix-agg2-s7-run");
        assert_eq!(
            namespace.run_id("task-1", "base1"),
            "demo-phoenix-agg2-s7-run/task-1/base1"
        );
    }

    #[test]
    fn the_mode_token_accepts_both_spellings() {
        assert_eq!(mode_token("parallel").unwrap(), "agg");
        assert_eq!(mode_token("SEQUENTIAL").unwrap(), "seq");
        assert!(mode_token("sideways").is_err());
    }

    #[test]
    fn the_stream_order_is_stable_for_a_seed() {
        let by_domain: BTreeMap<String, Vec<String>> = BTreeMap::from([
            ("a".to_string(), vec!["a1".to_string(), "a2".to_string()]),
            ("b".to_string(), vec!["b1".to_string()]),
        ]);
        let first = stream_order(&by_domain, Some(3), None);
        let second = stream_order(&by_domain, Some(3), None);
        assert_eq!(first, second);
        assert_eq!(first.len(), 3);
    }

    #[test]
    fn the_unseeded_stream_is_the_sorted_one() {
        let by_domain: BTreeMap<String, Vec<String>> =
            BTreeMap::from([("a".to_string(), vec!["a2".to_string(), "a1".to_string()])]);
        let order = stream_order(&by_domain, None, None);
        assert_eq!(
            order,
            vec![
                ("a".to_string(), "a1".to_string()),
                ("a".to_string(), "a2".to_string())
            ]
        );
    }
