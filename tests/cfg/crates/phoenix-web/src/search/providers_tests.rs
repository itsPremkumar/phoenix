// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-web\src\search\providers.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn fragments_are_joined() {
        let value = serde_json::json!([
            {"value": "Async", "is_bold": true},
            {"value": "/await", "is_bold": false}
        ]);
        assert_eq!(join_fragments(Some(&value)), "Async /await");
    }

    #[test]
    fn a_challenge_is_detected() {
        assert!(is_challenge("<html><body>anomaly</body></html>"));
        assert!(is_challenge("<html><title>Captcha</title></html>"));
        assert!(is_challenge("<html>Making sure you're not a bot!</html>"));
        assert!(!is_challenge("<html><body>results</body></html>"));
    }

    #[test]
    fn a_redirect_is_unwrapped() {
        let wrapped = "https://duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa&rut=xyz";
        assert_eq!(unwrap_duckduckgo(wrapped), "https://example.com/a");
        assert_eq!(
            unwrap_duckduckgo("https://example.com/b"),
            "https://example.com/b"
        );
        assert_eq!(unwrap_duckduckgo("javascript:alert(1)"), "");
    }

    #[test]
    fn a_result_page_is_parsed() {
        let body = r#"<a class="result__a" href="https://duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa">Title A</a>
                      <a class="result__snippet">Snippet</a>"#;
        let hits = parse_duckduckgo(body, ProviderId::DuckDuckGoHtml, 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].url, "https://example.com/a");
        assert_eq!(hits[0].title, "Title A");
    }

    #[test]
    fn tags_are_removed_from_a_snippet() {
        assert_eq!(
            strip_html("<b>bold</b> and <i>italic</i>"),
            "bold and italic"
        );
    }
