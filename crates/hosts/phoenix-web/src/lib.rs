#![forbid(unsafe_code)]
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebOptions {
    pub user_agent: String,
    pub searxng_url: Option<String>,
    pub crawl_max_pages: usize,
    pub search: SearchOptions,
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
    pub fn with_searxng(mut self, url: impl Into<String>) -> Self {
        let url = url.into();
        self.searxng_url = Some(url.clone());
        self.search.searxng_url = Some(url);
        self
    }
}

#[derive(Debug, Clone)]
pub struct LiveWeb {
    client: WebClient,
    options: WebOptions,
}

impl LiveWeb {
    pub fn new(options: WebOptions) -> Result<Self, WebError> {
        let client = WebClient::with_config(ClientConfig {
            user_agent: options.user_agent.clone(),
            ..ClientConfig::default()
        })?;
        Ok(Self { client, options })
    }

    pub fn options(&self) -> &WebOptions {
        &self.options
    }

    pub fn client(&self) -> &WebClient {
        &self.client
    }

    pub async fn search(&self, query: &str, options: Option<SearchOptions>) -> SearchReport {
        let mut options = options.unwrap_or_else(|| self.options.search.clone());
        if options.searxng_url.is_none() {
            options.searxng_url = self.options.searxng_url.clone();
        }
        let engine = SearchEngine::new(self.client.clone());
        engine.search(query, &options).await
    }

    pub async fn read(&self, url: &str) -> Result<FetchedPage, WebError> {
        fetch::fetch(&self.client, url, &self.options.fetch).await
    }

    pub async fn read_with(
        &self,
        url: &str,
        options: FetchOptions,
    ) -> Result<FetchedPage, WebError> {
        fetch::fetch(&self.client, url, &options).await
    }

    pub async fn crawl(&self, url: &str, options: CrawlOptions) -> Result<CrawlResult, String> {
        crawl::crawl(&self.client, url, &options).await
    }
}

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
