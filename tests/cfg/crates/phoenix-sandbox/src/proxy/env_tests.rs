// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-sandbox\src\proxy\env.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn every_key_points_at_the_proxy() {
        let env = proxy_env(
            "http://127.0.0.1:3128",
            Some("socks5h://127.0.0.1:8081"),
            false,
        );
        let get = |key: &str| {
            env.iter()
                .find(|(candidate, _)| candidate == key)
                .map(|(_, value)| value.clone())
        };
        assert_eq!(get("HTTP_PROXY").as_deref(), Some("http://127.0.0.1:3128"));
        assert_eq!(get("http_proxy").as_deref(), Some("http://127.0.0.1:3128"));
        assert_eq!(
            get("ALL_PROXY").as_deref(),
            Some("socks5h://127.0.0.1:8081")
        );
        assert_eq!(get("NO_PROXY").as_deref(), Some(""));
        assert_eq!(
            get("PHOENIX_NETWORK_ALLOW_LOCAL_BINDING").as_deref(),
            Some("0")
        );
        assert_eq!(get("NODE_USE_ENV_PROXY").as_deref(), Some("1"));
        assert_eq!(
            env.len(),
            env.iter().collect::<std::collections::HashSet<_>>().len()
        );
    }

    #[test]
    fn local_binding_restores_no_proxy_defaults() {
        let env = proxy_env("http://127.0.0.1:3128", None, true);
        let no_proxy = env
            .iter()
            .find(|(key, _)| key == "NO_PROXY")
            .map(|(_, value)| value.clone())
            .unwrap();
        assert_eq!(no_proxy, DEFAULT_NO_PROXY_VALUE);
        let all = env
            .iter()
            .find(|(key, _)| key == "ALL_PROXY")
            .map(|(_, value)| value.clone())
            .unwrap();
        assert_eq!(all, "http://127.0.0.1:3128");
    }
