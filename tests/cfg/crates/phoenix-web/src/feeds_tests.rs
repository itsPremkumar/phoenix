// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-web\src\feeds.rs
// original inline module name: tests

    use super::*;

    const RSS: &str = r#"<?xml version="1.0"?>
        <rss version="2.0"><channel>
          <title>The feed</title><link>https://example.com</link><description>About</description>
          <item><title>First</title><link>https://example.com/1</link>
            <description>Summary one</description><pubDate>Mon, 01 Jan 2026 00:00:00 GMT</pubDate></item>
          <item><title>Second</title><link>https://example.com/2</link>
            <description>Summary two</description></item>
        </channel></rss>"#;

    const ATOM: &str = r#"<?xml version="1.0"?>
        <feed xmlns="http://www.w3.org/2005/Atom">
          <title>The feed</title>
          <entry><title>First</title><link href="https://example.com/1"/>
            <summary>Summary one</summary><updated>2026-01-01T00:00:00Z</updated></entry>
        </feed>"#;

    #[test]
    fn an_rss_feed_is_parsed() {
        let feed = parse(RSS.as_bytes()).expect("the feed parses");
        assert_eq!(feed.title, "The feed");
        assert_eq!(feed.entries.len(), 2);
        assert_eq!(feed.entries[0].title, "First");
        assert_eq!(feed.entries[0].link, "https://example.com/1");
        assert_eq!(feed.entries[0].summary, "Summary one");
        assert_eq!(feed.entries[1].title, "Second");
    }

    #[test]
    fn an_atom_feed_is_parsed() {
        let feed = parse(ATOM.as_bytes()).expect("the feed parses");
        assert_eq!(feed.title, "The feed");
        assert_eq!(feed.entries.len(), 1);
        assert_eq!(feed.entries[0].link, "https://example.com/1");
        assert_eq!(feed.entries[0].summary, "Summary one");
    }

    #[test]
    fn a_json_feed_is_parsed() {
        let feed = parse(
            br#"{"title":"Feed","items":[{"title":"One","url":"https://example.com/1","summary":"S"}]}"#,
        )
        .expect("the feed parses");
        assert_eq!(feed.title, "Feed");
        assert_eq!(feed.entries.len(), 1);
        assert_eq!(feed.entries[0].link, "https://example.com/1");
