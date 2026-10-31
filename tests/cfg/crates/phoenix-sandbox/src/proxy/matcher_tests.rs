// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-sandbox\src\proxy\matcher.rs
// original inline module name: tests

    use super::*;

    fn matcher(patterns: &[&str]) -> HostMatcher {
        HostMatcher::new(
            &patterns
                .iter()
                .map(|value| value.to_string())
                .collect::<Vec<_>>(),
        )
        .unwrap()
    }

    #[test]
    fn empty_allowlist_matches_nothing() {
        let matcher = matcher(&[]);
        assert!(matcher.is_empty());
        assert!(!matcher.allows("example.com"));
    }

    #[test]
    fn exact_hosts_ignore_case_and_port() {
        let matcher = matcher(&["Example.com"]);
        assert!(matcher.allows("example.com"));
        assert!(matcher.allows("example.com:443"));
        assert!(matcher.allows("EXAMPLE.COM."));
        assert!(!matcher.allows("api.example.com"));
        assert!(!matcher.allows("badexample.com"));
    }

    #[test]
    fn wildcard_levels_follow_the_grammar() {
        let single = matcher(&["*.example.com"]);
        assert!(single.allows("api.example.com"));
        assert!(!single.allows("example.com"));
        assert!(!single.allows("a.b.example.com"), "single-label wildcard");

        let deep = matcher(&["**.example.com"]);
        assert!(deep.allows("example.com"));
        assert!(deep.allows("api.example.com"));
        assert!(deep.allows("a.b.example.com"));

        let global = matcher(&["*"]);
        assert!(global.allows("anything.example"));
    }

    #[test]
    fn ipv6_literals_work() {
        let matcher = matcher(&["[::1]"]);
        assert!(matcher.allows("[::1]:8080"));
        assert!(matcher.allows("::1"));
    }

    #[test]
    fn a_denial_wins_over_an_allowance() {
        let hosts = NetworkHosts::new(
            &["example.com".to_string(), "api.example.com".to_string()],
            &["api.example.com".to_string()],
        )
        .unwrap();
        assert!(hosts.allows("example.com"));
        // The host is on both lists, and the denial wins.
        assert!(!hosts.allows("api.example.com"));
        assert!(!hosts.allows("other.example.com"));
        assert!(!hosts.has_no_denials());
    }

    #[test]
    fn an_empty_allowlist_denies_everything() {
        let hosts = NetworkHosts::new(&[], &[]).unwrap();
        assert!(!hosts.allows("example.com"));
        assert!(hosts.has_no_denials());
    }

    #[test]
    fn a_denial_also_covers_a_private_destination() {
        let hosts =
            NetworkHosts::new(&["127.0.0.1".to_string()], &["127.0.0.1".to_string()]).unwrap();
        assert!(!hosts.allows("127.0.0.1"));
    }
