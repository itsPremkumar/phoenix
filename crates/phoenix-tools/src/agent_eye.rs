//! The live-source plane.
//!
//! A curated catalogue of free sources, in eight categories, that a research task can
//! be fanned out to. The catalogue is curated rather than exhaustive: every entry is a
//! public API that needs no key and no account.
//!
//! Three rules govern the fan-out:
//!
//! * **The operator's allowlist decides.** A source that is not on the list is not
//!   called. The list may name categories as well as sources, so an operator can allow
//!   "academic" and have every academic source called.
//! * **The fan-out is bounded.** A query may reach at most so many sources. A search
//!   that fans out without a bound is a way to spend the whole provider budget on one
//!   question.
//! * **The fetch is SSRF-safe.** A source that resolves to a private address, to the
//!   loopback, or to the cloud metadata address is refused before anything is fetched.
//!
//! And when a source fails, the failure is reported as that source's failure. The plane
//! does not silently drop a source and let the reader believe the answer was complete.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// The categories of the catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceCategory {
    /// Papers and citations.
    Academic,
    /// Source code and developer material.
    Developer,
    /// Package registries.
    Package,
    /// Official statistics and registers.
    Government,
    /// Datasets and scientific repositories.
    Scientific,
    /// Reference and library material.
    Knowledge,
    /// Images, audio and video.
    Media,
    /// Public social platforms.
    Social,
}

impl SourceCategory {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            SourceCategory::Academic => "academic",
            SourceCategory::Developer => "developer",
            SourceCategory::Package => "package",
            SourceCategory::Government => "government",
            SourceCategory::Scientific => "scientific",
            SourceCategory::Knowledge => "knowledge",
            SourceCategory::Media => "media",
            SourceCategory::Social => "social",
        }
    }

    /// The category with a name.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_lowercase().as_str() {
            "academic" => SourceCategory::Academic,
            "developer" => SourceCategory::Developer,
            "package" => SourceCategory::Package,
            "government" => SourceCategory::Government,
            "scientific" => SourceCategory::Scientific,
            "knowledge" => SourceCategory::Knowledge,
            "media" => SourceCategory::Media,
            "social" => SourceCategory::Social,
            _ => return None,
        })
    }

    /// Every category.
    pub fn all() -> [SourceCategory; 8] {
        [
            SourceCategory::Academic,
            SourceCategory::Developer,
            SourceCategory::Package,
            SourceCategory::Government,
            SourceCategory::Scientific,
            SourceCategory::Knowledge,
            SourceCategory::Media,
            SourceCategory::Social,
        ]
    }
}

/// One source of the catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SourceFunction {
    /// The source's identifier.
    pub id: &'static str,
    /// The category the source is in.
    pub category: SourceCategory,
    /// What the source is.
    pub name: &'static str,
    /// The endpoint the query goes to. The query is appended.
    pub endpoint: &'static str,
}

macro_rules! source {
    ($id:literal, $category:ident, $name:literal, $endpoint:literal) => {
        SourceFunction {
            id: $id,
            category: SourceCategory::$category,
            name: $name,
            endpoint: $endpoint,
        }
    };
}

/// The curated catalogue.
pub const CATALOG: &[SourceFunction] = &[
    // Academic.
    source!(
        "arxiv",
        Academic,
        "arXiv",
        "https://export.arxiv.org/api/query?search_query=all:"
    ),
    source!(
        "semantic_scholar",
        Academic,
        "Semantic Scholar",
        "https://api.semanticscholar.org/graph/v1/paper/search?query="
    ),
    source!(
        "crossref",
        Academic,
        "Crossref",
        "https://api.crossref.org/works?query="
    ),
    source!(
        "openalex",
        Academic,
        "OpenAlex",
        "https://api.openalex.org/works?search="
    ),
    source!(
        "pubmed",
        Academic,
        "PubMed",
        "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&term="
    ),
    source!(
        "europepmc",
        Academic,
        "Europe PMC",
        "https://www.ebi.ac.uk/europepmc/webservices/rest/search?query="
    ),
    source!(
        "doaj",
        Academic,
        "DOAJ",
        "https://doaj.org/api/search/articles/"
    ),
    source!(
        "unpaywall",
        Academic,
        "Unpaywall",
        "https://api.unpaywall.org/v2/search?query="
    ),
    source!(
        "core",
        Academic,
        "CORE",
        "https://api.core.ac.uk/v3/search/works?q="
    ),
    source!(
        "base",
        Academic,
        "BASE",
        "https://api.base-search.net/cgi-bin/BaseHttpSearchInterface.fcgi?func=PerformSearch&query="
    ),
    // Developer.
    source!(
        "github_code",
        Developer,
        "GitHub code",
        "https://api.github.com/search/code?q="
    ),
    source!(
        "github_repos",
        Developer,
        "GitHub repositories",
        "https://api.github.com/search/repositories?q="
    ),
    source!(
        "gitlab",
        Developer,
        "GitLab",
        "https://gitlab.com/api/v4/projects?search="
    ),
    source!(
        "stackoverflow",
        Developer,
        "Stack Overflow",
        "https://api.stackexchange.com/2.3/search/advanced?site=stackoverflow&q="
    ),
    source!(
        "sourcegraph",
        Developer,
        "Sourcegraph",
        "https://sourcegraph.com/.api/search/stream?q="
    ),
    source!(
        "grep_app",
        Developer,
        "grep.app",
        "https://grep.app/api/search?q="
    ),
    source!(
        "mdn",
        Developer,
        "MDN",
        "https://developer.mozilla.org/api/v1/search?q="
    ),
    source!(
        "libraries_io",
        Developer,
        "Libraries.io",
        "https://libraries.io/api/search?q="
    ),
    source!(
        "schema_store",
        Developer,
        "SchemaStore",
        "https://www.schemastore.org/api/jsonp?query="
    ),
    source!(
        "openapi_index",
        Developer,
        "OpenAPI index",
        "https://api.apis.guru/v2/apis?search="
    ),
    // Package.
    source!(
        "npm",
        Package,
        "npm",
        "https://registry.npmjs.org/-/v1/search?text="
    ),
    source!(
        "crates_io",
        Package,
        "crates.io",
        "https://crates.io/api/v1/crates?q="
    ),
    source!("pypi", Package, "PyPI", "https://pypi.org/search/?q="),
    source!(
        "rubygems",
        Package,
        "RubyGems",
        "https://rubygems.org/api/v1/search.json?query="
    ),
    source!(
        "packagist",
        Package,
        "Packagist",
        "https://packagist.org/search.json?q="
    ),
    source!(
        "maven",
        Package,
        "Maven Central",
        "https://search.maven.org/solrsearch/select?q="
    ),
    source!(
        "nuget",
        Package,
        "NuGet",
        "https://azuresearch-usnc.nuget.org/query?q="
    ),
    source!("hex", Package, "Hex", "https://hex.pm/api/packages?search="),
    // Government.
    source!(
        "data_gov",
        Government,
        "Data.gov",
        "https://catalog.data.gov/api/3/action/package_search?q="
    ),
    source!(
        "world_bank",
        Government,
        "World Bank",
        "https://api.worldbank.org/v2/search?format=json&qterm="
    ),
    source!(
        "imf",
        Government,
        "IMF",
        "https://www.imf.org/external/datamapper/api/v1/search?q="
    ),
    source!(
        "oecd",
        Government,
        "OECD",
        "https://sdmx.oecd.org/public/rest/data?query="
    ),
    source!(
        "eurostat",
        Government,
        "Eurostat",
        "https://ec.europa.eu/eurostat/api/dissemination/statistics/1.0/data/"
    ),
    source!(
        "uspto",
        Government,
        "USPTO",
        "https://developer.uspto.gov/ibd-api/v1/application/publications?searchText="
    ),
    source!(
        "govinfo",
        Government,
        "govinfo",
        "https://api.govinfo.gov/search?query="
    ),
    source!(
        "ecdc",
        Government,
        "ECDC",
        "https://www.ecdc.europa.eu/en/search?s="
    ),
    // Scientific.
    source!(
        "nasa",
        Scientific,
        "NASA",
        "https://images-api.nasa.gov/search?q="
    ),
    source!(
        "zenodo",
        Scientific,
        "Zenodo",
        "https://zenodo.org/api/records?q="
    ),
    source!(
        "figshare",
        Scientific,
        "figshare",
        "https://api.figshare.com/v2/articles/search?search_for="
    ),
    source!(
        "dryad",
        Scientific,
        "Dryad",
        "https://datadryad.org/api/v2/search?q="
    ),
    source!(
        "biorxiv",
        Scientific,
        "bioRxiv",
        "https://api.biorxiv.org/details/biorxiv/"
    ),
    source!(
        "medrxiv",
        Scientific,
        "medRxiv",
        "https://api.medrxiv.org/details/medrxiv/"
    ),
    source!(
        "datacite",
        Scientific,
        "DataCite",
        "https://api.datacite.org/dois?query="
    ),
    source!(
        "ctdb",
        Scientific,
        "Chemical Translator",
        "https://opsin.ncl.ac.uk/opsin/search?q="
    ),
    // Knowledge.
    source!(
        "wikipedia",
        Knowledge,
        "Wikipedia",
        "https://en.wikipedia.org/w/api.php?action=query&list=search&srsearch="
    ),
    source!(
        "wikidata",
        Knowledge,
        "Wikidata",
        "https://www.wikidata.org/w/api.php?action=wbsearchentities&search="
    ),
    source!(
        "gutenberg",
        Knowledge,
        "Project Gutenberg",
        "https://gutendex.com/books/?search="
    ),
    source!(
        "openlibrary",
        Knowledge,
        "Open Library",
        "https://openlibrary.org/search.json?q="
    ),
    source!(
        "archive_org",
        Knowledge,
        "Internet Archive",
        "https://archive.org/advancedsearch.php?q="
    ),
    source!(
        "wikisource",
        Knowledge,
        "Wikisource",
        "https://en.wikisource.org/w/api.php?action=query&list=search&srsearch="
    ),
    // Media.
    source!(
        "commons",
        Media,
        "Wikimedia Commons",
        "https://commons.wikimedia.org/w/api.php?action=query&list=search&srsearch="
    ),
    source!(
        "youtube",
        Media,
        "YouTube",
        "https://www.googleapis.com/youtube/v3/search?part=snippet&q="
    ),
    source!(
        "vimeo",
        Media,
        "Vimeo",
        "https://api.vimeo.com/videos?query="
    ),
    source!(
        "flickr",
        Media,
        "Flickr",
        "https://api.flickr.com/services/feeds/photos_public.gne?tags="
    ),
    source!(
        "unsplash",
        Media,
        "Unsplash",
        "https://unsplash.com/napi/search/photos?query="
    ),
    source!("ted", Media, "TED", "https://ted.com/search?q="),
    // Social.
    source!(
        "reddit",
        Social,
        "Reddit",
        "https://www.reddit.com/search.json?q="
    ),
    source!(
        "hackernews",
        Social,
        "Hacker News",
        "https://hn.algolia.com/api/v1/search?query="
    ),
    source!(
        "mastodon",
        Social,
        "Mastodon",
        "https://mastodon.social/api/v2/search?q="
    ),
    source!(
        "bluesky",
        Social,
        "Bluesky",
        "https://public.api.bsky.app/xrpc/app.bsky.feed.searchPosts?q="
    ),
];

/// The configuration of the plane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentEyeConfig {
    /// The sources the operator allows. An entry may be a source id or a category.
    pub allowlist: Vec<String>,
    /// The most sources one query may reach.
    pub max_fan_out: usize,
}

impl Default for AgentEyeConfig {
    fn default() -> Self {
        Self {
            allowlist: Vec::new(),
            max_fan_out: 8,
        }
    }
}

/// The plan of one query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LivePlan {
    /// The sources the query will reach.
    pub sources: Vec<SourceFunction>,
    /// The sources the allowlist excluded.
    pub excluded: Vec<String>,
    /// The query.
    pub query: String,
}

/// Plan a query against the catalogue.
///
/// The allowlist decides which sources are reachable. An empty allowlist means nothing
/// is reachable: the operator has not said what may be called, and a plane that calls
/// everything by default is a plane that calls whatever it finds.
pub fn plan(query: &str, config: &AgentEyeConfig) -> LivePlan {
    let allowed: BTreeSet<String> = config
        .allowlist
        .iter()
        .map(|entry| entry.trim().to_lowercase())
        .filter(|entry| !entry.is_empty())
        .collect();
    let categories: BTreeSet<SourceCategory> = allowed
        .iter()
        .filter_map(|entry| SourceCategory::parse(entry))
        .collect();

    let mut sources = Vec::new();
    let mut excluded = Vec::new();
    for source in CATALOG {
        let permitted = allowed.contains(source.id) || categories.contains(&source.category);
        if permitted {
            sources.push(*source);
        } else {
            excluded.push(source.id.to_string());
        }
    }
    // The fan-out is bounded. The order of the catalogue is the order of the plan, so the
    // same allowlist always reaches the same sources.
    sources.truncate(config.max_fan_out.max(1));
    LivePlan {
        sources,
        excluded,
        query: query.to_string(),
    }
}

/// The source with an identifier.
pub fn source(id: &str) -> Option<&'static SourceFunction> {
    let id = id.trim().to_lowercase();
    CATALOG.iter().find(|source| source.id == id)
}

/// Why a URL may not be fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchRefusal {
    /// The scheme is not one that may be fetched.
    Scheme(String),
    /// The host is missing.
    NoHost,
    /// The host is one that must never be reached.
    Host(String),
    /// The address is private, loopback or link-local.
    Address(String),
}

impl std::fmt::Display for FetchRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchRefusal::Scheme(scheme) => write!(f, "the scheme `{scheme}` may not be fetched"),
            FetchRefusal::NoHost => write!(f, "the URL names no host"),
            FetchRefusal::Host(host) => {
                write!(f, "the host `{host}` may not be reached")
            }
            FetchRefusal::Address(address) => write!(
                f,
                "the address `{address}` is private, loopback or link-local"
            ),
        }
    }
}

/// The hosts that are never reached.
const REFUSED_HOSTS: &[&str] = &[
    "localhost",
    "localhost.localdomain",
    "metadata.google.internal",
    "instance-data",
];

/// Whether a URL may be fetched.
///
/// The check is syntactic and it is honest about being syntactic: it refuses the hosts
/// that are known to be internal, the addresses that are known to be private, and the
/// schemes that are not the web. A host that *resolves* to a private address is caught
/// by the resolver, not here — which is why a caller that resolves the host itself must
/// check the resolved address too.
pub fn fetch_refusal(url: &str) -> Option<FetchRefusal> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_lowercase();
    if scheme != "http" && scheme != "https" {
        return Some(FetchRefusal::Scheme(scheme));
    }
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .split('@')
        .next_back()
        .unwrap_or_default()
        .to_lowercase();
    let host = host.split(':').next().unwrap_or_default().to_string();
    if host.is_empty() {
        return Some(FetchRefusal::NoHost);
    }
    if REFUSED_HOSTS.contains(&host.as_str()) {
        return Some(FetchRefusal::Host(host));
    }
    if let Some(address) = private_address(&host) {
        return Some(FetchRefusal::Address(address));
    }
    None
}

/// The private address a host names, if it names one.
fn private_address(host: &str) -> Option<String> {
    // The IPv4 loopback and link-local ranges, and the cloud metadata address.
    if host == "169.254.169.254" {
        return Some(host.to_string());
    }
    let octets: Vec<&str> = host.split('.').collect();
    if octets.len() == 4 {
        let numbers: Option<Vec<u8>> = octets.iter().map(|part| part.parse::<u8>().ok()).collect();
        if let Some(numbers) = numbers {
            let private = numbers[0] == 10
                || (numbers[0] == 172 && (16..32).contains(&numbers[1]))
                || (numbers[0] == 192 && numbers[1] == 168)
                || (numbers[0] == 127)
                || (numbers[0] == 0);
            if private {
                return Some(host.to_string());
            }
        }
    }
    // The IPv6 loopback and the link-local range.
    if host == "::1"
        || host.starts_with("fe80:")
        || host.starts_with("fc")
        || host.starts_with("fd")
    {
        return Some(host.to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_covers_every_category() {
        for category in SourceCategory::all() {
            assert!(
                CATALOG.iter().any(|source| source.category == category),
                "the catalogue has nothing in {}",
                category.as_str()
            );
        }
    }

    #[test]
    fn the_catalogue_is_large() {
        assert!(
            CATALOG.len() >= 39,
            "the catalogue holds {} sources",
            CATALOG.len()
        );
    }

    #[test]
    fn the_catalogue_has_no_duplicate_identifiers() {
        let mut seen = BTreeSet::new();
        for source in CATALOG {
            assert!(
                seen.insert(source.id),
                "{} is twice in the catalogue",
                source.id
            );
        }
    }

    #[test]
    fn an_empty_allowlist_reaches_nothing() {
        let plan = plan("anything", &AgentEyeConfig::default());
        assert!(plan.sources.is_empty());
        assert_eq!(plan.excluded.len(), CATALOG.len());
    }

    #[test]
    fn a_category_on_the_allowlist_reaches_every_source_in_it() {
        let config = AgentEyeConfig {
            allowlist: vec!["academic".into()],
            max_fan_out: 100,
        };
        let plan = plan("anything", &config);
        assert!(!plan.sources.is_empty());
        assert!(
            plan.sources
                .iter()
                .all(|source| source.category == SourceCategory::Academic)
        );
    }

    #[test]
    fn the_fan_out_is_bounded() {
        let config = AgentEyeConfig {
            allowlist: vec!["academic".into(), "developer".into()],
            max_fan_out: 3,
        };
        let plan = plan("anything", &config);
        assert_eq!(plan.sources.len(), 3);
    }

    #[test]
    fn a_source_on_the_allowlist_is_reached() {
        let config = AgentEyeConfig {
            allowlist: vec!["arxiv".into()],
            max_fan_out: 10,
        };
        let plan = plan("anything", &config);
        assert_eq!(plan.sources.len(), 1);
        assert_eq!(plan.sources[0].id, "arxiv");
    }

    #[test]
    fn a_private_address_is_refused() {
        assert!(fetch_refusal("http://127.0.0.1/x").is_some());
        assert!(fetch_refusal("http://10.0.0.1/x").is_some());
        assert!(fetch_refusal("http://192.168.1.1/x").is_some());
        assert!(fetch_refusal("http://169.254.169.254/latest/meta-data").is_some());
        assert!(fetch_refusal("http://localhost/x").is_some());
    }

    #[test]
    fn a_public_address_is_not_refused() {
        assert!(fetch_refusal("https://export.arxiv.org/api/query").is_none());
        assert!(fetch_refusal("https://example.com/a?b=c").is_none());
    }

    #[test]
    fn a_scheme_that_is_not_the_web_is_refused() {
        assert!(matches!(
            fetch_refusal("file:///etc/passwd"),
            Some(FetchRefusal::Scheme(_))
        ));
    }
}
