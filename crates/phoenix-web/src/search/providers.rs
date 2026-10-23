//! The catalogue of keyless search backends.
//!
//! Every backend here answers without an API key. That is a hard constraint, not a
//! preference: a tool that needs a key is a tool an operator cannot use until they go
//! and sign up for something, and the whole point of this crate is that the live web is
//! reachable out of the box.
//!
//! What that constraint costs is paid for in three ways, and each is handled here:
//!
//! * **Rate limits.** The client spaces requests per host and backs off on failure.
//! * **Bot walls.** The HTML backends detect the challenge pages the engines serve and
//!   report them as failures rather than parsing a wall as if it were results.
//! * **Format drift.** Every backend is written against the shape the service documents,
//!   and every backend degrades to an empty result rather than to a panic.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::feeds;
use crate::html;
use crate::http::{decode_query_value, encode_query_value, WebClient, BROWSER_USER_AGENT};
use crate::search::{ProviderId, ProviderKind, SearchContext, SearchHit, SearchProvider};

/// The built-in backends, in tier order.
pub fn built_in() -> Vec<Arc<dyn SearchProvider>> {
    vec![
        Arc::new(Mwmbl),
        Arc::new(Marginalia),
        Arc::new(Wiby),
        Arc::new(DuckDuckGoInstant),
        Arc::new(Wikipedia),
        Arc::new(HackerNews),
        Arc::new(StackExchange),
        Arc::new(GitHub),
        Arc::new(GitLab),
        Arc::new(OpenAlex),
        Arc::new(Crossref),
        Arc::new(Arxiv),
        Arc::new(EuropePmc),
        Arc::new(SemanticScholar),
        Arc::new(BingRss),
        Arc::new(GoogleNews),
        Arc::new(BingNews),
        Arc::new(HackerNewsRss),
        Arc::new(RedditRss),
        Arc::new(DuckDuckGoHtml),
        Arc::new(DuckDuckGoLite),
        Arc::new(Mojeek),
        Arc::new(BraveHtml),
        Arc::new(Searxng),
    ]
}

/// A community-run index with a JSON API.
pub struct Mwmbl;

#[async_trait]
impl SearchProvider for Mwmbl {
    fn id(&self) -> ProviderId {
        ProviderId::Mwmbl
    }
    fn label(&self) -> &'static str {
        "Mwmbl"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::General
    }
    fn description(&self) -> &'static str {
        "A non-profit index of the web with a JSON API and no key."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://api.mwmbl.org/search/?s={}",
            encode_query_value(query)
        );
        let body = context
            .client
            .get_text(&url)
            .await
            .map_err(|e| e.to_string())?;
        let parsed: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let Some(items) = parsed.as_array() else {
            return Ok(Vec::new());
        };
        let mut hits = Vec::new();
        for (rank, item) in items.iter().take(limit).enumerate() {
            let Some(url) = item.get("url").and_then(Value::as_str) else {
                continue;
            };
            hits.push(SearchHit {
                title: join_fragments(item.get("title")),
                url: url.to_string(),
                snippet: join_fragments(item.get("extract")),
                provider: ProviderId::Mwmbl,
                rank,
            });
        }
        Ok(hits)
    }
}

/// An independent index for technical and personal pages.
pub struct Marginalia;

#[async_trait]
impl SearchProvider for Marginalia {
    fn id(&self) -> ProviderId {
        ProviderId::Marginalia
    }
    fn label(&self) -> &'static str {
        "Marginalia"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::General
    }
    fn description(&self) -> &'static str {
        "An independent index that favours small, personal and technical pages."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        // The public endpoint takes the query in the path and rejects a long one.
        let trimmed: Vec<&str> = query.split_whitespace().take(12).collect();
        let path = trimmed.join(" ");
        let url = format!(
            "https://api.marginalia.nu/public/search/{}",
            encode_query_value(&path)
        );
        let body = context
            .client
            .get_with_headers(&url, &[("User-Agent", BROWSER_USER_AGENT)])
            .await
            .map_err(|e| e.to_string())?
            .text();
        let parsed: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let Some(items) = parsed.get("results").and_then(Value::as_array) else {
            return Ok(Vec::new());
        };
        let mut hits = Vec::new();
        for (rank, item) in items.iter().take(limit).enumerate() {
            let Some(url) = item.get("url").and_then(Value::as_str) else {
                continue;
            };
            hits.push(SearchHit {
                title: item
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                url: url.to_string(),
                snippet: item
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                provider: ProviderId::Marginalia,
                rank,
            });
        }
        Ok(hits)
    }
}

/// A small index of the independent web.
pub struct Wiby;

#[async_trait]
impl SearchProvider for Wiby {
    fn id(&self) -> ProviderId {
        ProviderId::Wiby
    }
    fn label(&self) -> &'static str {
        "Wiby"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::General
    }
    fn description(&self) -> &'static str {
        "A tiny index of the older, personal web."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!("https://wiby.me/json/?q={}", encode_query_value(query));
        let body = context
            .client
            .get_text(&url)
            .await
            .map_err(|e| e.to_string())?;
        let parsed: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let Some(items) = parsed.as_array() else {
            return Ok(Vec::new());
        };
        let mut hits = Vec::new();
        for (rank, item) in items.iter().take(limit).enumerate() {
            let Some(url) = item
                .get("URL")
                .or_else(|| item.get("url"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            hits.push(SearchHit {
                title: item
                    .get("Title")
                    .or_else(|| item.get("title"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                url: url.to_string(),
                snippet: item
                    .get("Description")
                    .or_else(|| item.get("Snippet"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                provider: ProviderId::Wiby,
                rank,
            });
        }
        Ok(hits)
    }
}

/// DuckDuckGo's instant answer API.
pub struct DuckDuckGoInstant;

#[async_trait]
impl SearchProvider for DuckDuckGoInstant {
    fn id(&self) -> ProviderId {
        ProviderId::DuckDuckGoInstant
    }
    fn label(&self) -> &'static str {
        "DuckDuckGo instant answers"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Reference
    }
    fn description(&self) -> &'static str {
        "Definitions, entities and related topics for a name or a term."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://api.duckduckgo.com/?q={}&format=json&no_html=1&skip_disambig=1",
            encode_query_value(query)
        );
        let body = context
            .client
            .get_text(&url)
            .await
            .map_err(|e| e.to_string())?;
        let parsed: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let mut hits = Vec::new();
        if let Some(abstract_text) = parsed.get("AbstractText").and_then(Value::as_str) {
            if !abstract_text.trim().is_empty() {
                let url = parsed
                    .get("AbstractURL")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let heading = parsed
                    .get("Heading")
                    .and_then(Value::as_str)
                    .unwrap_or(query)
                    .to_string();
                hits.push(SearchHit {
                    title: heading,
                    url,
                    snippet: abstract_text.to_string(),
                    provider: ProviderId::DuckDuckGoInstant,
                    rank: 0,
                });
            }
        }
        let mut rank = hits.len();
        if let Some(topics) = parsed.get("RelatedTopics").and_then(Value::as_array) {
            for topic in topics {
                if hits.len() >= limit {
                    break;
                }
                let text = topic
                    .get("Text")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let url = topic
                    .get("FirstURL")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if text.trim().is_empty() || url.is_empty() {
                    continue;
                }
                if url.starts_with("https://duckduckgo.com/c/") {
                    continue;
                }
                hits.push(SearchHit {
                    title: text.split(" - ").next().unwrap_or(text).to_string(),
                    url: url.to_string(),
                    snippet: text.to_string(),
                    provider: ProviderId::DuckDuckGoInstant,
                    rank,
                });
                rank += 1;
            }
        }
        Ok(hits)
    }
}

/// The encyclopaedia.
pub struct Wikipedia;

#[async_trait]
impl SearchProvider for Wikipedia {
    fn id(&self) -> ProviderId {
        ProviderId::Wikipedia
    }
    fn label(&self) -> &'static str {
        "Wikipedia"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Reference
    }
    fn description(&self) -> &'static str {
        "Encyclopaedia articles, with the page summary as the excerpt."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://en.wikipedia.org/w/api.php?action=query&list=search&srsearch={}&srlimit={}&format=json&origin=*",
            encode_query_value(query),
            limit.min(20)
        );
        let body = context
            .client
            .get_text(&url)
            .await
            .map_err(|e| e.to_string())?;
        let parsed: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let Some(items) = parsed
            .get("query")
            .and_then(|query| query.get("search"))
            .and_then(Value::as_array)
        else {
            return Ok(Vec::new());
        };
        let mut hits = Vec::new();
        for (rank, item) in items.iter().take(limit).enumerate() {
            let title = item
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if title.is_empty() {
                continue;
            }
            let snippet = strip_html(
                item.get("snippet")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            );
            hits.push(SearchHit {
                title: title.to_string(),
                url: format!(
                    "https://en.wikipedia.org/wiki/{}",
                    encode_query_value(&title.replace(' ', "_"))
                ),
                snippet,
                provider: ProviderId::Wikipedia,
                rank,
            });
        }
        Ok(hits)
    }
}

/// The link aggregator and its comment archive.
pub struct HackerNews;

#[async_trait]
impl SearchProvider for HackerNews {
    fn id(&self) -> ProviderId {
        ProviderId::HackerNews
    }
    fn label(&self) -> &'static str {
        "Hacker News"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Community
    }
    fn description(&self) -> &'static str {
        "Stories, discussions and comments from the technology front page."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://hn.algolia.com/api/v1/search?query={}&tags=story&hitsPerPage={}",
            encode_query_value(query),
            limit.min(30)
        );
        let body = context
            .client
            .get_text(&url)
            .await
            .map_err(|e| e.to_string())?;
        let parsed: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let Some(items) = parsed.get("hits").and_then(Value::as_array) else {
            return Ok(Vec::new());
        };
        let mut hits = Vec::new();
        for (rank, item) in items.iter().take(limit).enumerate() {
            let title = item
                .get("title")
                .or_else(|| item.get("story_title"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            if title.is_empty() {
                continue;
            }
            let url = item
                .get("url")
                .or_else(|| item.get("story_url"))
                .and_then(Value::as_str)
                .map(|value| value.to_string())
                .unwrap_or_else(|| {
                    let id = item
                        .get("objectID")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    format!("https://news.ycombinator.com/item?id={id}")
                });
            let snippet = item
                .get("story_text")
                .or_else(|| item.get("comment_text"))
                .and_then(Value::as_str)
                .map(strip_html)
                .unwrap_or_default();
            hits.push(SearchHit {
                title: title.to_string(),
                url,
                snippet,
                provider: ProviderId::HackerNews,
                rank,
            });
        }
        Ok(hits)
    }
}

/// The question-and-answer network.
pub struct StackExchange;

#[async_trait]
impl SearchProvider for StackExchange {
    fn id(&self) -> ProviderId {
        ProviderId::StackExchange
    }
    fn label(&self) -> &'static str {
        "Stack Exchange"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Community
    }
    fn description(&self) -> &'static str {
        "Questions and answers from the programming question network."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://api.stackexchange.com/2.3/search/advanced?q={}&order=desc&sort=relevance&site=stackoverflow&pagesize={}",
            encode_query_value(query),
            limit.min(30)
        );
        let body = context
            .client
            .get_text(&url)
            .await
            .map_err(|e| e.to_string())?;
        let parsed: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let Some(items) = parsed.get("items").and_then(Value::as_array) else {
            return Ok(Vec::new());
        };
        let mut hits = Vec::new();
        for (rank, item) in items.iter().take(limit).enumerate() {
            let title = item
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if title.is_empty() {
                continue;
            }
            let link = item.get("link").and_then(Value::as_str).unwrap_or_default();
            hits.push(SearchHit {
                title: strip_html(title),
                url: link.to_string(),
                snippet: strip_html(
                    item.get("body_markdown")
                        .or_else(|| item.get("body"))
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                ),
                provider: ProviderId::StackExchange,
                rank,
            });
        }
        Ok(hits)
    }
}

/// The code host.
pub struct GitHub;

#[async_trait]
impl SearchProvider for GitHub {
    fn id(&self) -> ProviderId {
        ProviderId::GitHub
    }
    fn label(&self) -> &'static str {
        "GitHub"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Code
    }
    fn description(&self) -> &'static str {
        "Repositories, with their description and language."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://api.github.com/search/repositories?q={}&per_page={}",
            encode_query_value(query),
            limit.min(20)
        );
        let body = context
            .client
            .get_with_headers(
                &url,
                &[
                    ("User-Agent", BROWSER_USER_AGENT),
                    ("Accept", "application/vnd.github+json"),
                ],
            )
            .await
            .map_err(|e| e.to_string())?
            .text();
        let parsed: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let Some(items) = parsed.get("items").and_then(Value::as_array) else {
            return Ok(Vec::new());
        };
        let mut hits = Vec::new();
        for (rank, item) in items.iter().take(limit).enumerate() {
            let full_name = item
                .get("full_name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if full_name.is_empty() {
                continue;
            }
            let mut snippet = item
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if let Some(language) = item.get("language").and_then(Value::as_str) {
                snippet.push_str(&format!(" [{language}]"));
            }
            hits.push(SearchHit {
                title: full_name.to_string(),
                url: item
                    .get("html_url")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                snippet,
                provider: ProviderId::GitHub,
                rank,
            });
        }
        Ok(hits)
    }
}

/// The other code host.
pub struct GitLab;

#[async_trait]
impl SearchProvider for GitLab {
    fn id(&self) -> ProviderId {
        ProviderId::GitLab
    }
    fn label(&self) -> &'static str {
        "GitLab"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Code
    }
    fn description(&self) -> &'static str {
        "Public projects from the other code host."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://gitlab.com/api/v4/projects?search={}&per_page={}&simple=true",
            encode_query_value(query),
            limit.min(20)
        );
        let body = context
            .client
            .get_text(&url)
            .await
            .map_err(|e| e.to_string())?;
        let parsed: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let Some(items) = parsed.as_array() else {
            return Ok(Vec::new());
        };
        let mut hits = Vec::new();
        for (rank, item) in items.iter().take(limit).enumerate() {
            let path = item
                .get("path_with_namespace")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if path.is_empty() {
                continue;
            }
            hits.push(SearchHit {
                title: path.to_string(),
                url: item
                    .get("web_url")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                snippet: item
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                provider: ProviderId::GitLab,
                rank,
            });
        }
        Ok(hits)
    }
}

/// The open scholarly index.
pub struct OpenAlex;

#[async_trait]
impl SearchProvider for OpenAlex {
    fn id(&self) -> ProviderId {
        ProviderId::OpenAlex
    }
    fn label(&self) -> &'static str {
        "OpenAlex"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Academic
    }
    fn description(&self) -> &'static str {
        "An open catalogue of scholarly works, authors and institutions."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://api.openalex.org/works?search={}&per_page={}",
            encode_query_value(query),
            limit.min(25)
        );
        let body = context
            .client
            .get_text(&url)
            .await
            .map_err(|e| e.to_string())?;
        let parsed: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let Some(items) = parsed.get("results").and_then(Value::as_array) else {
            return Ok(Vec::new());
        };
        let mut hits = Vec::new();
        for (rank, item) in items.iter().take(limit).enumerate() {
            let title = item
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if title.is_empty() {
                continue;
            }
            let year = item
                .get("publication_year")
                .and_then(Value::as_u64)
                .map(|year| year.to_string())
                .unwrap_or_default();
            let venue = item
                .get("primary_location")
                .and_then(|location| location.get("source"))
                .and_then(|source| source.get("display_name"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let mut snippet = String::new();
            if !venue.is_empty() {
                snippet.push_str(&venue);
            }
            if !year.is_empty() {
                if !snippet.is_empty() {
                    snippet.push_str(", ");
                }
                snippet.push_str(&year);
            }
            hits.push(SearchHit {
                title: title.to_string(),
                url: item
                    .get("doi")
                    .and_then(Value::as_str)
                    .map(|doi| format!("https://doi.org/{doi}"))
                    .or_else(|| {
                        item.get("id")
                            .and_then(Value::as_str)
                            .map(|id| id.to_string())
                    })
                    .unwrap_or_default(),
                snippet,
                provider: ProviderId::OpenAlex,
                rank,
            });
        }
        Ok(hits)
    }
}

/// The DOI registration agency.
pub struct Crossref;

#[async_trait]
impl SearchProvider for Crossref {
    fn id(&self) -> ProviderId {
        ProviderId::Crossref
    }
    fn label(&self) -> &'static str {
        "Crossref"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Academic
    }
    fn description(&self) -> &'static str {
        "Registered scholarly works, by DOI."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://api.crossref.org/works?query={}&rows={}&select=DOI,title,container-title,issued",
            encode_query_value(query),
            limit.min(20)
        );
        let body = context
            .client
            .get_text(&url)
            .await
            .map_err(|e| e.to_string())?;
        let parsed: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let Some(items) = parsed
            .get("message")
            .and_then(|message| message.get("items"))
            .and_then(Value::as_array)
        else {
            return Ok(Vec::new());
        };
        let mut hits = Vec::new();
        for (rank, item) in items.iter().take(limit).enumerate() {
            let title = item
                .get("title")
                .and_then(Value::as_array)
                .and_then(|titles| titles.first())
                .and_then(Value::as_str)
                .unwrap_or_default();
            if title.is_empty() {
                continue;
            }
            let container = item
                .get("container-title")
                .and_then(Value::as_array)
                .and_then(|titles| titles.first())
                .and_then(Value::as_str)
                .unwrap_or_default();
            let doi = item.get("DOI").and_then(Value::as_str).unwrap_or_default();
            hits.push(SearchHit {
                title: title.to_string(),
                url: if doi.is_empty() {
                    String::new()
                } else {
                    format!("https://doi.org/{doi}")
                },
                snippet: container.to_string(),
                provider: ProviderId::Crossref,
                rank,
            });
        }
        Ok(hits)
    }
}

/// The preprint archive.
pub struct Arxiv;

#[async_trait]
impl SearchProvider for Arxiv {
    fn id(&self) -> ProviderId {
        ProviderId::Arxiv
    }
    fn label(&self) -> &'static str {
        "arXiv"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Academic
    }
    fn description(&self) -> &'static str {
        "Preprints from the physics, mathematics and computer science archives."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "http://export.arxiv.org/api/query?search_query=all:{}&start=0&max_results={}",
            encode_query_value(query),
            limit.min(20)
        );
        let body = context
            .client
            .get_text(&url)
            .await
            .map_err(|e| e.to_string())?;
        let feed = feeds::parse(body.as_bytes()).map_err(|e| e.to_string())?;
        let mut hits = Vec::new();
        for (rank, entry) in feed.entries.iter().take(limit).enumerate() {
            if entry.title.is_empty() {
                continue;
            }
            hits.push(SearchHit {
                title: entry.title.clone(),
                url: entry.link.clone(),
                snippet: strip_html(&entry.summary),
                provider: ProviderId::Arxiv,
                rank,
            });
        }
        Ok(hits)
    }
}

/// The biomedical literature index.
pub struct EuropePmc;

#[async_trait]
impl SearchProvider for EuropePmc {
    fn id(&self) -> ProviderId {
        ProviderId::EuropePmc
    }
    fn label(&self) -> &'static str {
        "Europe PMC"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Academic
    }
    fn description(&self) -> &'static str {
        "Biomedical literature, preprints and patents with abstracts."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://www.ebi.ac.uk/europepmc/webservices/rest/search?query={}&format=json&pageSize={}&resultType=core",
            encode_query_value(query),
            limit.min(25)
        );
        let body = context
            .client
            .get_text(&url)
            .await
            .map_err(|e| e.to_string())?;
        let parsed: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let Some(items) = parsed
            .get("resultList")
            .and_then(|list| list.get("result"))
            .and_then(Value::as_array)
        else {
            return Ok(Vec::new());
        };
        let mut hits = Vec::new();
        for (rank, item) in items.iter().take(limit).enumerate() {
            let title = item
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if title.is_empty() {
                continue;
            }
            let identifier = item.get("id").and_then(Value::as_str).unwrap_or_default();
            let source = item
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let url = if source.eq_ignore_ascii_case("MED") {
                format!("https://pubmed.ncbi.nlm.nih.gov/{identifier}/")
            } else if source.eq_ignore_ascii_case("PMC") {
                format!("https://europepmc.org/article/PMC/{identifier}")
            } else {
                format!("https://europepmc.org/article/{source}/{identifier}")
            };
            hits.push(SearchHit {
                title: title.to_string(),
                url,
                snippet: strip_html(
                    item.get("abstractText")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                ),
                provider: ProviderId::EuropePmc,
                rank,
            });
        }
        Ok(hits)
    }
}

/// The academic graph.
pub struct SemanticScholar;

#[async_trait]
impl SearchProvider for SemanticScholar {
    fn id(&self) -> ProviderId {
        ProviderId::SemanticScholar
    }
    fn label(&self) -> &'static str {
        "Semantic Scholar"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Academic
    }
    fn description(&self) -> &'static str {
        "Papers with their citation graph and abstracts."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://api.semanticscholar.org/graph/v1/paper/search?query={}&limit={}&fields=title,url,abstract,year,externalIds",
            encode_query_value(query),
            limit.min(20)
        );
        let body = context
            .client
            .get_text(&url)
            .await
            .map_err(|e| e.to_string())?;
        let parsed: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let Some(items) = parsed.get("data").and_then(Value::as_array) else {
            return Ok(Vec::new());
        };
        let mut hits = Vec::new();
        for (rank, item) in items.iter().take(limit).enumerate() {
            let title = item
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if title.is_empty() {
                continue;
            }
            let doi = item
                .get("externalIds")
                .and_then(|ids| ids.get("DOI"))
                .and_then(Value::as_str);
            let url = item
                .get("url")
                .and_then(Value::as_str)
                .map(|value| value.to_string())
                .or_else(|| doi.map(|doi| format!("https://doi.org/{doi}")))
                .unwrap_or_default();
            hits.push(SearchHit {
                title: title.to_string(),
                url,
                snippet: item
                    .get("abstract")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                provider: ProviderId::SemanticScholar,
                rank,
            });
        }
        Ok(hits)
    }
}

/// A search engine's own RSS output.
pub struct BingRss;

#[async_trait]
impl SearchProvider for BingRss {
    fn id(&self) -> ProviderId {
        ProviderId::BingRss
    }
    fn label(&self) -> &'static str {
        "Bing (RSS)"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::General
    }
    fn tier(&self) -> u8 {
        2
    }
    fn description(&self) -> &'static str {
        "The search engine's published RSS output, which is the format it supports."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://www.bing.com/search?q={}&format=rss&count={}&mkt=en-US",
            encode_query_value(query),
            limit.min(30)
        );
        let body = context
            .client
            .get_with_headers(&url, &[("User-Agent", BROWSER_USER_AGENT)])
            .await
            .map_err(|e| e.to_string())?
            .text();
        let feed = feeds::parse(body.as_bytes()).map_err(|e| e.to_string())?;
        Ok(feed
            .entries
            .iter()
            .take(limit)
            .enumerate()
            .map(|(rank, entry)| SearchHit {
                title: entry.title.clone(),
                url: entry.link.clone(),
                snippet: strip_html(&entry.summary),
                provider: ProviderId::BingRss,
                rank,
            })
            .collect())
    }
}

/// The news aggregator's RSS output.
pub struct GoogleNews;

#[async_trait]
impl SearchProvider for GoogleNews {
    fn id(&self) -> ProviderId {
        ProviderId::GoogleNews
    }
    fn label(&self) -> &'static str {
        "Google News (RSS)"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::News
    }
    fn tier(&self) -> u8 {
        2
    }
    fn description(&self) -> &'static str {
        "News stories, as the news aggregator publishes them."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://news.google.com/rss/search?q={}&hl=en-US&gl=US&ceid=US:en",
            encode_query_value(query)
        );
        let body = context
            .client
            .get_text(&url)
            .await
            .map_err(|e| e.to_string())?;
        let feed = feeds::parse(body.as_bytes()).map_err(|e| e.to_string())?;
        Ok(feed
            .entries
            .iter()
            .take(limit)
            .enumerate()
            .map(|(rank, entry)| SearchHit {
                title: entry.title.clone(),
                url: entry.link.clone(),
                snippet: strip_html(&entry.summary),
                provider: ProviderId::GoogleNews,
                rank,
            })
            .collect())
    }
}

/// A news engine's RSS output.
pub struct BingNews;

#[async_trait]
impl SearchProvider for BingNews {
    fn id(&self) -> ProviderId {
        ProviderId::BingNews
    }
    fn label(&self) -> &'static str {
        "Bing News (RSS)"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::News
    }
    fn tier(&self) -> u8 {
        2
    }
    fn description(&self) -> &'static str {
        "News stories from the news engine's feed."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://www.bing.com/news/search?q={}&format=RSS",
            encode_query_value(query)
        );
        let body = context
            .client
            .get_with_headers(&url, &[("User-Agent", BROWSER_USER_AGENT)])
            .await
            .map_err(|e| e.to_string())?
            .text();
        let feed = feeds::parse(body.as_bytes()).map_err(|e| e.to_string())?;
        Ok(feed
            .entries
            .iter()
            .take(limit)
            .enumerate()
            .map(|(rank, entry)| SearchHit {
                title: entry.title.clone(),
                url: entry.link.clone(),
                snippet: strip_html(&entry.summary),
                provider: ProviderId::BingNews,
                rank,
            })
            .collect())
    }
}

/// The link aggregator's RSS output.
pub struct HackerNewsRss;

#[async_trait]
impl SearchProvider for HackerNewsRss {
    fn id(&self) -> ProviderId {
        ProviderId::HackerNewsRss
    }
    fn label(&self) -> &'static str {
        "Hacker News (RSS)"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Community
    }
    fn tier(&self) -> u8 {
        2
    }
    fn description(&self) -> &'static str {
        "The front page's stories, as a feed."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!("https://hnrss.org/newest?q={}", encode_query_value(query));
        let body = context
            .client
            .get_text(&url)
            .await
            .map_err(|e| e.to_string())?;
        let feed = feeds::parse(body.as_bytes()).map_err(|e| e.to_string())?;
        Ok(feed
            .entries
            .iter()
            .take(limit)
            .enumerate()
            .map(|(rank, entry)| SearchHit {
                title: entry.title.clone(),
                url: entry.link.clone(),
                snippet: strip_html(&entry.summary),
                provider: ProviderId::HackerNewsRss,
                rank,
            })
            .collect())
    }
}

/// A social forum's RSS output.
pub struct RedditRss;

#[async_trait]
impl SearchProvider for RedditRss {
    fn id(&self) -> ProviderId {
        ProviderId::RedditRss
    }
    fn label(&self) -> &'static str {
        "Reddit (RSS)"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Community
    }
    fn tier(&self) -> u8 {
        2
    }
    fn description(&self) -> &'static str {
        "Forum posts, as the forum's feed."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://www.reddit.com/search.rss?q={}&limit={}",
            encode_query_value(query),
            limit.min(25)
        );
        let body = context
            .client
            .get_with_headers(&url, &[("User-Agent", BROWSER_USER_AGENT)])
            .await
            .map_err(|e| e.to_string())?
            .text();
        let feed = feeds::parse(body.as_bytes()).map_err(|e| e.to_string())?;
        Ok(feed
            .entries
            .iter()
            .take(limit)
            .enumerate()
            .map(|(rank, entry)| SearchHit {
                title: entry.title.clone(),
                url: entry.link.clone(),
                snippet: strip_html(&entry.summary),
                provider: ProviderId::RedditRss,
                rank,
            })
            .collect())
    }
}

/// A search engine's HTML result page.
pub struct DuckDuckGoHtml;

#[async_trait]
impl SearchProvider for DuckDuckGoHtml {
    fn id(&self) -> ProviderId {
        ProviderId::DuckDuckGoHtml
    }
    fn label(&self) -> &'static str {
        "DuckDuckGo (HTML)"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::General
    }
    fn tier(&self) -> u8 {
        3
    }
    fn description(&self) -> &'static str {
        "The search engine's own result page. Rate limited, and behind a bot wall."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let response = context
            .client
            .post_form(
                "https://html.duckduckgo.com/html/",
                &[("q", query), ("kl", "wt-wt")],
            )
            .await
            .map_err(|e| e.to_string())?;
        let body = response.text();
        if is_challenge(&body) {
            return Err("the search engine served a bot challenge".into());
        }
        Ok(parse_duckduckgo(&body, ProviderId::DuckDuckGoHtml, limit))
    }
}

/// A search engine's lightweight HTML result page.
pub struct DuckDuckGoLite;

#[async_trait]
impl SearchProvider for DuckDuckGoLite {
    fn id(&self) -> ProviderId {
        ProviderId::DuckDuckGoLite
    }
    fn label(&self) -> &'static str {
        "DuckDuckGo (lite)"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::General
    }
    fn tier(&self) -> u8 {
        3
    }
    fn description(&self) -> &'static str {
        "The search engine's lighter result page, which is served more often."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let response = context
            .client
            .post_form(
                "https://lite.duckduckgo.com/lite/",
                &[("q", query), ("kl", "wt-wt")],
            )
            .await
            .map_err(|e| e.to_string())?;
        let body = response.text();
        if is_challenge(&body) {
            return Err("the search engine served a bot challenge".into());
        }
        Ok(parse_duckduckgo_lite(&body, limit))
    }
}

/// An independent search engine's HTML result page.
pub struct Mojeek;

#[async_trait]
impl SearchProvider for Mojeek {
    fn id(&self) -> ProviderId {
        ProviderId::Mojeek
    }
    fn label(&self) -> &'static str {
        "Mojeek"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::General
    }
    fn tier(&self) -> u8 {
        3
    }
    fn description(&self) -> &'static str {
        "An independent search engine with its own index. It challenges some networks."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://www.mojeek.com/search?q={}",
            encode_query_value(query)
        );
        let body = context
            .client
            .get_with_headers(&url, &[("User-Agent", BROWSER_USER_AGENT)])
            .await
            .map_err(|e| e.to_string())?
            .text();
        if is_challenge(&body) {
            return Err("the search engine served a captcha".into());
        }
        let root = html::parse(&body);
        let mut hits = Vec::new();
        for (rank, item) in root.find_all("li").iter().take(limit * 3).enumerate() {
            let Some(anchor) = item.find("a") else {
                continue;
            };
            let Some(href) = anchor.attr("href") else {
                continue;
            };
            if !href.starts_with("http") {
                continue;
            }
            let title = anchor.text_content().trim().to_string();
            if title.is_empty() {
                continue;
            }
            let snippet = item
                .find("p")
                .map(|node| node.text_content().trim().to_string())
                .unwrap_or_default();
            hits.push(SearchHit {
                title,
                url: href.to_string(),
                snippet,
                provider: ProviderId::Mojeek,
                rank,
            });
            if hits.len() >= limit {
                break;
            }
        }
        Ok(hits)
    }
}

/// A search engine's HTML result page.
pub struct BraveHtml;

#[async_trait]
impl SearchProvider for BraveHtml {
    fn id(&self) -> ProviderId {
        ProviderId::BraveHtml
    }
    fn label(&self) -> &'static str {
        "Brave (HTML)"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::General
    }
    fn tier(&self) -> u8 {
        3
    }
    fn description(&self) -> &'static str {
        "A search engine's result page. It rate limits hard from shared networks."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let url = format!(
            "https://search.brave.com/search?q={}",
            encode_query_value(query)
        );
        let body = context
            .client
            .get_with_headers(&url, &[("User-Agent", BROWSER_USER_AGENT)])
            .await
            .map_err(|e| e.to_string())?
            .text();
        if is_challenge(&body) {
            return Err("the search engine rate limited the request".into());
        }
        let root = html::parse(&body);
        let mut hits = Vec::new();
        for (rank, item) in root.find_all("div").iter().take(limit * 4).enumerate() {
            let Some(anchor) = item.find("a") else {
                continue;
            };
            let Some(href) = anchor.attr("href") else {
                continue;
            };
            if !href.starts_with("http") {
                continue;
            }
            let title = anchor.text_content().trim().to_string();
            if title.is_empty() || title.len() > 200 {
                continue;
            }
            hits.push(SearchHit {
                title,
                url: href.to_string(),
                snippet: String::new(),
                provider: ProviderId::BraveHtml,
                rank,
            });
            if hits.len() >= limit {
                break;
            }
        }
        Ok(hits)
    }
}

/// A self-hosted metasearch instance.
pub struct Searxng;

#[async_trait]
impl SearchProvider for Searxng {
    fn id(&self) -> ProviderId {
        ProviderId::Searxng
    }
    fn label(&self) -> &'static str {
        "SearXNG"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::General
    }
    fn tier(&self) -> u8 {
        4
    }
    fn description(&self) -> &'static str {
        "A self-hosted metasearch instance, which aggregates a hundred engines."
    }
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        let Some(base) = context
            .options
            .searxng_url
            .as_ref()
            .map(|value| value.trim_end_matches('/').to_string())
            .filter(|value| !value.is_empty())
        else {
            return Err("no metasearch instance is configured".into());
        };
        let url = format!("{base}/search?q={}&format=json", encode_query_value(query));
        let body = context
            .client
            .get_text(&url)
            .await
            .map_err(|e| e.to_string())?;
        let parsed: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let Some(items) = parsed.get("results").and_then(Value::as_array) else {
            return Ok(Vec::new());
        };
        let mut hits = Vec::new();
        for (rank, item) in items.iter().take(limit).enumerate() {
            let Some(url) = item.get("url").and_then(Value::as_str) else {
                continue;
            };
            hits.push(SearchHit {
                title: item
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                url: url.to_string(),
                snippet: strip_html(
                    item.get("content")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                ),
                provider: ProviderId::Searxng,
                rank,
            });
        }
        Ok(hits)
    }
}

/// Join a fragment array into a string.
fn join_fragments(value: Option<&Value>) -> String {
    let Some(items) = value.and_then(Value::as_array) else {
        return String::new();
    };
    let parts: Vec<String> = items
        .iter()
        .filter_map(|item| item.get("value").and_then(Value::as_str))
        .map(|value| value.to_string())
        .collect();
    parts.join(" ").trim().to_string()
}

/// Remove tags from a snippet.
fn strip_html(value: &str) -> String {
    let root = html::parse(value);
    let text = root.visible_text();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    text.trim().to_string()
}

/// Whether a response is a bot challenge rather than a result page.
fn is_challenge(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    if lower.contains("anomaly") || lower.contains("challenge-form") {
        return true;
    }
    if lower.contains("making sure you're not a bot") || lower.contains("anubis") {
        return true;
    }
    if lower.contains("unusual traffic") || lower.contains("are you a robot") {
        return true;
    }
    if lower.contains("<title>captcha</title>") || lower.contains("ecosia firewall") {
        return true;
    }
    false
}

/// Parse a DuckDuckGo HTML result page.
fn parse_duckduckgo(body: &str, provider: ProviderId, limit: usize) -> Vec<SearchHit> {
    let root = html::parse(body);
    let mut hits = Vec::new();
    for anchor in root.find_all("a") {
        if hits.len() >= limit {
            break;
        }
        let Some(class) = anchor.attr("class") else {
            continue;
        };
        if !class.split_whitespace().any(|value| value == "result__a") {
            continue;
        }
        let Some(href) = anchor.attr("href") else {
            continue;
        };
        let url = unwrap_duckduckgo(href);
        if url.is_empty() {
            continue;
        }
        let title = anchor.text_content().trim().to_string();
        if title.is_empty() {
            continue;
        }
        let snippet = root
            .find_all("a")
            .into_iter()
            .find(|node| {
                node.attr("class")
                    .map(|class| class.contains("result__snippet"))
                    .unwrap_or(false)
            })
            .map(|node| node.text_content().trim().to_string())
            .unwrap_or_default();
        hits.push(SearchHit {
            title,
            url,
            snippet,
            provider,
            rank: hits.len(),
        });
    }
    hits
}

/// Parse a DuckDuckGo lite result page.
fn parse_duckduckgo_lite(body: &str, limit: usize) -> Vec<SearchHit> {
    let root = html::parse(body);
    let mut hits = Vec::new();
    for anchor in root.find_all("a") {
        if hits.len() >= limit {
            break;
        }
        let Some(class) = anchor.attr("class") else {
            continue;
        };
        if !class.split_whitespace().any(|value| value == "result-link") {
            continue;
        }
        let Some(href) = anchor.attr("href") else {
            continue;
        };
        let url = unwrap_duckduckgo(href);
        if url.is_empty() {
            continue;
        }
        let title = anchor.text_content().trim().to_string();
        if title.is_empty() {
            continue;
        }
        hits.push(SearchHit {
            title,
            url,
            snippet: String::new(),
            provider: ProviderId::DuckDuckGoLite,
            rank: hits.len(),
        });
    }
    hits
}

/// Unwrap a DuckDuckGo redirect into the URL it points at.
fn unwrap_duckduckgo(href: &str) -> String {
    if !href.contains("uddg=") {
        if href.starts_with("http") {
            return href.to_string();
        }
        return String::new();
    }
    let raw = href.split("uddg=").nth(1).unwrap_or_default();
    let raw = raw.split('&').next().unwrap_or_default();
    let decoded = decode_query_value(raw);
    if decoded.starts_with("http") {
        decoded
    } else if decoded.starts_with("//") {
        format!("https:{decoded}")
    } else {
        String::new()
    }
}

/// Fetch a URL with a browser-like agent, for the callers that need one.
pub async fn get_with_browser_agent(client: &WebClient, url: &str) -> Result<String, String> {
    client
        .get_with_headers(url, &[("User-Agent", BROWSER_USER_AGENT)])
        .await
        .map(|response| response.text())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragments_are_joined() {
        let value = serde_json::json!([
            {"value": "Async", "is_bold": true},
            {"value": "/await", "is_bold": false}
        ]);
        assert_eq!(join_fragments(Some(&value)), "Async /await");
    }

    #[test]
    fn a_challenge_is_detected() {
        assert!(is_challenge("<html><body>anomaly</body></html>"));
        assert!(is_challenge("<html><title>Captcha</title></html>"));
        assert!(is_challenge("<html>Making sure you're not a bot!</html>"));
        assert!(!is_challenge("<html><body>results</body></html>"));
    }

    #[test]
    fn a_redirect_is_unwrapped() {
        let wrapped = "https://duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa&rut=xyz";
        assert_eq!(unwrap_duckduckgo(wrapped), "https://example.com/a");
        assert_eq!(
            unwrap_duckduckgo("https://example.com/b"),
            "https://example.com/b"
        );
        assert_eq!(unwrap_duckduckgo("javascript:alert(1)"), "");
    }

    #[test]
    fn a_result_page_is_parsed() {
        let body = r#"<a class="result__a" href="https://duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa">Title A</a>
                      <a class="result__snippet">Snippet</a>"#;
        let hits = parse_duckduckgo(body, ProviderId::DuckDuckGoHtml, 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].url, "https://example.com/a");
        assert_eq!(hits[0].title, "Title A");
    }

    #[test]
    fn tags_are_removed_from_a_snippet() {
        assert_eq!(
            strip_html("<b>bold</b> and <i>italic</i>"),
            "bold and italic"
        );
    }
}
