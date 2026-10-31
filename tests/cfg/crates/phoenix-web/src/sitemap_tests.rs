// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-web\src\sitemap.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_url_set_is_parsed() {
        let text = r#"<?xml version="1.0" encoding="UTF-8"?>
            <urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
              <url><loc>https://example.com/a</loc><lastmod>2026-01-01</lastmod></url>
              <url><loc>https://example.com/b</loc><priority>0.8</priority></url>
            </urlset>"#;
        let sitemap = parse_text(text).expect("the sitemap parses");
        assert_eq!(sitemap.urls.len(), 2);
        assert_eq!(sitemap.urls[0].loc, "https://example.com/a");
        assert_eq!(sitemap.urls[0].lastmod, "2026-01-01");
        assert_eq!(sitemap.urls[1].priority, "0.8");
    }

    #[test]
    fn a_sitemap_index_is_parsed() {
        let text = r#"<sitemapindex xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
              <sitemap><loc>https://example.com/sitemap-1.xml</loc></sitemap>
              <sitemap><loc>https://example.com/sitemap-2.xml</loc></sitemap>
            </sitemapindex>"#;
        let sitemap = parse_text(text).expect("the sitemap parses");
        assert_eq!(sitemap.sitemaps.len(), 2);
        assert_eq!(sitemap.sitemaps[0], "https://example.com/sitemap-1.xml");
    }

    #[test]
    fn gzip_is_detected() {
        assert!(is_gzip(&[0x1f, 0x8b, 0x00]));
        assert!(!is_gzip(b"<xml/>"));
    }
