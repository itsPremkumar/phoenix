// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\web_extract.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_page_becomes_readable_text() {
        let (text, title) = html_to_text(
            "<html><head><title>The page</title></head><body><h1>Heading</h1><p>First.</p><p>Second.</p></body></html>",
        );
        assert_eq!(title.as_deref(), Some("The page"));
        assert!(text.contains("Heading"));
        assert!(text.contains("First."));
        assert!(text.contains("Second."));
        assert!(!text.contains("<p>"));
    }

    #[test]
    fn a_script_is_dropped_entirely() {
        let (text, _) = html_to_text(
            "<body><script>var secret = 'do not read me';</script><p>Real text.</p></body>",
        );
        assert!(!text.contains("do not read me"));
        assert!(text.contains("Real text."));
    }

    #[test]
    fn a_style_is_dropped_entirely() {
        let (text, _) =
            html_to_text("<body><style>p { color: red }</style><p>Real text.</p></body>");
        assert!(!text.contains("color"));
        assert!(text.contains("Real text."));
    }

    #[test]
    fn the_title_is_not_part_of_the_text() {
        let (text, title) =
            html_to_text("<html><head><title>Only a title</title></head><body>x</body></html>");
        assert_eq!(title.as_deref(), Some("Only a title"));
        assert!(!text.contains("Only a title"));
    }

    #[test]
    fn a_document_without_a_title_has_none() {
        let (_, title) = html_to_text("<html><body>text</body></html>");
        assert!(title.is_none());
    }

    #[test]
    fn blank_lines_are_collapsed() {
        let (text, _) = html_to_text("<body><p>a</p><p></p><p></p><p>b</p></body>");
        assert!(!text.contains("\n\n\n"));
    }

    #[test]
    fn a_long_page_is_trimmed() {
        let long = "x".repeat(MAX_TEXT_CHARS + 100);
        let (trimmed, was_trimmed) = trim_text(&long);
        assert!(was_trimmed);
        assert_eq!(trimmed.chars().count(), MAX_TEXT_CHARS);
    }

    #[test]
    fn a_short_page_is_untouched() {
        let (trimmed, was_trimmed) = trim_text("short");
        assert!(!was_trimmed);
        assert_eq!(trimmed, "short");
    }

    #[test]
    fn an_https_url_is_allowed() {
        assert!(check_url("https://example.com/page").is_ok());
    }

    #[test]
    fn a_private_address_is_refused() {
        assert!(check_url("http://127.0.0.1/admin").is_err());
        assert!(check_url("http://localhost:8080/").is_err());
        assert!(check_url("http://192.168.1.1/").is_err());
        assert!(check_url("http://10.0.0.1/").is_err());
        assert!(check_url("http://169.254.169.254/latest/meta-data/").is_err());
        assert!(check_url("http://[::1]/").is_err());
    }

    #[test]
    fn a_non_http_scheme_is_refused() {
        assert!(check_url("file:///etc/passwd").is_err());
        assert!(check_url("ftp://example.com/").is_err());
        assert!(check_url("javascript:alert(1)").is_err());
    }

    #[test]
    fn an_empty_url_is_refused() {
        assert!(check_url("   ").is_err());
    }
