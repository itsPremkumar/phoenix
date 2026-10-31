// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-web\src\extract.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn metadata_is_read() {
        let meta = extract_meta(
            r#"<html lang="en"><head><title>The page</title>
               <meta name="description" content="A short description">
               <meta property="og:site_name" content="The Site">
               <link rel="canonical" href="https://example.com/page">
               </head><body></body></html>"#,
        );
        assert_eq!(meta.title, "The page");
        assert_eq!(meta.description, "A short description");
        assert_eq!(meta.site_name, "The Site");
        assert_eq!(meta.canonical, "https://example.com/page");
        assert_eq!(meta.language, "en");
    }

    #[test]
    fn a_page_becomes_readable_text() {
        let html = "<html><head><title>T</title></head><body><nav><a href='/'>Home</a></nav>\
                    <article><h1>Heading</h1><p>The first paragraph has a good amount of text in it.</p>\
                    <p>The second paragraph also has a reasonable amount of text for the score.</p></article>\
                    <footer>Copyright</footer></body></html>";
        let result = readable(html);
        assert!(result.text.contains("first paragraph"));
        assert!(!result.text.contains("Copyright"));
        assert_eq!(result.title, "T");
        assert!(result.word_count > 10);
    }

    #[test]
    fn a_script_is_dropped_from_the_text() {
        let text = html_to_text("<body><script>var secret=1;</script><p>Real.</p></body>");
        assert!(!text.contains("secret"));
        assert!(text.contains("Real."));
    }

    #[test]
    fn markdown_keeps_the_structure() {
        let markdown = html_to_markdown(
            "<h1>Title</h1><p>Some <strong>bold</strong> text.</p><ul><li>one</li><li>two</li></ul>\
             <a href='/x'>link</a>",
        );
        assert!(markdown.contains("# Title"));
        assert!(markdown.contains("**bold**"));
        assert!(markdown.contains("- one"));
        assert!(markdown.contains("[link](/x)"));
    }

    #[test]
    fn blank_lines_are_collapsed() {
        let text = html_to_text("<body><p>a</p><p></p><p></p><p>b</p></body>");
        assert!(!text.contains("\n\n\n"));
    }

    #[test]
    fn an_ordered_list_is_numbered() {
        let markdown = html_to_markdown("<ol><li>first</li><li>second</li></ol>");
        assert!(markdown.contains("1. first"));
        assert!(markdown.contains("2. second"));
    }

    #[test]
    fn words_are_counted() {
        assert_eq!(count_words("one two three"), 3);
    }

    #[test]
    fn a_table_is_read_as_a_table() {
        let tables = extract_tables(
            "<table><caption>Scores</caption><tr><th>Name</th><th>Score</th></tr>\
             <tr><td>Alpha</td><td>10</td></tr><tr><td>Beta</td><td>20</td></tr></table>",
        );
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].caption, "Scores");
        assert_eq!(tables[0].header, vec!["Name", "Score"]);
        assert_eq!(tables[0].rows.len(), 2);
        assert_eq!(tables[0].rows[1][1], "20");
    }

    #[test]
    fn structured_data_is_read() {
        let blocks = extract_json_ld(
            r#"<script type="application/ld+json">{"@type":"Article","headline":"The headline"}</script>"#,
        );
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0]["headline"], serde_json::json!("The headline"));
    }

    #[test]
    fn links_are_resolved() {
        let links = extract_links(
            "<a href='/a'>a</a><a href='https://x.test/b'>b</a><a href='mailto:x@y.test'>c</a>",
            "https://example.com/p",
        );
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].1, "https://example.com/a");
        assert_eq!(links[1].1, "https://x.test/b");
    }
