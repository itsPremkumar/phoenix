//! Reading a page.
//!
//! A URL is not a document. Fetching one may return a wall of JavaScript, a paywall, a
//! CAPTCHA, a redirect to a country-specific page, or a document that is mostly
//! navigation. Reading it well therefore means *trying* more than one way and keeping
//! the one that produced prose.
//!
//! The cascade here is:
//!
//! 1. **Fetch directly.** Cheapest, always available, and the only way to read a page
//!    that needs no rendering.
//! 2. **Reduce locally.** The readability pass finds the main content of what arrived.
//!    If it found prose, the page is read and the cascade stops.
//! 3. **Ask a reader service.** When the page is a shell — a single paragraph, a script
//!    that fills the page, a paywall notice — a reader service that renders the page
//!    elsewhere can return the article. These are free, but they are shared and they
//!    are slow, so they are the fallback and not the first try.
//! 4. **Render locally.** A headless browser on this machine reads the page as a
//!    browser would, with no third party involved. It is the last resort because it
//!    costs a process and a few seconds.

use std::time::Duration;

use crate::extract::{self, Readable};
use crate::html;
use crate::http::{WebClient, WebError};
use crate::search::providers::get_with_browser_agent;

/// How a page should be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchOptions {
    /// The largest body that is read.
    pub max_bytes: usize,
    /// How long the whole read may take.
    pub timeout: Duration,
    /// Whether a reader service may be used.
    pub allow_reader_services: bool,
    /// Whether a local browser may render the page.
    pub allow_browser: bool,
    /// Whether `robots.txt` is honoured.
    ///
    /// It is off by default for a single page, because the caller named the URL and
    /// the rules of a site govern a walk over that site rather than a request for one
    /// page. A crawler turns it on.
    pub respect_robots: bool,
}

impl Default for FetchOptions {
    fn default() -> Self {
        Self {
            max_bytes: 4 * 1024 * 1024,
            timeout: Duration::from_secs(30),
            allow_reader_services: true,
            allow_browser: false,
            respect_robots: false,
        }
    }
}

/// How a page was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadMethod {
    /// The page was fetched and reduced locally.
    Direct,
    /// A reader service rendered the page.
    ReaderService,
    /// A local browser rendered the page.
    Browser,
}

impl ReadMethod {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            ReadMethod::Direct => "direct",
            ReadMethod::ReaderService => "reader_service",
            ReadMethod::Browser => "browser",
        }
    }
}

/// A page that has been read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedPage {
    /// The URL that was asked for.
    pub requested_url: String,
    /// The URL the content actually came from.
    pub final_url: String,
    /// The HTTP status of the answer.
    pub status: u16,
    /// The content type of the answer.
    pub content_type: String,
    /// The title of the page.
    pub title: String,
    /// The main content of the page.
    pub text: String,
    /// The main content of the page as Markdown.
    pub markdown: String,
    /// A short excerpt.
    pub excerpt: String,
    /// The metadata the page carried.
    pub meta: extract::PageMeta,
    /// How the page was read.
    pub method: ReadMethod,
    /// The tables the page published.
    pub tables: Vec<extract::Table>,
    /// The structured data the page declared.
    pub structured_data: Vec<serde_json::Value>,
    /// The links the page held, as `(text, url)` pairs.
    pub links: Vec<(String, String)>,
}

impl FetchedPage {
    /// The number of words in the page.
    pub fn word_count(&self) -> usize {
        extract::count_words(&self.text)
    }
}

/// The reader services that are tried, in order.
const READER_SERVICES: &[(&str, &str)] = &[
    ("jina", "https://r.jina.ai/"),
    ("markdown_new", "https://markdown.new/"),
    ("defuddle", "https://defuddle.md/"),
];

/// Read a page.
///
/// The result is the best prose the cascade could find. A page that cannot be read is
/// an error, not an empty page: an empty page and a broken page are different facts and
/// a caller has to be able to tell them apart.
pub async fn fetch(
    client: &WebClient,
    url: &str,
    options: &FetchOptions,
) -> Result<FetchedPage, WebError> {
    crate::http::guard::check_url(url)?;
    if options.respect_robots && !robots_allow(client, url).await {
        return Err(WebError::Guard(
            "the site's rules do not allow this page to be fetched".into(),
        ));
    }
    let response = client.get(url).await?;
    let status = response.status;
    if status >= 400 {
        return Err(WebError::Status {
            status,
            excerpt: response.text().chars().take(200).collect(),
        });
    }
    let content_type = response.content_type.clone();
    let final_url = response.url.clone();
    let body = response.text();

    // A page that is not HTML is returned as it is: a PDF or a JSON document is data,
    // and reducing it as markup would throw it away.
    if !content_type.is_empty()
        && !content_type.contains("html")
        && !content_type.contains("xml")
        && !content_type.contains("text/plain")
    {
        return Ok(FetchedPage {
            requested_url: url.to_string(),
            final_url,
            status,
            content_type,
            title: String::new(),
            text: body,
            markdown: String::new(),
            excerpt: String::new(),
            meta: extract::PageMeta::default(),
            method: ReadMethod::Direct,
            tables: Vec::new(),
            structured_data: Vec::new(),
            links: Vec::new(),
        });
    }

    let readable = extract::readable(&body);
    if is_substantial(&readable) {
        return Ok(page_from(
            url,
            &final_url,
            status,
            &content_type,
            &readable,
            ReadMethod::Direct,
            &body,
        ));
    }

    // The page is a shell. Try a reader service.
    if options.allow_reader_services {
        if let Some(page) = read_with_reader_service(client, url, options).await {
            return Ok(page);
        }
    }

    // Then try rendering it here.
    #[cfg(feature = "browser")]
    if options.allow_browser {
        if let Ok(Some(page)) = crate::browser::render(client, url, options).await {
            return Ok(page);
        }
    }

    // Nothing better was found: the shell is the best we have, and it is returned
    // rather than discarded, because a title and a link are still useful.
    Ok(page_from(
        url,
        &final_url,
        status,
        &content_type,
        &readable,
        ReadMethod::Direct,
        &body,
    ))
}

/// Whether a site's own rules allow a page to be fetched.
///
/// A site that publishes no rules allows everything, and a rules file that cannot be
/// read is treated as absent: refusing to read a page because a server returned an
/// error would make the tool useless exactly when it is needed.
async fn robots_allow(client: &WebClient, url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let path = parsed.path().to_string();
    let rules = crate::robots::fetch_robots(client, url, crate::http::DEFAULT_USER_AGENT).await;
    rules.is_allowed(&path, crate::http::DEFAULT_USER_AGENT)
}

/// Build the fetched page from a readable result.
fn page_from(
    requested_url: &str,
    final_url: &str,
    status: u16,
    content_type: &str,
    readable: &Readable,
    method: ReadMethod,
    raw_html: &str,
) -> FetchedPage {
    FetchedPage {
        requested_url: requested_url.to_string(),
        final_url: final_url.to_string(),
        status,
        content_type: content_type.to_string(),
        title: readable.title.clone(),
        text: readable.text.clone(),
        markdown: readable.markdown.clone(),
        excerpt: readable.excerpt.clone(),
        meta: readable.meta.clone(),
        method,
        tables: extract::extract_tables(raw_html),
        structured_data: extract::extract_json_ld(raw_html),
        links: extract::extract_links(raw_html, final_url),
    }
}

/// Whether a readable result carries enough prose to be worth returning.
fn is_substantial(readable: &Readable) -> bool {
    if readable.word_count >= 60 {
        return true;
    }
    // A short page is still worth returning when it has a title and a few words, as
    // long as it is not obviously a wall.
    readable.word_count >= 25 && !readable.text.contains("Enable JavaScript")
}

/// Ask a reader service to render the page.
async fn read_with_reader_service(
    client: &WebClient,
    url: &str,
    options: &FetchOptions,
) -> Option<FetchedPage> {
    for (_name, base) in READER_SERVICES {
        let endpoint = format!("{base}{url}");
        let response = match client
            .get_with_headers(
                &endpoint,
                &[
                    ("User-Agent", crate::http::BROWSER_USER_AGENT),
                    ("X-Return-Format", "markdown"),
                ],
            )
            .await
        {
            Ok(response) => response,
            Err(_) => continue,
        };
        if response.status >= 400 {
            continue;
        }
        let body = response.text();
        if body.trim().is_empty() {
            continue;
        }
        let (title, content) = split_reader_output(&body);
        if extract::count_words(&content) < 20 {
            continue;
        }
        let text = extract::markdown_to_text(&content);
        let excerpt = extract::trim_to(&content, 400);
        return Some(FetchedPage {
            requested_url: url.to_string(),
            final_url: url.to_string(),
            status: response.status,
            content_type: "text/markdown".into(),
            title,
            text,
            markdown: content,
            excerpt,
            meta: extract::PageMeta::default(),
            method: ReadMethod::ReaderService,
            tables: Vec::new(),
            structured_data: Vec::new(),
            links: Vec::new(),
        });
    }
    let _ = options;
    None
}

/// Split a reader service's output into its title and its content.
///
/// The services answer with a small header — `Title:` and `URL Source:` — and then the
/// content, and the header is not part of the article.
pub fn split_reader_output(body: &str) -> (String, String) {
    let mut title = String::new();
    let mut content = String::new();
    let mut in_header = true;
    for line in body.lines() {
        let trimmed = line.trim();
        if in_header {
            if trimmed.is_empty() {
                in_header = false;
                continue;
            }
            if let Some(value) = trimmed.strip_prefix("Title: ") {
                title = value.trim().to_string();
                continue;
            }
            if trimmed.starts_with("URL Source:")
                || trimmed.starts_with("Published Time:")
                || trimmed.starts_with("Markdown Content:")
                || trimmed.starts_with("---")
            {
                if trimmed.starts_with("Markdown Content:") {
                    in_header = false;
                }
                continue;
            }
            if trimmed.starts_with("title:") || trimmed.starts_with("source:") {
                continue;
            }
        }
        content.push_str(line);
        content.push('\n');
    }
    if content.trim().is_empty() {
        content = body.to_string();
    }
    (title, content.trim().to_string())
}

/// Read a page with a browser-like agent, for the hosts that block unknown agents.
pub async fn fetch_with_browser_agent(
    client: &WebClient,
    url: &str,
) -> Result<FetchedPage, WebError> {
    let body = get_with_browser_agent(client, url)
        .await
        .map_err(WebError::Request)?;
    let readable = extract::readable(&body);
    Ok(page_from(
        url,
        url,
        200,
        "text/html",
        &readable,
        ReadMethod::Direct,
        &body,
    ))
}

/// Collect the links of a page, resolved against the page's URL.
pub fn links_of(page_html: &str, base_url: &str) -> Vec<String> {
    let root = html::parse(page_html);
    let mut out = Vec::new();
    for (href, _) in root.links() {
        if href.starts_with("http://") || href.starts_with("https://") {
            out.push(href);
            continue;
        }
        if href.starts_with("mailto:") || href.starts_with("javascript:") || href.starts_with('#') {
            continue;
        }
        if let Ok(base) = url::Url::parse(base_url) {
            if let Ok(joined) = base.join(&href) {
                out.push(joined.to_string());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_header_is_split_off() {
        let body =
            "Title: Example\nURL Source: https://example.com/\nMarkdown Content:\n\nThe text.";
        let (title, content) = split_reader_output(body);
        assert_eq!(title, "Example");
        assert!(content.contains("The text."));
        assert!(!content.contains("URL Source"));
    }

    #[test]
    fn a_substantial_page_is_kept() {
        let readable = Readable {
            word_count: 100,
            ..Readable::default()
        };
        assert!(is_substantial(&readable));
        let empty = Readable::default();
        assert!(!is_substantial(&empty));
    }

    #[test]
    fn links_are_resolved() {
        let links = links_of(
            "<a href='/a'>a</a><a href='https://x.test/b'>b</a>",
            "https://example.com/p",
        );
        assert!(links.contains(&"https://example.com/a".to_string()));
        assert!(links.contains(&"https://x.test/b".to_string()));
    }
}
