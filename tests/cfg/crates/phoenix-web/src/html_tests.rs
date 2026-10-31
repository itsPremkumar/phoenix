// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-web\src\html.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_document_becomes_a_tree() {
        let root = parse("<html><body><p>Hello</p><p>World</p></body></html>");
        let paragraphs = root.find_all("p");
        assert_eq!(paragraphs.len(), 2);
        assert_eq!(paragraphs[0].text_content().trim(), "Hello");
    }

    #[test]
    fn attributes_are_lowercased_and_decoded() {
        let root = parse(r#"<a href="/x?a=1&amp;b=2" TITLE="T">link</a>"#);
        let anchor = root.find("a").expect("an anchor");
        assert_eq!(anchor.attr("href"), Some("/x?a=1&b=2"));
        assert_eq!(anchor.attr("title"), Some("T"));
    }

    #[test]
    fn a_script_is_not_visible_text() {
        let root = parse("<body><script>var secret=1;</script><p>Real</p></body>");
        let visible = root.visible_text();
        assert!(!visible.contains("secret"));
        assert!(visible.contains("Real"));
    }

    #[test]
    fn void_elements_do_not_swallow_their_siblings() {
        let root = parse("<div><img src='a.png'><span>after</span></div>");
        assert_eq!(
            root.find("span").map(|n| n.text_content()),
            Some("after".into())
        );
    }

    #[test]
    fn a_list_item_closes_the_previous_one() {
        let root = parse("<ul><li>one<li>two</ul>");
        assert_eq!(root.find_all("li").len(), 2);
    }

    #[test]
    fn entities_are_decoded() {
        assert_eq!(
            decode_entities("a &amp; b &lt;c&gt; &#65; &#x42;"),
            "a & b <c> A B"
        );
        assert_eq!(decode_entities("no entities"), "no entities");
        assert_eq!(decode_entities("&unknown;"), "&unknown;");
    }

    #[test]
    fn links_are_collected() {
        let root = parse("<a href='/one'>First</a><a href='/two'>Second</a>");
        let links = root.links();
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].0, "/one");
        assert_eq!(links[1].1, "Second");
    }
