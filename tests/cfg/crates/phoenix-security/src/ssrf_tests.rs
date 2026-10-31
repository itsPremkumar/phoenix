// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-security\src\ssrf.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn blocks_loopback_and_private() {
        assert!(is_blocked_ip(&"127.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip(&"10.1.2.3".parse().unwrap()));
        assert!(is_blocked_ip(&"192.168.0.1".parse().unwrap()));
        assert!(is_blocked_ip(&"172.16.5.4".parse().unwrap()));
        assert!(is_blocked_ip(&"169.254.169.254".parse().unwrap()));
        assert!(is_blocked_ip(&"::1".parse().unwrap()));
        assert!(is_blocked_ip(&"fd00::1".parse().unwrap()));
        assert!(is_blocked_ip(&"::ffff:127.0.0.1".parse().unwrap()));
    }

    #[test]
    fn allows_public_addresses() {
        assert!(!is_blocked_ip(&"8.8.8.8".parse().unwrap()));
        assert!(!is_blocked_ip(&"1.1.1.1".parse().unwrap()));
        assert!(!is_blocked_ip(&"2606:4700:4700::1111".parse().unwrap()));
    }

    #[test]
    fn rejects_localhost_url_by_default() {
        let policy = EgressPolicy::default();
        let url = Url::parse("http://localhost:8080/x").unwrap();
        assert!(matches!(
            policy.check_url(&url),
            Err(EgressError::BlockedAddress(..))
        ));
    }

    #[test]
    fn local_policy_allows_localhost() {
        let policy = EgressPolicy::local();
        let url = Url::parse("http://127.0.0.1:11434/api/chat").unwrap();
        assert!(policy.check_url(&url).is_ok());
    }

    #[test]
    fn rejects_non_http_schemes() {
        let policy = EgressPolicy::default();
        let url = Url::parse("file:///etc/passwd").unwrap();
        assert!(matches!(
            policy.check_url(&url),
            Err(EgressError::Scheme(_))
        ));
    }

    #[test]
    fn rejects_embedded_credentials() {
        let policy = EgressPolicy::default();
        let url = Url::parse("https://user:pass@example.com/").unwrap();
        assert_eq!(policy.check_url(&url).unwrap_err(), EgressError::UserInfo);
    }

    #[test]
    fn allow_list_is_enforced() {
        let policy = EgressPolicy {
            allowed_hosts: Some(vec!["*.example.com".into()]),
            ..Default::default()
        };
        assert!(policy.check_host("api.example.com").is_ok());
        assert!(policy.check_host("example.com").is_ok());
        assert!(matches!(
            policy.check_host("evil.test"),
            Err(EgressError::HostNotAllowed(_))
        ));
    }

    #[test]
    fn resolved_address_check_catches_rebinding() {
        let policy = EgressPolicy::default();
        let addrs = vec!["127.0.0.1".parse::<IpAddr>().unwrap()];
        assert!(policy.check_resolved("rebind.example", &addrs).is_err());
    }
