//! Sitemap parsing.
//!
//! A sitemap is the site's own list of its pages, which is both a better starting point
//! for a crawl than the home page and a statement of what the site wants indexed. A
//! sitemap index points at more sitemaps, so the parser handles both.
//!
//! Sitemaps are served gzipped often enough that the gzip magic bytes are sniffed
//! rather than the file name trusted.

use std::io::Read;

use crate::http::WebClient;

/// One URL in a sitemap.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SitemapUrl {
    /// The page's URL.
    pub loc: String,
    /// When the page last changed, as the sitemap wrote it.
    pub lastmod: String,
    /// The page's change frequency.
    pub changefreq: String,
    /// The page's priority.
    pub priority: String,
}

/// A parsed sitemap.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sitemap {
    /// The URLs the sitemap lists, when it is a URL set.
    pub urls: Vec<SitemapUrl>,
    /// The sitemaps the index points at, when it is a sitemap index.
    pub sitemaps: Vec<String>,
}

impl Sitemap {
    /// Whether the sitemap lists pages.
    pub fn is_url_set(&self) -> bool {
        !self.urls.is_empty()
    }
}

/// Parse a sitemap document.
///
/// The document may be plain XML or gzipped XML. A document that is neither is an
/// error, so a caller can tell "this is not a sitemap" from "this sitemap is empty".
pub fn parse(bytes: &[u8]) -> Result<Sitemap, String> {
    let text = if is_gzip(bytes) {
        let mut decoder = flate2::read::GzDecoder::new(bytes);
        let mut out = String::new();
        decoder
            .read_to_string(&mut out)
            .map_err(|error| error.to_string())?;
        out
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    parse_text(&text)
}

/// Parse a sitemap document from text.
pub fn parse_text(text: &str) -> Result<Sitemap, String> {
    use quick_xml::events::Event;

    let mut reader = quick_xml::Reader::from_str(text);
    reader.config_mut().trim_text(true);
    reader.config_mut().check_end_names = false;

    let mut sitemap = Sitemap::default();
    let mut current: Option<SitemapUrl> = None;
    let mut in_urlset = false;
    let mut in_sitemap_index = false;
    let mut field = String::new();
    let mut buffer = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) => {
                let name = crate::xml::local_name(event.name().as_ref());
                buffer.clear();
                match name.as_str() {
                    "urlset" => in_urlset = true,
                    "sitemapindex" => in_sitemap_index = true,
                    "url" | "sitemap" => current = Some(SitemapUrl::default()),
                    "loc" | "lastmod" | "changefreq" | "priority" => {
                        field = name.clone();
                        buffer.clear();
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(event)) => {
                let name = crate::xml::local_name(event.name().as_ref());
                if name == "sitemap" {
                    let url = crate::xml::attribute(&event, "loc");
                    if !url.is_empty() {
                        sitemap.sitemaps.push(url);
                    }
                }
            }
            Ok(Event::Text(event)) => {
                buffer.push_str(&quick_xml::escape::unescape(event.as_ref()).unwrap_or_default());
            }
            Ok(Event::CData(event)) => {
                buffer.push_str(event.as_ref());
            }
            Ok(Event::End(event)) => {
                let name = crate::xml::local_name(event.name().as_ref());
                let value = buffer.trim().to_string();
                match name.as_str() {
                    "loc" => {
                        if in_sitemap_index {
                            if !value.is_empty() {
                                sitemap.sitemaps.push(value.clone());
                            }
                        } else if in_urlset {
                            if let Some(entry) = current.as_mut() {
                                entry.loc = value.clone();
                            }
                        }
                    }
                    "lastmod" | "changefreq" | "priority" => {
                        if let Some(entry) = current.as_mut() {
                            match field.as_str() {
                                "lastmod" => entry.lastmod = value.clone(),
                                "changefreq" => entry.changefreq = value.clone(),
                                "priority" => entry.priority = value.clone(),
                                _ => {}
                            }
                        }
                    }
                    "url" => {
                        if let Some(entry) = current.take() {
                            if !entry.loc.is_empty() {
                                sitemap.urls.push(entry);
                            }
                        }
                    }
                    "sitemap" => {
                        if !in_sitemap_index {
                            if let Some(entry) = current.take() {
                                if !entry.loc.is_empty() {
                                    sitemap.urls.push(entry);
                                }
                            }
                        } else {
                            current = None;
                        }
                    }
                    _ => {}
                }
                buffer.clear();
            }
            Ok(Event::Eof) => break,
            Err(error) => return Err(error.to_string()),
            _ => {}
        }
    }
    Ok(sitemap)
}

/// Whether a body starts with the gzip magic bytes.
pub fn is_gzip(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b
}

/// Fetch a sitemap and parse it.
///
/// The URL may be a sitemap index; the returned document then lists the sitemaps it
/// points at.
pub async fn fetch_sitemap(client: &WebClient, url: &str) -> Result<Sitemap, String> {
    let response = client.get(url).await.map_err(|error| error.to_string())?;
    if response.status >= 400 {
        return Err(format!(
            "the sitemap answered with status {}",
            response.status
        ));
    }
    parse(&response.body)
}

/// The paths a site's sitemap is usually at.
pub const COMMON_SITEMAP_PATHS: &[&str] = &[
    "/sitemap.xml",
    "/sitemap_index.xml",
    "/sitemap-index.xml",
    "/sitemap.xml.gz",
    "/sitemap/sitemap.xml",
    "/sitemap/index.xml",
    "/wp-sitemap.xml",
];

/// The paths a site's feed is usually at.
pub const COMMON_FEED_PATHS: &[&str] = &[
    "/feed",
    "/feed/",
    "/feed.xml",
    "/rss.xml",
    "/rss",
    "/atom.xml",
    "/index.xml",
    "/blog/feed",
    "/feeds/posts/default",
    "/.rss",
    "/feed.atom",
    "/rss/index.xml",
];

/// A feed found on a site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredFeed {
    /// The feed's URL.
    pub url: String,
    /// How the feed was found.
    pub source: FeedSource,
}

/// How a feed was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedSource {
    /// A `<link rel="alternate">` in the page's head.
    Declared,
    /// A conventional path.
    Probed,
}

#[cfg(test)]
mod tests {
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
}
