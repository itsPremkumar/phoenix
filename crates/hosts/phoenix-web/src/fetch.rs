use std::time::Duration;

use crate::extract::{self, Readable};
use crate::html;
use crate::http::{WebClient, WebError};
use crate::search::providers::get_with_browser_agent;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchOptions {
    pub max_bytes: usize,
    pub timeout: Duration,
    pub allow_reader_services: bool,
    pub allow_browser: bool,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadMethod {
    Direct,
    ReaderService,
    Browser,
}

impl ReadMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            ReadMethod::Direct => "direct",
            ReadMethod::ReaderService => "reader_service",
            ReadMethod::Browser => "browser",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedPage {
    pub requested_url: String,
    pub final_url: String,
    pub status: u16,
    pub content_type: String,
    pub title: String,
    pub text: String,
    pub markdown: String,
    pub excerpt: String,
    pub meta: extract::PageMeta,
    pub method: ReadMethod,
    pub tables: Vec<extract::Table>,
    pub structured_data: Vec<serde_json::Value>,
    pub links: Vec<(String, String)>,
}

impl FetchedPage {
    pub fn word_count(&self) -> usize {
        extract::count_words(&self.text)
    }
}

const READER_SERVICES: &[(&str, &str)] = &[
    ("jina", "https://r.jina.ai/"),
    ("markdown_new", "https://markdown.new/"),
    ("defuddle", "https://defuddle.md/"),
];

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

    if options.allow_reader_services {
        if let Some(page) = read_with_reader_service(client, url, options).await {
            return Ok(page);
        }
    }

    #[cfg(feature = "browser")]
    if options.allow_browser {
        if let Ok(Some(page)) = crate::browser::render(client, url, options).await {
            return Ok(page);
        }
    }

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

async fn robots_allow(client: &WebClient, url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let path = parsed.path().to_string();
    let rules = crate::robots::fetch_robots(client, url, crate::http::DEFAULT_USER_AGENT).await;
    rules.is_allowed(&path, crate::http::DEFAULT_USER_AGENT)
}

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

fn is_substantial(readable: &Readable) -> bool {
    if readable.word_count >= 60 {
        return true;
    }
    readable.word_count >= 25 && !readable.text.contains("Enable JavaScript")
}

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
