//! The keyless live web.
//!
//! Phoenix can reach the live web without an account, an API key or a paid service.
//! This crate is the part of Phoenix that does it.
//!
//! The live web is not one service, so the crate is not one client. It is a set of
//! small pieces, each of which knows one thing well:
//!
//! * [`search`] — a chain of keyless backends, ordered by how much they can be trusted
//!   to answer, that stops as soon as it has enough results.
//! * [`fetch`] — a cascade that reads a page: fetch it, reduce it, and only ask a
//!   reader service or start a browser when the page turns out to be a shell.
//! * [`crawl`] — a bounded, polite crawl that reads `robots.txt` first and uses the
//!   site's own sitemap when it has one.
//! * [`robots`], [`sitemap`], [`feeds`] — the site's own declarations of what it wants
//!   crawled and where its content lives.
//! * [`archive`] — the Internet Archive and the Common Crawl, for the pages that are
//!   gone.
//! * [`browser`] — a local headless browser, for the pages that need JavaScript.
//!
//! The rules the whole crate obeys:
//!
//! * **No key is ever required.** A source that needs a key is not in the catalogue.
//! * **The request identifies itself.** A descriptive user agent is sent by default,
//!   because the large public APIs (Wikimedia in particular) refuse anonymous ones.
//! * **The source is shared.** Requests to one host are spaced, failures back off, and a
//!   host that rate limits us is left alone for a while instead of being hammered.
//! * **The rules of the site are obeyed.** `robots.txt` is read before a crawl, and its
//!   rules and its crawl delay are followed.

pub mod archive;
pub mod crawl;
pub mod extract;
pub mod feeds;
pub mod fetch;
pub mod html;
pub mod http;
pub mod providers;
pub mod robots;
pub mod search;
pub mod sitemap;
pub mod url_policy;
pub mod web;
pub mod web_extract;
pub mod web_search;
pub mod xml;

#[cfg(feature = "browser")]
pub mod browser;

pub use crawl::{CrawlOptions, CrawlResult, CrawledPage};
pub use extract::{PageMeta, Readable};
pub use fetch::{FetchOptions, FetchedPage, ReadMethod};
pub use http::{ClientConfig, WebClient, WebError};
pub use providers::{source_catalogue, LiveSource};
pub use search::{
    ProviderId, ProviderKind, SearchEngine, SearchHit, SearchMode, SearchOptions, SearchReport,
};

/// The settings the live web runs under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebOptions {
    /// The identifying user agent.
    pub user_agent: String,
    /// The base URL of a self-hosted metasearch instance, when there is one.
    pub searxng_url: Option<String>,
    /// The most pages one crawl may read.
    pub crawl_max_pages: usize,
    /// How a search is set up.
    pub search: SearchOptions,
    /// How a page is read.
    pub fetch: FetchOptions,
}

impl Default for WebOptions {
    fn default() -> Self {
        Self {
            user_agent: http::DEFAULT_USER_AGENT.to_string(),
            searxng_url: None,
            crawl_max_pages: 10,
            search: SearchOptions::default(),
            fetch: FetchOptions::default(),
        }
    }
}

impl WebOptions {
    /// The options with a self-hosted metasearch instance in force.
    pub fn with_searxng(mut self, url: impl Into<String>) -> Self {
        let url = url.into();
        self.searxng_url = Some(url.clone());
        self.search.searxng_url = Some(url);
        self
    }
}

/// The live web, as one thing the tools can hold.
#[derive(Debug, Clone)]
pub struct LiveWeb {
    client: WebClient,
    options: WebOptions,
}

impl LiveWeb {
    /// Build the live web.
    pub fn new(options: WebOptions) -> Result<Self, WebError> {
        let client = WebClient::with_config(ClientConfig {
            user_agent: options.user_agent.clone(),
            ..ClientConfig::default()
        })?;
        Ok(Self { client, options })
    }

    /// The options in force.
    pub fn options(&self) -> &WebOptions {
        &self.options
    }

    /// The HTTP client.
    pub fn client(&self) -> &WebClient {
        &self.client
    }

    /// Search the live web.
    pub async fn search(&self, query: &str, options: Option<SearchOptions>) -> SearchReport {
        let mut options = options.unwrap_or_else(|| self.options.search.clone());
        if options.searxng_url.is_none() {
            options.searxng_url = self.options.searxng_url.clone();
        }
        let engine = SearchEngine::new(self.client.clone());
        engine.search(query, &options).await
    }

    /// Read a page.
    pub async fn read(&self, url: &str) -> Result<FetchedPage, WebError> {
        fetch::fetch(&self.client, url, &self.options.fetch).await
    }

    /// Read a page with the given options.
    pub async fn read_with(
        &self,
        url: &str,
        options: FetchOptions,
    ) -> Result<FetchedPage, WebError> {
        fetch::fetch(&self.client, url, &options).await
    }

    /// Crawl a site.
    pub async fn crawl(&self, url: &str, options: CrawlOptions) -> Result<CrawlResult, String> {
        crawl::crawl(&self.client, url, &options).await
    }
}

/// Phoenix Web Plugin (`phoenix.web`).
#[derive(Debug, Clone, Default)]
pub struct WebPlugin;

impl WebPlugin {
    pub const ID: &'static str = "phoenix.web";

    pub fn new() -> Self {
        Self
    }
}

#[async_trait::async_trait]
impl phoenix_plugin_sdk::PhoenixPlugin for WebPlugin {
    fn manifest(&self) -> phoenix_plugin_sdk::PluginManifest {
        let mut manifest =
            phoenix_plugin_sdk::PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(phoenix_plugin_sdk::PluginCategory::new("tools", "web"));
        manifest
            .capabilities
            .extend(["web.search".into(), "web.fetch".into(), "web.crawl".into()]);
        manifest.requested_permissions.insert("network.http".into());
        manifest
            .requested_permissions
            .insert("tools.register".into());
        manifest
    }

    async fn activate(&self, _context: phoenix_plugin_sdk::PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Web plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Web plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_live_web_builds() {
        let web = LiveWeb::new(WebOptions::default()).expect("the client builds");
        assert_eq!(web.options().user_agent, http::DEFAULT_USER_AGENT);
    }

    #[test]
    fn a_searxng_instance_is_carried_into_the_search_options() {
        let options = WebOptions::default().with_searxng("http://localhost:8080");
        assert_eq!(
            options.search.searxng_url.as_deref(),
            Some("http://localhost:8080")
        );
    }

    #[test]
    fn the_catalogue_has_no_source_that_needs_a_key() {
        for source in source_catalogue() {
            assert!(!source.needs_key, "{} must not require a key", source.name);
        }
    }
}
