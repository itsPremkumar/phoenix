//! Live web search over many keyless backends.
//!
//! There is no single free search engine. The engines that publish a machine format
//! publish a *different* machine format each — a JSON API here, an RSS document there —
//! and the ones that publish nothing at all answer a search with a page of HTML that is
//! rewritten often enough to break every scraper written against it.
//!
//! So a search in Phoenix is a **chain**, not a call. The chain is ordered by how much
//! the source can be trusted to answer at all:
//!
//! 1. **JSON indexes** — a community index, an open API. They answer, they are fast, and
//!    they do not change shape without notice.
//! 2. **Vertical indexes** — the encyclopaedia, the code host, the paper archive, the
//!    question-and-answer site. A question about a paper belongs to the paper archive.
//! 3. **Machine feed formats** — the search engine's own RSS output. An engine that
//!    publishes a feed is telling you that the feed is the supported interface.
//! 4. **Search engine pages** — the HTML result page. This tier is the least reliable and
//!    the most rate-limited, so it runs last and is skipped entirely unless the caller
//!    asks for it.
//!
//! The chain stops as soon as enough results have been found, so a simple question costs
//! one round trip, not twenty.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::http::WebClient;

pub mod providers;

/// One result of a search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    /// The title of the result.
    pub title: String,
    /// The URL of the result.
    pub url: String,
    /// A short excerpt.
    pub snippet: String,
    /// The backend that found the result.
    pub provider: ProviderId,
    /// The rank the backend gave the result, where zero is the best.
    pub rank: usize,
}

impl SearchHit {
    /// A hit with no backend attached.
    pub fn new(
        title: impl Into<String>,
        url: impl Into<String>,
        snippet: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            url: url.into(),
            snippet: snippet.into(),
            provider: ProviderId::Custom,
            rank: 0,
        }
    }
}

/// The backends the search engine knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderId {
    /// A community-run index with a JSON API.
    Mwmbl,
    /// An independent index for technical and personal pages.
    Marginalia,
    /// A small index of the independent web.
    Wiby,
    /// DuckDuckGo's instant answer API.
    DuckDuckGoInstant,
    /// The encyclopaedia.
    Wikipedia,
    /// The link aggregator and its comment archive.
    HackerNews,
    /// The question-and-answer network.
    StackExchange,
    /// The code host.
    GitHub,
    /// The other code host.
    GitLab,
    /// The open scholarly index.
    OpenAlex,
    /// The DOI registration agency.
    Crossref,
    /// The preprint archive.
    Arxiv,
    /// The biomedical literature index.
    EuropePmc,
    /// The academic graph.
    SemanticScholar,
    /// A search engine's own RSS output.
    BingRss,
    /// The news aggregator's RSS output.
    GoogleNews,
    /// A news engine's RSS output.
    BingNews,
    /// The link aggregator's RSS output.
    HackerNewsRss,
    /// A social forum's RSS output.
    RedditRss,
    /// A search engine's HTML result page.
    DuckDuckGoHtml,
    /// A search engine's lightweight HTML result page.
    DuckDuckGoLite,
    /// An independent search engine's HTML result page.
    Mojeek,
    /// A search engine's HTML result page.
    BraveHtml,
    /// A self-hosted metasearch instance.
    Searxng,
    /// A backend the operator configured.
    Custom,
}

impl ProviderId {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderId::Mwmbl => "mwmbl",
            ProviderId::Marginalia => "marginalia",
            ProviderId::Wiby => "wiby",
            ProviderId::DuckDuckGoInstant => "duckduckgo_instant",
            ProviderId::Wikipedia => "wikipedia",
            ProviderId::HackerNews => "hackernews",
            ProviderId::StackExchange => "stackexchange",
            ProviderId::GitHub => "github",
            ProviderId::GitLab => "gitlab",
            ProviderId::OpenAlex => "openalex",
            ProviderId::Crossref => "crossref",
            ProviderId::Arxiv => "arxiv",
            ProviderId::EuropePmc => "europepmc",
            ProviderId::SemanticScholar => "semantic_scholar",
            ProviderId::BingRss => "bing_rss",
            ProviderId::GoogleNews => "google_news",
            ProviderId::BingNews => "bing_news",
            ProviderId::HackerNewsRss => "hackernews_rss",
            ProviderId::RedditRss => "reddit_rss",
            ProviderId::DuckDuckGoHtml => "duckduckgo_html",
            ProviderId::DuckDuckGoLite => "duckduckgo_lite",
            ProviderId::Mojeek => "mojeek",
            ProviderId::BraveHtml => "brave_html",
            ProviderId::Searxng => "searxng",
            ProviderId::Custom => "custom",
        }
    }

    /// Parse a backend name.
    pub fn parse(raw: &str) -> Option<Self> {
        let lower = raw.trim().to_ascii_lowercase().replace(['-', ' '], "_");
        Some(match lower.as_str() {
            "mwmbl" => ProviderId::Mwmbl,
            "marginalia" => ProviderId::Marginalia,
            "wiby" => ProviderId::Wiby,
            "duckduckgo_instant" | "ddg_instant" | "duckduckgo" => ProviderId::DuckDuckGoInstant,
            "wikipedia" | "wiki" => ProviderId::Wikipedia,
            "hackernews" | "hn" => ProviderId::HackerNews,
            "stackexchange" | "stack_exchange" | "so" => ProviderId::StackExchange,
            "github" => ProviderId::GitHub,
            "gitlab" => ProviderId::GitLab,
            "openalex" => ProviderId::OpenAlex,
            "crossref" => ProviderId::Crossref,
            "arxiv" => ProviderId::Arxiv,
            "europepmc" | "europe_pmc" => ProviderId::EuropePmc,
            "semantic_scholar" | "semanticscholar" => ProviderId::SemanticScholar,
            "bing_rss" | "bing" => ProviderId::BingRss,
            "google_news" | "news" => ProviderId::GoogleNews,
            "bing_news" => ProviderId::BingNews,
            "hackernews_rss" | "hn_rss" => ProviderId::HackerNewsRss,
            "reddit_rss" | "reddit" => ProviderId::RedditRss,
            "duckduckgo_html" | "ddg" | "ddg_html" => ProviderId::DuckDuckGoHtml,
            "duckduckgo_lite" | "ddg_lite" => ProviderId::DuckDuckGoLite,
            "mojeek" => ProviderId::Mojeek,
            "brave_html" | "brave" => ProviderId::BraveHtml,
            "searxng" | "searx" => ProviderId::Searxng,
            "custom" => ProviderId::Custom,
            _ => return None,
        })
    }

    /// Every backend the engine knows.
    pub fn all() -> &'static [ProviderId] {
        &[
            ProviderId::Mwmbl,
            ProviderId::Marginalia,
            ProviderId::Wiby,
            ProviderId::DuckDuckGoInstant,
            ProviderId::Wikipedia,
            ProviderId::HackerNews,
            ProviderId::StackExchange,
            ProviderId::GitHub,
            ProviderId::GitLab,
            ProviderId::OpenAlex,
            ProviderId::Crossref,
            ProviderId::Arxiv,
            ProviderId::EuropePmc,
            ProviderId::SemanticScholar,
            ProviderId::BingRss,
            ProviderId::GoogleNews,
            ProviderId::BingNews,
            ProviderId::HackerNewsRss,
            ProviderId::RedditRss,
            ProviderId::DuckDuckGoHtml,
            ProviderId::DuckDuckGoLite,
            ProviderId::Mojeek,
            ProviderId::BraveHtml,
            ProviderId::Searxng,
        ]
    }
}

/// The kind of thing a backend searches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// The open web.
    General,
    /// News.
    News,
    /// Reference works: encyclopaedias and knowledge bases.
    Reference,
    /// Code and software.
    Code,
    /// Academic literature.
    Academic,
    /// Communities: questions, links and discussion.
    Community,
}

impl ProviderKind {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderKind::General => "general",
            ProviderKind::News => "news",
            ProviderKind::Reference => "reference",
            ProviderKind::Code => "code",
            ProviderKind::Academic => "academic",
            ProviderKind::Community => "community",
        }
    }

    /// Parse a kind name.
    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw.trim().to_ascii_lowercase().as_str() {
            "general" | "web" | "all" => ProviderKind::General,
            "news" => ProviderKind::News,
            "reference" | "knowledge" => ProviderKind::Reference,
            "code" | "repos" | "github" => ProviderKind::Code,
            "academic" | "papers" | "science" => ProviderKind::Academic,
            "community" => ProviderKind::Community,
            _ => return None,
        })
    }
}

/// How hard the engine tries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
    /// One backend, the fastest one that answers.
    Fast,
    /// The chain, stopping as soon as there are enough results.
    Standard,
    /// Every backend that suits the question, whatever the result count.
    Exhaustive,
}

impl SearchMode {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            SearchMode::Fast => "fast",
            SearchMode::Standard => "standard",
            SearchMode::Exhaustive => "exhaustive",
        }
    }

    /// Parse a mode name.
    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw.trim().to_ascii_lowercase().as_str() {
            "fast" | "quick" => SearchMode::Fast,
            "standard" | "normal" | "auto" => SearchMode::Standard,
            "exhaustive" | "deep" | "all" => SearchMode::Exhaustive,
            _ => return None,
        })
    }
}

/// How a search is set up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchOptions {
    /// The maximum number of results.
    pub limit: usize,
    /// The backends to use. `None` means the chain decides.
    pub providers: Option<Vec<ProviderId>>,
    /// The kind of thing to look for. `None` means anything.
    pub kind: Option<ProviderKind>,
    /// How hard the engine tries.
    pub mode: SearchMode,
    /// The region the search is aimed at, as a two-letter country code.
    pub region: Option<String>,
    /// The freshness window, in days.
    pub freshness_days: Option<u32>,
    /// The base URL of a self-hosted metasearch instance.
    pub searxng_url: Option<String>,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            limit: 8,
            providers: None,
            kind: None,
            mode: SearchMode::Standard,
            region: None,
            freshness_days: None,
            searxng_url: None,
        }
    }
}

/// What the engine needs to run a search.
pub struct SearchContext<'a> {
    /// The HTTP client.
    pub client: &'a WebClient,
    /// The options in force.
    pub options: &'a SearchOptions,
    /// The extra time a single backend may take.
    pub provider_timeout: Duration,
}

impl SearchContext<'_> {
    /// The number of results a backend should return.
    pub fn limit(&self) -> usize {
        self.options.limit.clamp(1, 25)
    }
}

/// A backend that can answer a search.
#[async_trait]
pub trait SearchProvider: Send + Sync {
    /// The backend's identifier.
    fn id(&self) -> ProviderId;
    /// The backend's human label.
    fn label(&self) -> &'static str;
    /// The kind of thing the backend searches.
    fn kind(&self) -> ProviderKind;
    /// The tier the backend belongs to. Lower tiers are tried first.
    fn tier(&self) -> u8 {
        0
    }
    /// What the backend is good for.
    fn description(&self) -> &'static str;
    /// Run the search.
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String>;
}

/// The outcome of a search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchReport {
    /// The results, ranked.
    pub hits: Vec<SearchHit>,
    /// The backends that answered.
    pub providers: Vec<ProviderId>,
    /// The backends that failed, with the reason.
    pub failures: Vec<(ProviderId, String)>,
}

impl SearchReport {
    /// The results as a JSON value.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "results": self.hits.iter().map(|hit| serde_json::json!({
                "title": hit.title,
                "url": hit.url,
                "snippet": hit.snippet,
                "provider": hit.provider.as_str(),
            })).collect::<Vec<_>>(),
            "providers": self.providers.iter().map(|id| id.as_str()).collect::<Vec<_>>(),
            "failures": self.failures.iter().map(|(id, reason)| serde_json::json!({
                "provider": id.as_str(),
                "reason": reason,
            })).collect::<Vec<_>>(),
        })
    }
}

/// The search engine.
pub struct SearchEngine {
    client: Arc<WebClient>,
    providers: Vec<Arc<dyn SearchProvider>>,
}

impl SearchEngine {
    /// Build an engine over a client, with every built-in backend.
    pub fn new(client: WebClient) -> Self {
        Self {
            client: Arc::new(client),
            providers: providers::built_in(),
        }
    }

    /// Build an engine over a client, with a chosen set of backends.
    pub fn with_providers(client: WebClient, providers: Vec<Arc<dyn SearchProvider>>) -> Self {
        Self {
            client: Arc::new(client),
            providers,
        }
    }

    /// The backends the engine holds.
    pub fn providers(&self) -> &[Arc<dyn SearchProvider>] {
        &self.providers
    }

    /// Run a search.
    pub async fn search(&self, query: &str, options: &SearchOptions) -> SearchReport {
        let query = query.trim();
        if query.is_empty() {
            return SearchReport {
                hits: Vec::new(),
                providers: Vec::new(),
                failures: Vec::new(),
            };
        }
        let selected = self.select(options);
        if selected.is_empty() {
            return SearchReport {
                hits: Vec::new(),
                providers: Vec::new(),
                failures: Vec::new(),
            };
        }
        let limit = options.limit.clamp(1, 25);
        let context = SearchContext {
            client: &self.client,
            options,
            provider_timeout: Duration::from_secs(15),
        };

        // Group the backends by tier, so the chain can stop as soon as it has enough.
        let tiers: Vec<u8> = selected
            .iter()
            .map(|provider| provider.tier())
            .collect::<std::collections::BTreeSet<u8>>()
            .into_iter()
            .collect();
        let tiers = match options.mode {
            SearchMode::Fast => tiers.into_iter().take(1).collect(),
            SearchMode::Standard | SearchMode::Exhaustive => tiers,
        };

        // A merged result: the best hit, and the backends that agreed on it.
        struct Merged {
            hit: SearchHit,
            providers: std::collections::BTreeSet<ProviderId>,
        }

        let mut merged: Vec<Merged> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        let mut answered: Vec<ProviderId> = Vec::new();
        let mut failures: Vec<(ProviderId, String)> = Vec::new();

        for tier in tiers {
            let group: Vec<Arc<dyn SearchProvider>> = selected
                .iter()
                .filter(|provider| provider.tier() == tier)
                .map(|provider| Arc::clone(provider))
                .collect();
            if group.is_empty() {
                continue;
            }
            let results = run_tier(&group, &context, query, limit).await;
            for (provider, result) in results {
                match result {
                    Ok(hits) => {
                        answered.push(provider.id());
                        for hit in hits {
                            let key = normalize_url(&hit.url);
                            if key.is_empty() {
                                continue;
                            }
                            match index.get(&key) {
                                Some(position) => {
                                    // A URL two backends found is a better result than a
                                    // URL one backend found.
                                    let position = *position;
                                    if let Some(existing) = merged.get_mut(position) {
                                        existing.providers.insert(hit.provider);
                                        if hit.rank < existing.hit.rank {
                                            existing.hit.rank = hit.rank;
                                        }
                                        if existing.hit.snippet.is_empty()
                                            && !hit.snippet.is_empty()
                                        {
                                            existing.hit.snippet = hit.snippet.clone();
                                        }
                                        if existing.hit.title.is_empty() {
                                            existing.hit.title = hit.title.clone();
                                        }
                                    }
                                }
                                None => {
                                    index.insert(key, merged.len());
                                    merged.push(Merged {
                                        providers: std::collections::BTreeSet::from([hit.provider]),
                                        hit,
                                    });
                                }
                            }
                        }
                    }
                    Err(reason) => failures.push((provider.id(), reason)),
                }
            }
            if merged.len() >= limit && options.mode != SearchMode::Exhaustive {
                break;
            }
        }

        // Rank: a URL several backends found comes first; then the best single rank.
        merged.sort_by(|left, right| {
            right
                .providers
                .len()
                .cmp(&left.providers.len())
                .then(left.hit.rank.cmp(&right.hit.rank))
                .then(left.hit.title.cmp(&right.hit.title))
        });
        let hits = merged
            .into_iter()
            .map(|entry| entry.hit)
            .take(limit)
            .collect();
        SearchReport {
            hits,
            providers: answered,
            failures,
        }
    }

    /// The backends that suit the options.
    fn select(&self, options: &SearchOptions) -> Vec<Arc<dyn SearchProvider>> {
        let mut out = Vec::new();
        for provider in &self.providers {
            if let Some(wanted) = &options.providers {
                if !wanted.contains(&provider.id()) {
                    continue;
                }
            } else if let Some(kind) = options.kind {
                if provider.kind() != kind && provider.kind() != ProviderKind::General {
                    continue;
                }
            }
            out.push(Arc::clone(provider));
        }
        out
    }
}

/// Run the backends of one tier at the same time.
async fn run_tier(
    providers: &[Arc<dyn SearchProvider>],
    context: &SearchContext<'_>,
    query: &str,
    limit: usize,
) -> Vec<(Arc<dyn SearchProvider>, Result<Vec<SearchHit>, String>)> {
    let mut futures = Vec::new();
    for provider in providers {
        let provider = Arc::clone(provider);
        let context = SearchContext {
            client: context.client,
            options: context.options,
            provider_timeout: context.provider_timeout,
        };
        futures.push(async move {
            let timeout = context.provider_timeout;
            let outcome =
                tokio::time::timeout(timeout, provider.search(&context, query, limit)).await;
            let result = match outcome {
                Ok(Ok(hits)) => Ok(hits),
                Ok(Err(reason)) => Err(reason),
                Err(_) => Err("the backend did not answer in time".to_string()),
            };
            (provider, result)
        });
    }
    futures_util::future::join_all(futures).await
}

/// Normalize a URL so two spellings of the same page are one result.
pub fn normalize_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return trimmed.to_ascii_lowercase();
    };
    let mut parsed = parsed;
    parsed.set_fragment(None);
    // A trailing slash is the same page.
    if parsed.path().len() > 1 && parsed.path().ends_with('/') {
        let path = parsed.path().trim_end_matches('/').to_string();
        parsed.set_path(&path);
    }
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    let mut out = format!("{host}{}", parsed.path());
    if let Some(query) = parsed.query() {
        out.push('?');
        out.push_str(query);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_names_round_trip() {
        for provider in ProviderId::all() {
            assert_eq!(
                ProviderId::parse(provider.as_str()),
                Some(*provider),
                "{} must round trip",
                provider.as_str()
            );
        }
    }

    #[test]
    fn an_unknown_provider_name_is_rejected() {
        assert_eq!(ProviderId::parse("not-a-provider"), None);
    }

    #[test]
    fn urls_are_normalized() {
        assert_eq!(
            normalize_url("https://www.example.com/page/#section"),
            "example.com/page"
        );
        assert_eq!(
            normalize_url("https://example.com/page/"),
            "example.com/page"
        );
        assert_eq!(normalize_url("  "), "");
    }

    #[test]
    fn modes_parse() {
        assert_eq!(SearchMode::parse("fast"), Some(SearchMode::Fast));
        assert_eq!(SearchMode::parse("deep"), Some(SearchMode::Exhaustive));
        assert_eq!(SearchMode::parse("nope"), None);
    }
}
