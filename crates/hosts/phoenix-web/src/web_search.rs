use serde::Deserialize;
use std::time::Duration;

use crate::http::WebClient;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SearchBackend {
    #[default]
    DuckDuckGo,
    Custom(String),
}

impl SearchBackend {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let raw = raw.trim();
        if raw.is_empty() || raw.eq_ignore_ascii_case("duckduckgo") {
            return Ok(SearchBackend::DuckDuckGo);
        }
        if let Some(url) = raw.strip_prefix("http://") {
            return Ok(SearchBackend::Custom(format!("http://{url}")));
        }
        if let Some(url) = raw.strip_prefix("https://") {
            return Ok(SearchBackend::Custom(format!("https://{url}")));
        }
        if raw.contains("://") {
            return Ok(SearchBackend::Custom(raw.to_string()));
        }
        Err(format!(
            "unknown web search backend `{raw}`; expected `duckduckgo` or an http(s) URL"
        ))
    }
}

#[derive(Debug, Deserialize)]
struct BackendResponse {
    #[serde(default)]
    results: Vec<BackendResult>,
}

#[derive(Debug, Deserialize)]
struct BackendResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    snippet: String,
}

pub async fn search(
    backend: &SearchBackend,
    query: &str,
    limit: usize,
) -> Result<Vec<SearchResult>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("the search query must not be empty".into());
    }
    if query.len() > 512 {
        return Err("the search query must be at most 512 bytes".into());
    }
    let limit = limit.clamp(1, 10);
    let config = crate::http::ClientConfig {
        timeout: Duration::from_secs(10),
        user_agent: "phoenix-web-search/1.0".into(),
        ..crate::http::ClientConfig::default()
    };
    let client = WebClient::with_config(config).map_err(|error| error.to_string())?;
    let results = match backend {
        SearchBackend::DuckDuckGo => search_duckduckgo(client, query, limit).await?,
        SearchBackend::Custom(url) => search_custom(&client, url, query, limit).await?,
    };
    Ok(filter_safe_results(results, limit))
}

fn filter_safe_results(results: Vec<SearchResult>, limit: usize) -> Vec<SearchResult> {
    results
        .into_iter()
        .filter(|result| crate::http::guard::check_url(&result.url).is_ok())
        .take(limit)
        .collect()
}

/// A URL safe to show in an error: only the scheme and the host survive.
///
/// Userinfo, the path and the query string are all places a search backend
/// key can ride, so none of them is kept; the host is the useful diagnostic.
fn display_url(url: &url::Url) -> String {
    let host = url.host_str().unwrap_or_default();
    let port = url
        .port()
        .map_or_else(String::new, |port| format!(":{port}"));
    format!("{}://{host}{port}", url.scheme())
}

/// Rewrites every URL in `text` to its credential-free form.
///
/// A `reqwest::Error`'s `Display` quotes the request URL, and a configured
/// search backend URL may carry a key in its userinfo or query string. Every
/// URL-shaped run is parsed and rebuilt without those parts; a run that does
/// not parse is replaced rather than echoed.
fn scrub_urls(text: &str) -> String {
    const TERMINATORS: &[char] = &[
        ' ', '\t', '\r', '\n', '(', ')', '"', '\'', '<', '>', '{', '}', ',',
    ];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let next = ["https://", "http://"]
            .iter()
            .filter_map(|scheme| rest.find(scheme))
            .min();
        let Some(start) = next else {
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..start]);
        let candidate = &rest[start..];
        let end = match candidate.find(TERMINATORS) {
            Some(end) => end,
            None => candidate.len(),
        };
        match url::Url::parse(&candidate[..end]) {
            Ok(url) if url.host_str().is_some() => out.push_str(&display_url(&url)),
            _ => out.push_str("[url]"),
        }
        rest = &candidate[end..];
    }
}

async fn search_duckduckgo(
    client: WebClient,
    query: &str,
    limit: usize,
) -> Result<Vec<SearchResult>, String> {
    let options = crate::search::SearchOptions {
        limit,
        providers: Some(vec![crate::search::ProviderId::DuckDuckGoHtml]),
        ..crate::search::SearchOptions::default()
    };
    let engine = crate::search::SearchEngine::new(client);
    let report = engine.search(query, &options).await;
    if report.hits.is_empty() && !report.failures.is_empty() {
        return Err(report.failures[0].1.clone());
    }
    Ok(report
        .hits
        .into_iter()
        .map(|hit| SearchResult {
            title: hit.title,
            url: hit.url,
            snippet: hit.snippet,
        })
        .collect())
}

#[cfg(test)]
fn parse_duckduckgo_html(body: &str, limit: usize) -> Vec<SearchResult> {
    let mut results = Vec::new();
    let mut current = String::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(start) = trimmed.find("result__a") {
            if let Some(url_start) = trimmed[start..].find("href=\"") {
                let rest = &trimmed[start + url_start + 6..];
                if let Some(end) = rest.find('"') {
                    current = decode_html_entities(&rest[..end]);
                }
            }
        } else if trimmed.contains("result__snippet") {
            if let Some(start) = trimmed.find('>') {
                let rest = &trimmed[start + 1..];
                let end = rest.find('<').unwrap_or(rest.len());
                let snippet = decode_html_entities(&rest[..end]);
                if !current.is_empty() {
                    results.push(SearchResult {
                        title: current.clone(),
                        url: current.clone(),
                        snippet,
                    });
                    current.clear();
                    if results.len() >= limit {
                        break;
                    }
                }
            }
        }
    }
    results
}

#[cfg(test)]
fn decode_html_entities(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .trim()
        .to_string()
}

async fn search_custom(
    client: &WebClient,
    url: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<SearchResult>, String> {
    let mut endpoint = url::Url::parse(url)
        .map_err(|error| format!("the search backend URL is invalid: {error}"))?;
    endpoint.query_pairs_mut().append_pair("q", query);
    let response = client.get(endpoint.as_str()).await.map_err(|error| {
        format!(
            "the search request failed: {}",
            scrub_urls(&error.to_string())
        )
    })?;
    if !(200..300).contains(&response.status) {
        return Err(format!(
            "the search backend answered with status {}",
            response.status
        ));
    }
    let parsed: BackendResponse = response
        .json()
        .map_err(|error| format!("cannot read the search response: {error}"))?;
    Ok(parsed
        .results
        .into_iter()
        .take(limit)
        .map(|result| SearchResult {
            title: result.title,
            url: result.url,
            snippet: result.snippet,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backends_parse_and_reject_unknown_names() {
        assert_eq!(SearchBackend::parse("").unwrap(), SearchBackend::DuckDuckGo);
        assert_eq!(
            SearchBackend::parse("duckduckgo").unwrap(),
            SearchBackend::DuckDuckGo
        );
        assert_eq!(
            SearchBackend::parse("https://search.example/api").unwrap(),
            SearchBackend::Custom("https://search.example/api".into())
        );
        assert!(SearchBackend::parse("nonsense").is_err());
    }

    #[test]
    fn a_backend_url_credential_is_scrubbed_from_errors() {
        let message = "the search request failed: error sending request for url \
                       (https://user:sk-test-123@search.example/api?q=rust&key=sk-test-123)";
        let scrubbed = scrub_urls(message);
        assert!(!scrubbed.contains("sk-test-123"), "{scrubbed}");
        assert!(scrubbed.contains("https://search.example"), "{scrubbed}");
        assert!(scrubbed.contains("error sending request"), "{scrubbed}");
    }

    #[test]
    fn a_query_is_never_kept_even_without_a_known_credential() {
        let scrubbed = scrub_urls("see https://example.com/research?page=2 for details");
        assert!(scrubbed.contains("https://example.com"), "{scrubbed}");
        assert!(!scrubbed.contains("page=2"), "{scrubbed}");
        assert!(scrubbed.contains("for details"), "{scrubbed}");
    }

    #[test]
    fn an_unparseable_url_run_is_replaced_not_echoed() {
        let scrubbed = scrub_urls("broken https://user:sk-test-123@[oops here");
        assert!(!scrubbed.contains("sk-test-123"), "{scrubbed}");
        assert!(scrubbed.contains("[url]"), "{scrubbed}");
    }

    #[test]
    fn the_html_answer_is_parsed_into_results() {
        let body = r#"
            <a class="result__a" href="https://example.com/a?x=1&amp;y=2">Title A</a>
            <a class="result__snippet">Snippet &amp; text</a>
            <a class="result__a" href="https://example.com/b">Title B</a>
            <a class="result__snippet">Second</a>
        "#;
        let results = parse_duckduckgo_html(body, 10);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].url, "https://example.com/a?x=1&y=2");
        assert_eq!(results[0].snippet, "Snippet & text");
        assert_eq!(results[1].url, "https://example.com/b");
    }

    #[test]
    fn the_result_limit_is_respected() {
        let body = r#"
            <a class="result__a" href="https://example.com/a">A</a>
            <a class="result__snippet">one</a>
            <a class="result__a" href="https://example.com/b">B</a>
            <a class="result__snippet">two</a>
        "#;
        assert_eq!(parse_duckduckgo_html(body, 1).len(), 1);
    }

    #[tokio::test]
    async fn private_custom_search_backend_is_blocked_before_connecting() {
        let backend = SearchBackend::Custom("http://127.1:11434/search".into());
        let error = search(&backend, "query", 3)
            .await
            .expect_err("a private configured destination must be refused");

        assert!(error.contains("private"));
    }

    #[test]
    fn unsafe_result_destinations_are_not_returned_as_citations() {
        let results = vec![
            SearchResult {
                title: "safe".into(),
                url: "https://example.com/research".into(),
                snippet: "safe result".into(),
            },
            SearchResult {
                title: "script".into(),
                url: "javascript:alert(1)".into(),
                snippet: "unsafe scheme".into(),
            },
            SearchResult {
                title: "private".into(),
                url: "http://2130706433/admin".into(),
                snippet: "obfuscated loopback".into(),
            },
            SearchResult {
                title: "secret".into(),
                url: "https://example.com/?token=secret".into(),
                snippet: "credential-bearing URL".into(),
            },
        ];

        let filtered = filter_safe_results(results, 10);

        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].url, "https://example.com/research");
    }
}
