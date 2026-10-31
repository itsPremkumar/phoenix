// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-browser\src\lib.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_host_of_a_url_is_extracted() {
        assert_eq!(
            host_of("https://example.com/path"),
            Some("example.com".into())
        );
        assert_eq!(
            host_of("http://example.com:8080/"),
            Some("example.com".into())
        );
        assert_eq!(host_of("not a url"), None);
    }

    #[test]
    fn the_allowed_host_list_is_honoured() {
        let mut config = BrowserConfig::default();
        config.allowed_hosts = vec!["example.com".into(), "*.internal".into()];
        assert!(config.allows_host("example.com"));
        assert!(config.allows_host("api.internal"));
        assert!(!config.allows_host("other.com"));
        assert!(!config.allows_host("notinternal"));
    }

    #[test]
    fn an_empty_allowed_list_allows_every_host() {
        let config = BrowserConfig::default();
        assert!(config.allows_host("anything.example"));
    }

    #[test]
    fn the_default_configuration_is_headless_and_bounded() {
        let config = BrowserConfig::default();
        assert!(config.headless);
        assert!(config.command_timeout_ms > 0);
        assert_eq!(config.debug_port, DEFAULT_DEBUG_PORT);
    }
