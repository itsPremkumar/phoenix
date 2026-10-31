// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent-types\src\daemon\launch_env.rs
// original inline module name: tests

    use super::*;

    /// The client side forwards everything except the daemon-internal
    /// vars: no other var is special-cased (the whole point of the
    /// contract — PATH, proxies, credential paths ride along).
    #[test]
    fn the_client_collects_everything_but_the_internal_vars() {
        let env = collect_launch_env([
            ("PATH".to_string(), "/usr/bin".to_string()),
            ("SSL_CERT_FILE".to_string(), "/certs/ca.pem".to_string()),
            ("PA_MARKER".to_string(), "a-1".to_string()),
            (
                "PRIME_AGENT_INTERNAL_DAEMON_WORKER".to_string(),
                "1".to_string(),
            ),
            (
                "PRIME_AGENT_INTERNAL_DAEMON_WORKER_TOKEN".to_string(),
                "secret-token".to_string(),
            ),
            (
                "PRIME_AGENT_INTERNAL_".to_string(),
                "bare-prefix".to_string(),
            ),
        ]);
        assert_eq!(
            env,
            BTreeMap::from([
                ("PATH".to_string(), "/usr/bin".to_string()),
                ("SSL_CERT_FILE".to_string(), "/certs/ca.pem".to_string()),
                ("PA_MARKER".to_string(), "a-1".to_string()),
            ])
        );
    }
