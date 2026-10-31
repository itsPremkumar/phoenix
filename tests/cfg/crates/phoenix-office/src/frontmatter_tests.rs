// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-office\src\frontmatter.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_document_round_trips_through_its_frontmatter() {
        let source = "---\ntitle: Ship it\nstatus: open\ntags: [a, b]\n---\nThe body.\n";
        let parsed = Document::parse(source);
        assert_eq!(parsed.get("title"), Some("Ship it"));
        assert_eq!(parsed.get("status"), Some("open"));
        assert_eq!(parsed.list("tags"), vec!["a", "b"]);
        assert_eq!(parsed.body.trim(), "The body.");
    }

    #[test]
    fn a_document_without_frontmatter_keeps_its_whole_body() {
        let parsed = Document::parse("just text\n");
        assert!(parsed.fields.is_empty());
        assert_eq!(parsed.body, "just text\n");
    }

    #[test]
    fn an_unterminated_frontmatter_block_is_treated_as_body() {
        let parsed = Document::parse("---\ntitle: x\nno end");
        assert!(parsed.fields.is_empty());
    }

    #[test]
    fn rendering_reparses_to_the_same_fields() {
        let mut document = Document::default();
        document.set("title", "A title");
        document.set_list("tags", &["one".to_string(), "two".to_string()]);
        let rendered = document.render("body text");
        let reparsed = Document::parse(&rendered);
        assert_eq!(reparsed.get("title"), Some("A title"));
        assert_eq!(reparsed.list("tags"), vec!["one", "two"]);
        assert_eq!(reparsed.body.trim(), "body text");
    }
