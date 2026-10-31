// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-web\src\archive.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_warc_header_is_stripped() {
        let record = "WARC/1.0\r\nWARC-Type: response\r\n\r\nHTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<html>body</html>";
        assert_eq!(strip_warc_headers(record), "<html>body</html>");
    }

    #[test]
    fn a_range_is_computed() {
        let record = CrawlRecord {
            url: "https://example.com".into(),
            filename: "crawl-data/x.warc.gz".into(),
            offset: "100".into(),
            length: "50".into(),
            mime_type: "text/html".into(),
            status: "200".into(),
        };
        assert_eq!(record.range(), Some((100, 149)));
    }
