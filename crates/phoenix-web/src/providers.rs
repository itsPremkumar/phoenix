//! The catalogue of live sources.
//!
//! This is the plane the rest of Phoenix draws from: every source that can be reached
//! without an account, an API key or a paid plan, with the exact shape of its
//! interface and the limit it publishes.
//!
//! The catalogue is a first-class object rather than a comment, because a tool that
//! reaches the network should be able to answer three questions honestly: *what did you
//! use*, *what could you have used instead*, and *what would it cost*. All three are
//! answerable from this list, and the third answer is always "nothing".
//!
//! The rules the catalogue keeps:
//!
//! * Every entry is reachable with no credential.
//! * Every entry publishes its rate limit, or says that it publishes none.
//! * Every entry names the interface it answers on, so a caller can reach it directly
//!   without going through the search chain.

use serde::{Deserialize, Serialize};

use crate::search::ProviderId;

/// The kind of source a catalogue entry names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// A general web index.
    Search,
    /// A reference work.
    Reference,
    /// A code host.
    Code,
    /// A scholarly index.
    Academic,
    /// A community.
    Community,
    /// A news feed.
    News,
    /// A feed.
    Feed,
    /// A page reader that renders a page elsewhere.
    Reader,
    /// A web archive.
    Archive,
    /// The page of a single site.
    Crawl,
}

impl SourceKind {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            SourceKind::Search => "search",
            SourceKind::Reference => "reference",
            SourceKind::Code => "code",
            SourceKind::Academic => "academic",
            SourceKind::Community => "community",
            SourceKind::News => "news",
            SourceKind::Feed => "feed",
            SourceKind::Reader => "reader",
            SourceKind::Archive => "archive",
            SourceKind::Crawl => "crawl",
        }
    }
}

/// One live source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveSource {
    /// The stable identifier.
    pub id: String,
    /// The human name.
    pub name: String,
    /// The kind of source.
    pub kind: SourceKind,
    /// The endpoint, or the path that is appended to a host.
    pub endpoint: String,
    /// Whether the source needs a credential. It is always `false` here; the field
    /// exists so a caller can print the answer without special-casing.
    pub needs_key: bool,
    /// The rate limit the source publishes, in requests per second. `None` means it
    /// publishes none.
    pub rate_limit_per_second: Option<f64>,
    /// The note on the limit.
    pub rate_limit_note: String,
    /// What the source is good for.
    pub description: String,
    /// The search backend the source is reached through, when it is one.
    pub provider: Option<ProviderId>,
}

impl LiveSource {
    /// The source as a JSON value.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id,
            "name": self.name,
            "kind": self.kind.as_str(),
            "endpoint": self.endpoint,
            "needs_key": self.needs_key,
            "rate_limit_per_second": self.rate_limit_per_second,
            "rate_limit_note": self.rate_limit_note,
            "description": self.description,
            "provider": self.provider.map(|id| id.as_str()),
        })
    }
}

/// Every live source the stack can reach.
pub fn source_catalogue() -> Vec<LiveSource> {
    let sources = vec![
        LiveSource {
            id: "mwmbl".into(),
            name: "Mwmbl".into(),
            kind: SourceKind::Search,
            endpoint: "https://api.mwmbl.org/search/?s={query}".into(),
            needs_key: false,
            rate_limit_per_second: None,
            rate_limit_note: "No published limit; one request a second is enough.".into(),
            description: "A non-profit index of the web with a JSON API.".into(),
            provider: Some(ProviderId::Mwmbl),
        },
        LiveSource {
            id: "marginalia".into(),
            name: "Marginalia".into(),
            kind: SourceKind::Search,
            endpoint: "https://api.marginalia.nu/public/search/{query}".into(),
            needs_key: false,
            rate_limit_per_second: None,
            rate_limit_note: "No service level; the public key is shared and occasionally slow."
                .into(),
            description: "An independent index that favours small and technical pages.".into(),
            provider: Some(ProviderId::Marginalia),
        },
        LiveSource {
            id: "wiby".into(),
            name: "Wiby".into(),
            kind: SourceKind::Search,
            endpoint: "https://wiby.me/json/?q={query}".into(),
            needs_key: false,
            rate_limit_per_second: None,
            rate_limit_note: "No published limit.".into(),
            description: "A small index of the older, independent web.".into(),
            provider: Some(ProviderId::Wiby),
        },
        LiveSource {
            id: "duckduckgo_instant".into(),
            name: "DuckDuckGo instant answers".into(),
            kind: SourceKind::Reference,
            endpoint: "https://api.duckduckgo.com/?q={query}&format=json".into(),
            needs_key: false,
            rate_limit_per_second: None,
            rate_limit_note: "No published limit.".into(),
            description: "Definitions, entities and related topics.".into(),
            provider: Some(ProviderId::DuckDuckGoInstant),
        },
        LiveSource {
            id: "wikipedia".into(),
            name: "Wikipedia".into(),
            kind: SourceKind::Reference,
            endpoint: "https://en.wikipedia.org/w/api.php".into(),
            needs_key: false,
            rate_limit_per_second: None,
            rate_limit_note: "No numeric limit; a descriptive user agent is required.".into(),
            description: "Encyclopaedia articles and their summaries.".into(),
            provider: Some(ProviderId::Wikipedia),
        },
        LiveSource {
            id: "hackernews".into(),
            name: "Hacker News".into(),
            kind: SourceKind::Community,
            endpoint: "https://hn.algolia.com/api/v1/search".into(),
            needs_key: false,
            rate_limit_per_second: None,
            rate_limit_note: "No published limit.".into(),
            description: "Stories, discussions and comments.".into(),
            provider: Some(ProviderId::HackerNews),
        },
        LiveSource {
            id: "stackexchange".into(),
            name: "Stack Exchange".into(),
            kind: SourceKind::Community,
            endpoint: "https://api.stackexchange.com/2.3".into(),
            needs_key: false,
            rate_limit_per_second: Some(30.0),
            rate_limit_note: "300 requests a day per address without a free app key.".into(),
            description: "Questions and answers from the programming network.".into(),
            provider: Some(ProviderId::StackExchange),
        },
        LiveSource {
            id: "github".into(),
            name: "GitHub".into(),
            kind: SourceKind::Code,
            endpoint: "https://api.github.com".into(),
            needs_key: false,
            rate_limit_per_second: Some(1.0 / 60.0),
            rate_limit_note: "60 requests an hour for the core API, 10 a minute for search."
                .into(),
            description: "Repositories, issues and users.".into(),
            provider: Some(ProviderId::GitHub),
        },
        LiveSource {
            id: "gitlab".into(),
            name: "GitLab".into(),
            kind: SourceKind::Code,
            endpoint: "https://gitlab.com/api/v4".into(),
            needs_key: false,
            rate_limit_per_second: Some(1.0 / 6.0),
            rate_limit_note: "10 requests a minute for project search.".into(),
            description: "Public projects.".into(),
            provider: Some(ProviderId::GitLab),
        },
        LiveSource {
            id: "openalex".into(),
            name: "OpenAlex".into(),
            kind: SourceKind::Academic,
            endpoint: "https://api.openalex.org".into(),
            needs_key: false,
            rate_limit_per_second: Some(10.0),
            rate_limit_note: "10 requests a second, on a daily budget shared per address."
                .into(),
            description: "An open catalogue of scholarly works and authors.".into(),
            provider: Some(ProviderId::OpenAlex),
        },
        LiveSource {
            id: "crossref".into(),
            name: "Crossref".into(),
            kind: SourceKind::Academic,
            endpoint: "https://api.crossref.org".into(),
            needs_key: false,
            rate_limit_per_second: None,
            rate_limit_note: "A polite pool is joined by sending a contact address.".into(),
            description: "Registered scholarly works, by DOI.".into(),
            provider: Some(ProviderId::Crossref),
        },
        LiveSource {
            id: "arxiv".into(),
            name: "arXiv".into(),
            kind: SourceKind::Academic,
            endpoint: "http://export.arxiv.org/api/query".into(),
            needs_key: false,
            rate_limit_per_second: Some(1.0 / 3.0),
            rate_limit_note: "One request every three seconds, one connection at a time.".into(),
            description: "Preprints from the physics, mathematics and computer science archives."
                .into(),
            provider: Some(ProviderId::Arxiv),
        },
        LiveSource {
            id: "europepmc".into(),
            name: "Europe PMC".into(),
            kind: SourceKind::Academic,
            endpoint: "https://www.ebi.ac.uk/europepmc/webservices/rest".into(),
            needs_key: false,
            rate_limit_per_second: None,
            rate_limit_note: "Anonymous throttling buckets, generous in practice.".into(),
            description: "Biomedical literature, preprints and patents.".into(),
            provider: Some(ProviderId::EuropePmc),
        },
        LiveSource {
            id: "semantic_scholar".into(),
            name: "Semantic Scholar".into(),
            kind: SourceKind::Academic,
            endpoint: "https://api.semanticscholar.org/graph/v1".into(),
            needs_key: false,
            rate_limit_per_second: None,
            rate_limit_note: "A shared pool that often answers slowly from a busy address."
                .into(),
            description: "Papers with their citation graph.".into(),
            provider: Some(ProviderId::SemanticScholar),
        },
        LiveSource {
            id: "bing_rss".into(),
            name: "Bing RSS".into(),
            kind: SourceKind::Search,
            endpoint: "https://www.bing.com/search?format=rss&q={query}".into(),
            needs_key: false,
            rate_limit_per_second: Some(1.0),
            rate_limit_note: "No published limit; one request a second is safe.".into(),
            description: "The search engine's published feed output.".into(),
            provider: Some(ProviderId::BingRss),
        },
        LiveSource {
            id: "google_news".into(),
            name: "Google News RSS".into(),
            kind: SourceKind::News,
            endpoint: "https://news.google.com/rss/search?q={query}".into(),
            needs_key: false,
            rate_limit_per_second: Some(1.0),
            rate_limit_note: "No published limit; one request a second is safe.".into(),
            description: "News stories, as the aggregator publishes them.".into(),
            provider: Some(ProviderId::GoogleNews),
        },
        LiveSource {
            id: "duckduckgo_html".into(),
            name: "DuckDuckGo HTML".into(),
            kind: SourceKind::Search,
            endpoint: "https://html.duckduckgo.com/html/".into(),
            needs_key: false,
            rate_limit_per_second: Some(0.2),
            rate_limit_note: "Aggressive; a challenge page is served after a handful of requests."
                .into(),
            description: "The search engine's own result page.".into(),
            provider: Some(ProviderId::DuckDuckGoHtml),
        },
        LiveSource {
            id: "jina_reader".into(),
            name: "Jina Reader".into(),
            kind: SourceKind::Reader,
            endpoint: "https://r.jina.ai/{url}".into(),
            needs_key: false,
            rate_limit_per_second: Some(1.0 / 3.0),
            rate_limit_note: "20 requests a minute without a key.".into(),
            description: "Renders a page elsewhere and returns it as Markdown.".into(),
            provider: None,
        },
        LiveSource {
            id: "markdown_new".into(),
            name: "markdown.new".into(),
            kind: SourceKind::Reader,
            endpoint: "https://markdown.new/{url}".into(),
            needs_key: false,
            rate_limit_per_second: None,
            rate_limit_note: "No published limit.".into(),
            description: "A page reduced to Markdown.".into(),
            provider: None,
        },
        LiveSource {
            id: "defuddle".into(),
            name: "Defuddle".into(),
            kind: SourceKind::Reader,
            endpoint: "https://defuddle.md/{url}".into(),
            needs_key: false,
            rate_limit_per_second: None,
            rate_limit_note: "No published limit.".into(),
            description: "A page reduced to its main content, with metadata.".into(),
            provider: None,
        },
        LiveSource {
            id: "microlink".into(),
            name: "Microlink".into(),
            kind: SourceKind::Reader,
            endpoint: "https://api.microlink.io?url={url}".into(),
            needs_key: false,
            rate_limit_per_second: Some(1.0 / 3600.0 * 25.0),
            rate_limit_note: "25 requests a day on the free tier.".into(),
            description: "Page metadata, and a screenshot.".into(),
            provider: None,
        },
        LiveSource {
            id: "wayback".into(),
            name: "Internet Archive".into(),
            kind: SourceKind::Archive,
            endpoint: "https://web.archive.org/cdx/search/cdx".into(),
            needs_key: false,
            rate_limit_per_second: None,
            rate_limit_note: "No published limit; the service is slow and should be asked little."
                .into(),
            description: "Snapshots of pages that are gone or have changed.".into(),
            provider: None,
        },
        LiveSource {
            id: "common_crawl".into(),
            name: "Common Crawl".into(),
            kind: SourceKind::Archive,
            endpoint: "https://index.commoncrawl.org".into(),
            needs_key: false,
            rate_limit_per_second: None,
            rate_limit_note: "No published limit; the index is often overloaded.".into(),
            description: "An open index of crawled pages, with the content in WARC files.".into(),
            provider: None,
        },
        LiveSource {
            id: "searxng".into(),
            name: "SearXNG".into(),
            kind: SourceKind::Search,
            endpoint: "{instance}/search?format=json&q={query}".into(),
            needs_key: false,
            rate_limit_per_second: Some(30.0),
            rate_limit_note: "The instance's own limit; self-hosting removes it.".into(),
            description: "A self-hosted metasearch that aggregates a hundred engines.".into(),
            provider: Some(ProviderId::Searxng),
        },
    ];
    sources
}

/// The catalogue as a JSON value.
pub fn catalogue_json() -> serde_json::Value {
    let catalogue = source_catalogue();
    let sources: Vec<serde_json::Value> = catalogue
        .iter()
        .map(|source| source.to_json())
        .collect();
    serde_json::json!({ "sources": sources })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_source_is_free_and_reachable() {
        for source in source_catalogue() {
            assert!(!source.needs_key, "{} must not need a key", source.id);
            assert!(
                source.endpoint.starts_with("http") || source.endpoint.starts_with('{'),
                "{} must name a reachable endpoint",
                source.id
            );
        }
    }

    #[test]
    fn the_identifiers_are_unique() {
        let catalogue = source_catalogue();
        let mut ids: Vec<&str> = catalogue.iter().map(|source| source.id.as_str()).collect();
        ids.sort();
        let count = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), count);
    }
}
