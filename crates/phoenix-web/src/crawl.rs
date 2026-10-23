//! Crawling a site.
//!
//! The crawler is deliberately small and deliberately polite. It reads `robots.txt`
//! first, it stays on one host unless it is told otherwise, it waits between requests to
//! the same host, and it stops at a page budget the caller sets. It discovers pages the
//! way a reader would: the site's own sitemap first, then the links in the pages it
//! reads, then the feed the site declares.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Duration;

use crate::extract;
use crate::fetch::{self, FetchOptions};
use crate::html;
use crate::http::WebClient;
use crate::robots::{self, Robots};
use crate::sitemap::{self, DiscoveredFeed, FeedSource};

/// How a crawl is set up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrawlOptions {
    /// The most pages the crawl may read.
    pub max_pages: usize,
    /// The most links followed from one page.
    pub depth: usize,
    /// Whether the crawl may leave the seed's host.
    pub follow_subdomains: bool,
    /// The paths the crawl must not visit.
    pub exclude: Vec<String>,
    /// The paths the crawl must visit.
    pub include: Vec<String>,
    /// The delay between two requests to the same host.
    pub delay: Duration,
    /// Whether the site's sitemap is read.
    pub use_sitemaps: bool,
    /// Whether the site's feed is read.
    pub use_feeds: bool,
    /// Whether `robots.txt` is obeyed.
    pub respect_robots: bool,
    /// The user agent the crawl identifies itself as.
    pub user_agent: String,
    /// How the pages are read.
    pub fetch: FetchOptions,
}

impl Default for CrawlOptions {
    fn default() -> Self {
        Self {
            max_pages: 10,
            depth: 2,
            follow_subdomains: false,
            exclude: Vec::new(),
            include: Vec::new(),
            delay: Duration::from_millis(600),
            use_sitemaps: true,
            use_feeds: true,
            respect_robots: true,
            user_agent: crate::http::DEFAULT_USER_AGENT.to_string(),
            fetch: FetchOptions::default(),
        }
    }
}

/// One page the crawl read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrawledPage {
    /// The page's URL.
    pub url: String,
    /// The page's title.
    pub title: String,
    /// The page's main content.
    pub text: String,
    /// The page's main content as Markdown.
    pub markdown: String,
    /// The links the page carried.
    pub links: Vec<String>,
}

/// The result of a crawl.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CrawlResult {
    /// The pages the crawl read.
    pub pages: Vec<CrawledPage>,
    /// The sitemaps the site declares.
    pub sitemaps: Vec<String>,
    /// The feeds the site declares.
    pub feeds: Vec<DiscoveredFeed>,
    /// The URLs the crawl refused to visit, and why.
    pub skipped: Vec<(String, String)>,
    /// The number of pages the crawl asked for.
    pub budget: usize,
}

/// Crawl a site.
///
/// The crawl starts at the seed URL and reads the pages it links to, up to the depth and
/// the page budget the caller set. The result names the sitemaps and feeds it found,
/// because a caller that wants to crawl more later needs to know they exist.
pub async fn crawl(
    client: &WebClient,
    seed: &str,
    options: &CrawlOptions,
) -> Result<CrawlResult, String> {
    crate::http::guard::check_url(seed)?;
    let base = url::Url::parse(seed).map_err(|error| error.to_string())?;
    let host = base.host_str().unwrap_or_default().to_ascii_lowercase();

    let rules = if options.respect_robots {
        robots::fetch_robots(client, seed, &options.user_agent).await
    } else {
        Robots::default()
    };
    let crawl_delay = rules
        .crawl_delay(&options.user_agent)
        .unwrap_or(options.delay);

    let mut result = CrawlResult {
        budget: options.max_pages,
        ..CrawlResult::default()
    };

    // The site's own sitemaps are the best list of pages it has.
    let mut queue: Vec<(String, usize)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    if options.use_sitemaps {
        for candidate in sitemap_candidates(seed).await {
            match sitemap::fetch_sitemap(client, &candidate).await {
                Ok(document) => {
                    result.sitemaps.push(candidate.clone());
                    for entry in document.urls {
                        let url = entry.loc.clone();
                        if allowed(&url, &host, options, &rules) {
                            if seen.insert(normalize(&url)) {
                                queue.push((url, 1));
                            }
                        }
                    }
                    for nested in document.sitemaps {
                        if let Ok(inner) = sitemap::fetch_sitemap(client, &nested).await {
                            for entry in inner.urls {
                                let url = entry.loc.clone();
                                if allowed(&url, &host, options, &rules)
                                    && seen.insert(normalize(&url))
                                {
                                    queue.push((url, 1));
                                }
                            }
                        }
                    }
                }
                Err(reason) => {
                    result.skipped.push((candidate, reason));
                }
            }
        }
    }

    // The seed is always read, whatever the sitemap said.
    queue.insert(0, (seed.to_string(), 0));

    let mut read = 0usize;
    let mut index = 0usize;
    while index < queue.len() && read < options.max_pages {
        let (url, depth) = queue[index].clone();
        index += 1;
        if !seen.insert(normalize(&url)) {
            continue;
        }
        if !allowed(&url, &host, options, &rules) {
            result
                .skipped
                .push((url, "the site's rules do not allow this path".into()));
            continue;
        }
        if read > 0 {
            tokio::time::sleep(crawl_delay).await;
        }
        let response = match client.get(&url).await {
            Ok(response) if response.status < 400 => response,
            Ok(response) => {
                result.skipped.push((
                    url,
                    format!("the server answered with status {}", response.status),
                ));
                continue;
            }
            Err(error) => {
                result.skipped.push((url, error.to_string()));
                continue;
            }
        };
        let body = response.text();
        let content_type = response.content_type.clone();
        let final_url = response.url.clone();
        let readable = extract::readable(&body);
        let links = fetch::links_of(&body, &final_url);
        result.pages.push(CrawledPage {
            url: final_url.clone(),
            title: readable.title.clone(),
            text: readable.text.clone(),
            markdown: readable.markdown.clone(),
            links: links.clone(),
        });
        read += 1;

        if options.use_feeds && depth == 0 {
            for feed in discover_feeds(&body, &final_url) {
                if !result.feeds.iter().any(|existing| existing.url == feed.url) {
                    result.feeds.push(feed);
                }
            }
        }

        if depth < options.depth {
            for link in links {
                if !allowed(&link, &host, options, &rules) {
                    continue;
                }
                if seen.contains(&normalize(&link)) {
                    continue;
                }
                if !content_type.is_empty() && !content_type.contains("html") {
                    continue;
                }
                queue.push((link, depth + 1));
            }
        }
    }

    Ok(result)
}

/// The sitemaps a site might publish.
async fn sitemap_candidates(seed: &str) -> Vec<String> {
    let Ok(base) = url::Url::parse(seed) else {
        return Vec::new();
    };
    let Some(host) = base.host_str() else {
        return Vec::new();
    };
    let origin = format!("{}://{}", base.scheme(), host);
    sitemap::COMMON_SITEMAP_PATHS
        .iter()
        .map(|path| format!("{origin}{path}"))
        .collect()
}

/// The feeds a page declares or links to.
pub fn discover_feeds(page_html: &str, page_url: &str) -> Vec<DiscoveredFeed> {
    let root = html::parse(page_html);
    let mut out: Vec<DiscoveredFeed> = Vec::new();
    for node in root.find_all("link") {
        let Some(rel) = node.attr("rel") else {
            continue;
        };
        if !rel
            .split_whitespace()
            .any(|value| value.eq_ignore_ascii_case("alternate"))
        {
            continue;
        }
        let Some(kind) = node.attr("type") else {
            continue;
        };
        if !kind.contains("rss") && !kind.contains("atom") && !kind.contains("feed+json") {
            continue;
        }
        let Some(href) = node.attr("href") else {
            continue;
        };
        let resolved = resolve(page_url, href);
        if resolved.is_empty() {
            continue;
        }
        if !out
            .iter()
            .any(|existing: &DiscoveredFeed| existing.url == resolved)
        {
            out.push(DiscoveredFeed {
                url: resolved,
                source: FeedSource::Declared,
            });
        }
    }
    out
}

/// Resolve a relative URL against a page's URL.
pub fn resolve(page_url: &str, href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    if let Ok(base) = url::Url::parse(page_url) {
        if let Ok(joined) = base.join(href) {
            return joined.to_string();
        }
    }
    String::new()
}

/// Whether a URL may be visited.
fn allowed(url: &str, host: &str, options: &CrawlOptions, rules: &Robots) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let Some(target_host) = parsed.host_str() else {
        return false;
    };
    let target_host = target_host.to_ascii_lowercase();
    if target_host != host {
        if !(options.follow_subdomains && target_host.ends_with(&format!(".{host}"))
            || (options.follow_subdomains && host.ends_with(&format!(".{target_host}"))))
        {
            return false;
        }
    }
    let path = parsed.path();
    if options.exclude.iter().any(|pattern| path.contains(pattern)) {
        return false;
    }
    if !options.include.is_empty() && !options.include.iter().any(|pattern| path.contains(pattern))
    {
        return false;
    }
    if options.respect_robots && !rules.is_allowed(path, &options.user_agent) {
        return false;
    }
    true
}

/// Normalize a URL for the visited set.
fn normalize(url: &str) -> String {
    let trimmed = url.trim();
    let Ok(mut parsed) = url::Url::parse(trimmed) else {
        return trimmed.to_string();
    };
    parsed.set_fragment(None);
    if parsed.path().len() > 1 && parsed.path().ends_with('/') {
        let path = parsed.path().trim_end_matches('/').to_string();
        parsed.set_path(&path);
    }
    parsed.to_string()
}

/// Collect the unique hosts of a set of URLs.
pub fn hosts_of(urls: &[String]) -> Vec<String> {
    let mut hosts: BTreeSet<String> = BTreeSet::new();
    for url in urls {
        if let Ok(parsed) = url::Url::parse(url) {
            if let Some(host) = parsed.host_str() {
                hosts.insert(host.to_ascii_lowercase());
            }
        }
    }
    hosts.into_iter().collect()
}

/// The pages of a crawl, grouped by host.
pub fn group_by_host(pages: &[CrawledPage]) -> HashMap<String, Vec<&CrawledPage>> {
    let mut out: HashMap<String, Vec<&CrawledPage>> = HashMap::new();
    for page in pages {
        if let Ok(parsed) = url::Url::parse(&page.url) {
            let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
            out.entry(host).or_default().push(page);
        }
    }
    out
}

#[cfg(test)]
mod tests {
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
}
