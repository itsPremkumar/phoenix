// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\web_search.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn backends_parse_and_reject_unknown_names() {
        assert_eq!(SearchBackend::parse("").unwrap(), SearchBackend::DuckDuckGo);
        assert_eq!(
            SearchBackend::parse("duckduckgo").unwrap(),
            SearchBackend::DuckDuckGo
        );
        assert_eq!(
            SearchBackend::parse("https://search.example/api").unwrap(),
            SearchBackend::Custom("https://search.example/api".into())
        );
        assert!(SearchBackend::parse("nonsense").is_err());
    }

    #[test]
    fn the_html_answer_is_parsed_into_results() {
        let body = r#"
            <a class="result__a" href="https://example.com/a?x=1&amp;y=2">Title A</a>
            <a class="result__snippet">Snippet &amp; text</a>
            <a class="result__a" href="https://example.com/b">Title B</a>
            <a class="result__snippet">Second</a>
        "#;
        let results = parse_duckduckgo_html(body, 10);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].url, "https://example.com/a?x=1&y=2");
        assert_eq!(results[0].snippet, "Snippet & text");
        assert_eq!(results[1].url, "https://example.com/b");
    }

    #[test]
    fn the_result_limit_is_respected() {
        let body = r#"
            <a class="result__a" href="https://example.com/a">A</a>
            <a class="result__snippet">one</a>
            <a class="result__a" href="https://example.com/b">B</a>
            <a class="result__snippet">two</a>
        "#;
        assert_eq!(parse_duckduckgo_html(body, 1).len(), 1);
    }
