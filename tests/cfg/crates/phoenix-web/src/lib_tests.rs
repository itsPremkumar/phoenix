// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-web\src\lib.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_live_web_builds() {
        let web = LiveWeb::new(WebOptions::default()).expect("the client builds");
        assert_eq!(web.options().user_agent, http::DEFAULT_USER_AGENT);
    }

    #[test]
    fn a_searxng_instance_is_carried_into_the_search_options() {
        let options = WebOptions::default().with_searxng("http://localhost:8080");
        assert_eq!(
            options.search.searxng_url.as_deref(),
            Some("http://localhost:8080")
        );
    }

    #[test]
    fn the_catalogue_has_no_source_that_needs_a_key() {
        for source in source_catalogue() {
            assert!(!source.needs_key, "{} must not require a key", source.name);
        }
