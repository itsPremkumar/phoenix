// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-web\src\fetch.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_reader_header_is_split_off() {
        let body =
            "Title: Example\nURL Source: https://example.com/\nMarkdown Content:\n\nThe text.";
        let (title, content) = split_reader_output(body);
        assert_eq!(title, "Example");
        assert!(content.contains("The text."));
        assert!(!content.contains("URL Source"));
    }

    #[test]
    fn a_substantial_page_is_kept() {
        let readable = Readable {
            word_count: 100,
            ..Readable::default()
        };
        assert!(is_substantial(&readable));
        let empty = Readable::default();
        assert!(!is_substantial(&empty));
    }

    #[test]
    fn links_are_resolved() {
        let links = links_of(
            "<a href='/a'>a</a><a href='https://x.test/b'>b</a>",
            "https://example.com/p",
        );
        assert!(links.contains(&"https://example.com/a".to_string()));
        assert!(links.contains(&"https://x.test/b".to_string()));
    }
