use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::http::WebClient;

pub mod providers;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub provider: ProviderId,
    pub rank: usize,
}

impl SearchHit {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderId {
    Mwmbl,
    Marginalia,
    Wiby,
    DuckDuckGoInstant,
    Wikipedia,
    HackerNews,
    StackExchange,
    GitHub,
    GitLab,
    OpenAlex,
    Crossref,
    Arxiv,
    EuropePmc,
    SemanticScholar,
    BingRss,
    GoogleNews,
    BingNews,
    HackerNewsRss,
    RedditRss,
    DuckDuckGoHtml,
    DuckDuckGoLite,
    Mojeek,
    BraveHtml,
    Searxng,
    Custom,
}

impl ProviderId {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    General,
    News,
    Reference,
    Code,
    Academic,
    Community,
}

impl ProviderKind {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
    Fast,
    Standard,
    Exhaustive,
}

impl SearchMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SearchMode::Fast => "fast",
            SearchMode::Standard => "standard",
            SearchMode::Exhaustive => "exhaustive",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw.trim().to_ascii_lowercase().as_str() {
            "fast" | "quick" => SearchMode::Fast,
            "standard" | "normal" | "auto" => SearchMode::Standard,
            "exhaustive" | "deep" | "all" => SearchMode::Exhaustive,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchOptions {
    pub limit: usize,
    pub providers: Option<Vec<ProviderId>>,
    pub kind: Option<ProviderKind>,
    pub mode: SearchMode,
    pub region: Option<String>,
    pub freshness_days: Option<u32>,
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

pub struct SearchContext<'a> {
    pub client: &'a WebClient,
    pub options: &'a SearchOptions,
    pub provider_timeout: Duration,
}

impl SearchContext<'_> {
    pub fn limit(&self) -> usize {
        self.options.limit.clamp(1, 25)
    }
}

#[async_trait]
pub trait SearchProvider: Send + Sync {
    fn id(&self) -> ProviderId;
    fn label(&self) -> &'static str;
    fn kind(&self) -> ProviderKind;
    fn tier(&self) -> u8 {
        0
    }
    fn description(&self) -> &'static str;
    async fn search(
        &self,
        context: &SearchContext<'_>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchReport {
    pub hits: Vec<SearchHit>,
    pub providers: Vec<ProviderId>,
    pub failures: Vec<(ProviderId, String)>,
}

impl SearchReport {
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

pub struct SearchEngine {
    client: Arc<WebClient>,
    providers: Vec<Arc<dyn SearchProvider>>,
}

impl SearchEngine {
    pub fn new(client: WebClient) -> Self {
        Self {
            client: Arc::new(client),
            providers: providers::built_in(),
        }
    }

    pub fn with_providers(client: WebClient, providers: Vec<Arc<dyn SearchProvider>>) -> Self {
        Self {
            client: Arc::new(client),
            providers,
        }
    }

    pub fn providers(&self) -> &[Arc<dyn SearchProvider>] {
        &self.providers
    }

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
