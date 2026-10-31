// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-web\src\crawl.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_relative_url_is_resolved() {
        assert_eq!(
            resolve("https://example.com/a/b", "/c"),
            "https://example.com/c"
        );
        assert_eq!(
            resolve("https://example.com/a/b", "d"),
            "https://example.com/a/d"
        );
        assert_eq!(
            resolve("https://example.com/", "https://x.test/"),
            "https://x.test/"
        );
    }

    #[test]
    fn a_feed_is_discovered() {
        let page = r#"<html><head>
            <link rel="alternate" type="application/rss+xml" href="/feed.xml">
            <link rel="stylesheet" href="/style.css">
            </head></html>"#;
        let feeds = discover_feeds(page, "https://example.com/blog/");
        assert_eq!(feeds.len(), 1);
        assert_eq!(feeds[0].url, "https://example.com/feed.xml");
        assert_eq!(feeds[0].source, FeedSource::Declared);
    }

    #[test]
    fn a_url_is_normalized() {
        assert_eq!(
            normalize("https://example.com/a/#top"),
            "https://example.com/a"
        );
    }
