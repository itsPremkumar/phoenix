//! The shared HTTP client for live web access.
//!
//! Every free source on the web is shared infrastructure: the operators ask for low
//! volume, an identifying user agent and honest backoff. This module is where those
//! requests are made, so the politeness is a property of the client rather than a
//! rule each backend has to remember.
//!
//! The client provides four things the backends need and no backend should reimplement:
//!
//! * **A guard** that refuses a URL which points back at the machine running Phoenix.
//! * **A per-host spacing rule**, so two backends never hit the same host at once.
//! * **A circuit breaker**, so a host that is rate limiting us is left alone for a while
//!   instead of being retried on every single query.
//! * **A conditional cache**, so asking for the same page twice does not ask the server
//!   twice.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use tokio::sync::Mutex as AsyncMutex;
use tokio::time::sleep;

/// The default identifying user agent.
///
/// Wikimedia (Wikipedia, Wikidata, the query service) returns `403` to a generic user
/// agent and `200` to a descriptive one, so the descriptive form is the default and the
/// browser-like form is opt-in for the engines that block unknown agents outright.
pub const DEFAULT_USER_AGENT: &str =
    "phoenix-web/0.1 (+https://github.com/itsPremkumar/phoenix; phoenix@example.org)";

/// A browser-like user agent, for the engines that refuse unknown agents.
pub const BROWSER_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
Chrome/131.0.0.0 Safari/537.36";

/// The largest response body the client will read.
pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

/// Errors raised by the live web client.
#[derive(Debug, thiserror::Error)]
pub enum WebError {
    /// The URL is not one the client may fetch.
    #[error("{0}")]
    Guard(String),
    /// The request failed at the transport level.
    #[error("the request failed: {0}")]
    Request(String),
    /// The server answered with a status the caller did not expect.
    #[error("the server answered with status {status}")]
    Status {
        /// The status code.
        status: u16,
        /// A short excerpt of the body, when there was one.
        excerpt: String,
    },
    /// The response could not be decoded.
    #[error("the response could not be read: {0}")]
    Decode(String),
    /// The host is in a cooldown after repeated failures.
    #[error("{host} is in a cooldown after repeated failures")]
    CircuitOpen {
        /// The host that is cooling down.
        host: String,
    },
    /// The request took longer than the caller allowed.
    #[error("the request timed out")]
    Timeout,
}

impl From<String> for WebError {
    fn from(reason: String) -> Self {
        WebError::Guard(reason)
    }
}

/// A response the client read.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    /// The status code.
    pub status: u16,
    /// The final URL, after redirects.
    pub url: String,
    /// The `Content-Type` header, lowercased.
    pub content_type: String,
    /// The response body, capped at [`MAX_RESPONSE_BYTES`].
    pub body: Vec<u8>,
    /// Whether the body was cut at the cap.
    pub truncated: bool,
    /// The `ETag` of the response, when it had one.
    pub etag: Option<String>,
    /// The `Last-Modified` of the response, when it had one.
    pub last_modified: Option<String>,
}

impl HttpResponse {
    /// The body as text, lossily decoded.
    pub fn text(&self) -> String {
        decode_bytes(&self.body)
    }

    /// The body parsed as JSON.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, WebError> {
        serde_json::from_slice(&self.body).map_err(|error| WebError::Decode(error.to_string()))
    }
}

/// Decode a byte body as text.
///
/// The charset is read from the `Content-Type` when the caller has it; otherwise UTF-8
/// with lossy replacement is used, because a page that is not UTF-8 is still mostly
/// readable and dropping the page entirely is worse than a few replacement characters.
pub fn decode_bytes(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A per-host record.
#[derive(Debug, Default)]
struct HostState {
    /// When the last request to this host finished.
    last_request: Option<Instant>,
    /// How many consecutive failures the host has produced.
    failures: u32,
    /// When the host's cooldown ends.
    open_until: Option<Instant>,
}

/// A cached response, kept for the conditional request.
#[derive(Debug, Clone)]
struct CachedResponse {
    etag: Option<String>,
    last_modified: Option<String>,
    body: Vec<u8>,
    content_type: String,
    url: String,
}

/// How the client behaves.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// The identifying user agent.
    pub user_agent: String,
    /// The minimum spacing between two requests to the same host.
    pub min_host_interval: Duration,
    /// How many times a failed request is retried.
    pub max_retries: u32,
    /// The base delay for the retry backoff.
    pub backoff_base: Duration,
    /// How long a host stays in cooldown after repeated failures.
    pub cooldown: Duration,
    /// The longest a single request may take.
    pub timeout: Duration,
    /// The largest body that is read.
    pub max_bytes: usize,
    /// Whether responses may be cached and revalidated.
    pub cache: bool,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            user_agent: DEFAULT_USER_AGENT.to_string(),
            min_host_interval: Duration::from_millis(350),
            max_retries: 2,
            backoff_base: Duration::from_millis(600),
            cooldown: Duration::from_secs(30),
            timeout: Duration::from_secs(20),
            max_bytes: MAX_RESPONSE_BYTES,
            cache: true,
        }
    }
}

/// The shared client for live web access.
///
/// The client is cheap to clone: the state lives behind an `Arc`, so several backends
/// can share one client and therefore one politeness budget per host.
#[derive(Debug, Clone)]
pub struct WebClient {
    inner: std::sync::Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    client: reqwest::Client,
    form_client: reqwest::Client,
    config: ClientConfig,
    hosts: Mutex<HashMap<String, HostState>>,
    cache: AsyncMutex<HashMap<String, CachedResponse>>,
}

/// DNS resolver that pins each hostname to addresses vetted before the HTTP
/// connector can open a socket. Reqwest retains the returned address set for
/// the connection attempt instead of resolving the hostname again downstream.
#[derive(Debug)]
struct PublicNetworkResolver;

impl reqwest::dns::Resolve for PublicNetworkResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addresses = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)?;
            let public = filter_public_addresses(addresses);
            if public.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "host resolved only to non-public addresses",
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }
            Ok(Box::new(public.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

fn filter_public_addresses(addresses: impl IntoIterator<Item = SocketAddr>) -> Vec<SocketAddr> {
    addresses
        .into_iter()
        .filter(|address| is_public_address(address.ip()))
        .collect()
}

fn is_public_address(address: IpAddr) -> bool {
    if crate::url_policy::host_is_private(&address.to_string())
        || address.is_unspecified()
        || address.is_loopback()
        || address.is_multicast()
    {
        return false;
    }

    match address {
        IpAddr::V4(ip) => {
            let value = u32::from(ip);
            let in_cidr = |network: u32, prefix: u32| value & prefix == network & prefix;
            !ip.is_broadcast()
                && !in_cidr(u32::from_be_bytes([192, 0, 0, 0]), u32::MAX << 8)
                && !in_cidr(u32::from_be_bytes([192, 0, 2, 0]), u32::MAX << 8)
                && !in_cidr(u32::from_be_bytes([192, 88, 99, 0]), u32::MAX << 8)
                && !in_cidr(u32::from_be_bytes([198, 18, 0, 0]), u32::MAX << 17)
                && !in_cidr(u32::from_be_bytes([198, 51, 100, 0]), u32::MAX << 8)
                && !in_cidr(u32::from_be_bytes([203, 0, 113, 0]), u32::MAX << 8)
                && value & (u32::MAX << 4) != u32::from_be_bytes([240, 0, 0, 0])
        }
        IpAddr::V6(ip) => {
            let segments = ip.segments();
            // Global unicast is currently assigned from 2000::/3. This also
            // excludes link-local, unique-local, mapped and reserved ranges.
            segments[0] & 0xe000 == 0x2000 && !(segments[0] == 0x2001 && segments[1] == 0x0db8)
        }
    }
}

impl WebClient {
    /// Build a client with the default configuration.
    pub fn new() -> Result<Self, WebError> {
        Self::with_config(ClientConfig::default())
    }

    /// Build a client with an explicit configuration.
    pub fn with_config(config: ClientConfig) -> Result<Self, WebError> {
        let client = reqwest::Client::builder()
            .timeout(config.timeout)
            .user_agent(config.user_agent.clone())
            // Ambient proxy variables can resolve the destination outside our
            // vetted resolver, so only an explicitly configured transport may
            // introduce a proxy in the future.
            .no_proxy()
            .dns_resolver(std::sync::Arc::new(PublicNetworkResolver))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 10 {
                    return attempt.error(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "too many redirects",
                    ));
                }
                match guard::check_url(attempt.url().as_str()) {
                    Ok(()) => attempt.follow(),
                    Err(_) => attempt.error(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "redirect target blocked by URL policy",
                    )),
                }
            }))
            .default_headers(default_headers())
            .build()
            .map_err(|error| WebError::Request(error.to_string()))?;
        let form_client = reqwest::Client::builder()
            .timeout(config.timeout)
            .user_agent(config.user_agent.clone())
            .no_proxy()
            .dns_resolver(std::sync::Arc::new(PublicNetworkResolver))
            .redirect(reqwest::redirect::Policy::none())
            .default_headers(default_headers())
            .build()
            .map_err(|error| WebError::Request(error.to_string()))?;
        Ok(Self {
            inner: std::sync::Arc::new(Inner {
                client,
                form_client,
                config,
                hosts: Mutex::new(HashMap::new()),
                cache: AsyncMutex::new(HashMap::new()),
            }),
        })
    }

    /// The configuration in force.
    pub fn config(&self) -> &ClientConfig {
        &self.inner.config
    }

    /// The underlying request client, for a caller that needs full control.
    pub fn raw(&self) -> &reqwest::Client {
        &self.inner.client
    }

    /// Fetch a URL and return the response.
    pub async fn get(&self, url: &str) -> Result<HttpResponse, WebError> {
        self.send(url, &[]).await
    }

    /// Fetch a URL with extra headers.
    pub async fn get_with_headers(
        &self,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<HttpResponse, WebError> {
        self.send(url, headers).await
    }

    /// Fetch a URL and parse the response as JSON.
    pub async fn get_json<T: DeserializeOwned>(&self, url: &str) -> Result<T, WebError> {
        self.get(url).await?.json()
    }

    /// Fetch a URL and return the body as text.
    pub async fn get_text(&self, url: &str) -> Result<String, WebError> {
        Ok(self.get(url).await?.text())
    }

    /// Post a form body and return the response.
    pub async fn post_form(
        &self,
        url: &str,
        form: &[(&str, &str)],
    ) -> Result<HttpResponse, WebError> {
        guard::check_url(url)?;
        let host = host_of(url)?;
        self.wait_for_host(&host).await?;
        let mut attempt = 0u32;
        loop {
            let response = self
                .inner
                .form_client
                .post(url)
                .form(form)
                .send()
                .await
                .map_err(|error| map_request_error(&error))?;
            let status = response.status().as_u16();
            if (300..400).contains(&status) {
                return Err(WebError::Guard(
                    "the form endpoint redirected; submitted data was not forwarded".into(),
                ));
            }
            if is_retryable(status) && attempt < self.inner.config.max_retries {
                attempt += 1;
                self.note_failure(&host);
                sleep(self.backoff(attempt)).await;
                continue;
            }
            self.note_success(&host);
            return self.read_response(response, url).await;
        }
    }

    /// Run one request with retries and the host's politeness rules.
    async fn send(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, WebError> {
        guard::check_url(url)?;
        let host = host_of(url)?;
        if self.is_open(&host) {
            return Err(WebError::CircuitOpen { host });
        }
        let mut attempt = 0u32;
        loop {
            self.wait_for_host(&host).await?;
            let mut request = self.inner.client.get(url);
            for (name, value) in headers {
                request = request.header(*name, *value);
            }
            if self.inner.config.cache {
                let (etag, modified) = self.cached_validators(url).await;
                if let Some(etag) = &etag {
                    request = request.header("If-None-Match", etag);
                }
                if let Some(modified) = &modified {
                    request = request.header("If-Modified-Since", modified);
                }
            }
            let response = match request.send().await {
                Ok(response) => response,
                Err(error) => {
                    let error = map_request_error(&error);
                    if attempt < self.inner.config.max_retries && is_retryable_error(&error) {
                        attempt += 1;
                        self.note_failure(&host);
                        sleep(self.backoff(attempt)).await;
                        continue;
                    }
                    return Err(error);
                }
            };
            let status = response.status().as_u16();
            if status == 304 {
                if let Some(cached) = self.cached(url).await {
                    return Ok(HttpResponse {
                        status: 200,
                        url: cached.url,
                        content_type: cached.content_type,
                        body: cached.body,
                        truncated: false,
                        etag: cached.etag,
                        last_modified: cached.last_modified,
                    });
                }
            }
            if is_retryable(status) && attempt < self.inner.config.max_retries {
                attempt += 1;
                self.note_failure(&host);
                sleep(self.backoff(attempt)).await;
                continue;
            }
            self.note_success(&host);
            let result = self.read_response(response, url).await;
            if let Ok(ref response) = result {
                if response.status < 400 && self.inner.config.cache {
                    self.store(url, response).await;
                }
            }
            return result;
        }
    }

    /// Read a response body, capped at the configured limit.
    async fn read_response(
        &self,
        response: reqwest::Response,
        url: &str,
    ) -> Result<HttpResponse, WebError> {
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let etag = header_string(&response, "etag");
        let last_modified = header_string(&response, "last-modified");
        let final_url = response.url().to_string();
        let mut body = Vec::new();
        let mut truncated = false;
        let mut stream = response.bytes_stream();
        use futures_util::StreamExt;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|error| WebError::Request(error.to_string()))?;
            if body.len() + chunk.len() > self.inner.config.max_bytes {
                let room = self.inner.config.max_bytes.saturating_sub(body.len());
                body.extend_from_slice(&chunk[..room]);
                truncated = true;
                break;
            }
            body.extend_from_slice(&chunk);
        }
        Ok(HttpResponse {
            status,
            url: if final_url.is_empty() {
                url.to_string()
            } else {
                final_url
            },
            content_type,
            body,
            truncated,
            etag,
            last_modified,
        })
    }

    /// Wait until the host is allowed to receive another request.
    async fn wait_for_host(&self, host: &str) -> Result<(), WebError> {
        let interval = self.inner.config.min_host_interval;
        loop {
            let wait = {
                let mut hosts = self.lock_hosts();
                let state = hosts.entry(host.to_string()).or_default();
                match state.last_request {
                    Some(last) => {
                        let elapsed = last.elapsed();
                        if elapsed >= interval {
                            state.last_request = Some(Instant::now());
                            None
                        } else {
                            Some(interval - elapsed)
                        }
                    }
                    None => {
                        state.last_request = Some(Instant::now());
                        None
                    }
                }
            };
            match wait {
                Some(duration) => sleep(duration).await,
                None => return Ok(()),
            }
        }
    }

    /// Whether the host is in a cooldown.
    fn is_open(&self, host: &str) -> bool {
        let hosts = self.lock_hosts();
        let Some(state) = hosts.get(host) else {
            return false;
        };
        match state.open_until {
            Some(until) => Instant::now() < until,
            None => false,
        }
    }

    /// Record a failure and open the host's cooldown when it fails too often.
    fn note_failure(&self, host: &str) {
        let mut hosts = self.lock_hosts();
        let state = hosts.entry(host.to_string()).or_default();
        state.failures = state.failures.saturating_add(1);
        if state.failures >= 3 {
            state.open_until = Some(Instant::now() + self.inner.config.cooldown);
            state.failures = 0;
        }
    }

    /// Record a success and clear the host's failure count.
    fn note_success(&self, host: &str) {
        let mut hosts = self.lock_hosts();
        let state = hosts.entry(host.to_string()).or_default();
        state.failures = 0;
        state.open_until = None;
    }

    /// The backoff delay for an attempt.
    fn backoff(&self, attempt: u32) -> Duration {
        let factor = 1u32 << attempt.saturating_sub(1).min(5);
        self.inner.config.backoff_base * factor
    }

    /// The cached validators for a URL.
    async fn cached_validators(&self, url: &str) -> (Option<String>, Option<String>) {
        let cache = self.inner.cache.lock().await;
        match cache.get(url) {
            Some(entry) => (entry.etag.clone(), entry.last_modified.clone()),
            None => (None, None),
        }
    }

    /// The cached response for a URL.
    async fn cached(&self, url: &str) -> Option<CachedResponse> {
        let cache = self.inner.cache.lock().await;
        cache.get(url).cloned()
    }

    /// Store a response for a later conditional request.
    async fn store(&self, url: &str, response: &HttpResponse) {
        let mut cache = self.inner.cache.lock().await;
        if cache.len() > 256 {
            cache.clear();
        }
        cache.insert(
            url.to_string(),
            CachedResponse {
                etag: response.etag.clone(),
                last_modified: response.last_modified.clone(),
                body: response.body.clone(),
                content_type: response.content_type.clone(),
                url: response.url.clone(),
            },
        );
    }

    /// Lock the host table, recovering from a poisoned lock.
    fn lock_hosts(&self) -> std::sync::MutexGuard<'_, HashMap<String, HostState>> {
        self.inner
            .hosts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Default for WebClient {
    fn default() -> Self {
        Self::new().unwrap_or_else(|_| {
            // The client builder only fails on a malformed configuration, and the default
            // configuration is well formed, so this branch is unreachable in practice.
            unreachable!("the default web client configuration must build")
        })
    }
}

/// Read a header as a string.
fn header_string(response: &reqwest::Response, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.to_string())
}

/// The host part of a URL.
fn host_of(url: &str) -> Result<String, WebError> {
    let parsed = url::Url::parse(url).map_err(|error| WebError::Guard(error.to_string()))?;
    Ok(parsed.host_str().unwrap_or_default().to_ascii_lowercase())
}

/// Whether a status is worth retrying.
fn is_retryable(status: u16) -> bool {
    status == 408
        || status == 429
        || status == 503
        || status == 504
        || (500..=599).contains(&status)
}

/// Whether a transport error is worth retrying.
fn is_retryable_error(error: &WebError) -> bool {
    matches!(error, WebError::Request(_) | WebError::Timeout)
}

/// Map a transport error onto a web error.
fn map_request_error(error: &reqwest::Error) -> WebError {
    if error.is_timeout() {
        return WebError::Timeout;
    }
    WebError::Request(error.to_string())
}

/// Guards against fetching a URL that points back at the machine.
pub mod guard {
    use super::is_public_address;
    use std::net::IpAddr;

    /// Check that a URL may be fetched.
    ///
    /// Only `http` and `https` are allowed. Private and metadata hosts, embedded URL
    /// credentials, and credential-bearing query parameters are refused by the shared
    /// URL policy. A tool that fetches a URL the operator did not name is a server-side
    /// request forgery waiting to happen.
    pub fn check_url(url: &str) -> Result<(), String> {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return Err("the URL must not be empty".into());
        }
        if trimmed.len() > 4096 {
            return Err("the URL is too long".into());
        }
        let parsed = url::Url::parse(trimmed)
            .map_err(|_| "the URL must be a valid absolute http(s) URL".to_string())?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err("the URL must start with http:// or https://".into());
        }
        if parsed.host_str().is_none() {
            return Err("the URL has no host".into());
        }
        if let Some(error) = crate::url_policy::evaluate_url_safety(parsed.as_str(), false) {
            return Err(error.message);
        }
        if let Some(host) = parsed.host_str() {
            let host = host.trim_start_matches('[').trim_end_matches(']');
            if let Ok(address) = host.parse::<IpAddr>() {
                if !is_public_address(address) {
                    return Err("the URL points at a non-public address".into());
                }
            }
        }
        Ok(())
    }
}

fn default_headers() -> reqwest::header::HeaderMap {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::ACCEPT_LANGUAGE,
        reqwest::header::HeaderValue::from_static("en-US,en;q=0.9"),
    );
    headers
}

/// Percent-encode a query value.
pub fn encode_query_value(value: &str) -> String {
    const ALPHANUMERIC: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'~');
    percent_encoding::utf8_percent_encode(value, ALPHANUMERIC).to_string()
}

/// Percent-decode a value, leaving a malformed escape alone.
pub fn decode_query_value(value: &str) -> String {
    percent_encoding::percent_decode_str(value)
        .decode_utf8_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_public_https_url_is_allowed() {
        assert!(guard::check_url("https://example.com/page").is_ok());
    }

    #[test]
    fn a_private_address_is_refused() {
        for url in [
            "http://127.0.0.1/admin",
            "http://localhost:8080/",
            "http://192.168.1.1/",
            "http://10.0.0.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::1]/",
            "http://172.16.0.1/",
            "http://127.1/",
            "http://0x7f000001/",
            "http://2130706433/",
            "http://192.0.2.1/",
            "http://[2001:db8::1]/",
            "http://[fe80::1]/",
            "https://user:secret@example.com/",
        ] {
            assert!(guard::check_url(url).is_err(), "{url} must be refused");
        }
    }

    #[test]
    fn dns_resolution_keeps_only_public_addresses() {
        let addresses: [SocketAddr; 8] = [
            "8.8.8.8:0".parse().unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            "169.254.10.1:0".parse().unwrap(),
            "192.0.2.1:0".parse().unwrap(),
            "[::1]:0".parse().unwrap(),
            "[fe80::1]:0".parse().unwrap(),
            "[2001:db8::1]:0".parse().unwrap(),
            "[2606:4700:4700::1111]:0".parse().unwrap(),
        ];
        let filtered = filter_public_addresses(addresses);

        assert_eq!(filtered.len(), 2);
        assert!(filtered
            .iter()
            .any(|address| address.ip().to_string() == "8.8.8.8"));
        assert!(filtered
            .iter()
            .any(|address| address.ip().to_string() == "2606:4700:4700::1111"));
    }

    #[test]
    fn dns_resolution_fails_closed_when_no_public_address_exists() {
        let addresses: [SocketAddr; 2] =
            ["127.0.0.1:0".parse().unwrap(), "[::1]:0".parse().unwrap()];
        assert!(filter_public_addresses(addresses).is_empty());
    }

    #[tokio::test]
    async fn resolver_rejects_a_hostname_that_resolves_only_to_loopback() {
        use reqwest::dns::Resolve;

        let name = "localhost"
            .parse::<reqwest::dns::Name>()
            .expect("localhost is a valid DNS name");
        let result = PublicNetworkResolver.resolve(name).await;

        assert!(result.is_err());
    }

    #[tokio::test]
    async fn form_posts_refuse_private_destinations_before_connecting() {
        let client = WebClient::new().expect("client construction should succeed");
        let error = client
            .post_form("http://127.1/", &[])
            .await
            .expect_err("private destinations must be blocked before a request");

        assert!(matches!(error, WebError::Guard(_)));
    }

    #[test]
    fn a_non_http_scheme_is_refused() {
        assert!(guard::check_url("file:///etc/passwd").is_err());
        assert!(guard::check_url("ftp://example.com/").is_err());
        assert!(guard::check_url("javascript:alert(1)").is_err());
        assert!(guard::check_url("data:text/html,hello").is_err());
    }

    #[test]
    fn an_empty_url_is_refused() {
        assert!(guard::check_url("   ").is_err());
    }

    #[test]
    fn query_values_are_encoded_and_decoded() {
        let encoded = encode_query_value("rust & cargo?");
        assert!(!encoded.contains(' '));
        assert!(!encoded.contains('&'));
        assert_eq!(decode_query_value(&encoded), "rust & cargo?");
    }

    #[test]
    fn a_retryable_status_is_recognised() {
        assert!(is_retryable(429));
        assert!(is_retryable(503));
        assert!(!is_retryable(200));
        assert!(!is_retryable(404));
    }
}
