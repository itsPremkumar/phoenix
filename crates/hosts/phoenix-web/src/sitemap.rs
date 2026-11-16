use std::io::Read;

use crate::http::WebClient;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SitemapUrl {
    pub loc: String,
    pub lastmod: String,
    pub changefreq: String,
    pub priority: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sitemap {
    pub urls: Vec<SitemapUrl>,
    pub sitemaps: Vec<String>,
}

impl Sitemap {
    pub fn is_url_set(&self) -> bool {
        !self.urls.is_empty()
    }
}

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

pub fn is_gzip(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b
}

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

pub const COMMON_SITEMAP_PATHS: &[&str] = &[
    "/sitemap.xml",
    "/sitemap_index.xml",
    "/sitemap-index.xml",
    "/sitemap.xml.gz",
    "/sitemap/sitemap.xml",
    "/sitemap/index.xml",
    "/wp-sitemap.xml",
];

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredFeed {
    pub url: String,
    pub source: FeedSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedSource {
    Declared,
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
