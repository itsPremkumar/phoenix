//! Web search: a bounded, policy-gated search tool.
//!
//! The default backend is keyless (DuckDuckGo's HTML endpoint); an operator can point the
//! tool at any endpoint that returns the same JSON shape. Results are trimmed to a small
//! number of snippets so a search can never flood the context window.

use serde::Deserialize;
use std::time::Duration;

use crate::http::WebClient;

/// One search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

/// A search backend.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SearchBackend {
    /// DuckDuckGo's HTML endpoint (no key required).
    #[default]
    DuckDuckGo,
    /// A custom endpoint that returns the `{"results": [...]}` JSON shape.
    Custom(String),
}

impl SearchBackend {
    /// Parse the configured backend name.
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

/// The response shape a custom backend must return.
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

/// Run a search and return at most `limit` results.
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
    let mut config = crate::http::ClientConfig::default();
    config.timeout = Duration::from_secs(10);
    config.user_agent = "phoenix-web-search/1.0".into();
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

/// Thin delegation to the canonical search engine (`crate::search`).
async fn search_duckduckgo(
    client: WebClient,
    query: &str,
    limit: usize,
) -> Result<Vec<SearchResult>, String> {
    let mut options = crate::search::SearchOptions::default();
    options.limit = limit;
    options.providers = Some(vec![crate::search::ProviderId::DuckDuckGoHtml]);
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

/// Extract the result links and snippets from DuckDuckGo's HTML answer.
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

/// Decode the handful of HTML entities a search answer can contain.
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
    let response = client
        .get(endpoint.as_str())
        .await
        .map_err(|error| format!("the search request failed: {error}"))?;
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
