use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use tokio::sync::Mutex as AsyncMutex;
use tokio::time::sleep;

pub const DEFAULT_USER_AGENT: &str =
    "phoenix-web/0.1 (+https://github.com/itsPremkumar/phoenix; phoenix@example.org)";

pub const BROWSER_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
Chrome/131.0.0.0 Safari/537.36";

pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum WebError {
    #[error("{0}")]
    Guard(String),
    #[error("the request failed: {0}")]
    Request(String),
    #[error("the server answered with status {status}")]
    Status {
        status: u16,
        excerpt: String,
    },
    #[error("the response could not be read: {0}")]
    Decode(String),
    #[error("{host} is in a cooldown after repeated failures")]
    CircuitOpen {
        host: String,
    },
    #[error("the request timed out")]
    Timeout,
}

impl From<String> for WebError {
    fn from(reason: String) -> Self {
        WebError::Guard(reason)
    }
}

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub url: String,
    pub content_type: String,
    pub body: Vec<u8>,
    pub truncated: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

impl HttpResponse {
    pub fn text(&self) -> String {
        decode_bytes(&self.body)
    }

    pub fn json<T: DeserializeOwned>(&self) -> Result<T, WebError> {
        serde_json::from_slice(&self.body).map_err(|error| WebError::Decode(error.to_string()))
    }
}

pub fn decode_bytes(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[derive(Debug, Default)]
struct HostState {
    last_request: Option<Instant>,
    failures: u32,
    open_until: Option<Instant>,
}

#[derive(Debug, Clone)]
struct CachedResponse {
    etag: Option<String>,
    last_modified: Option<String>,
    body: Vec<u8>,
    content_type: String,
    url: String,
}

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub user_agent: String,
    pub min_host_interval: Duration,
    pub max_retries: u32,
    pub backoff_base: Duration,
    pub cooldown: Duration,
    pub timeout: Duration,
    pub max_bytes: usize,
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
            segments[0] & 0xe000 == 0x2000 && !(segments[0] == 0x2001 && segments[1] == 0x0db8)
        }
    }
}

impl WebClient {
    pub fn new() -> Result<Self, WebError> {
        Self::with_config(ClientConfig::default())
    }

    pub fn with_config(config: ClientConfig) -> Result<Self, WebError> {
        let client = reqwest::Client::builder()
            .timeout(config.timeout)
            .user_agent(config.user_agent.clone())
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

    pub fn config(&self) -> &ClientConfig {
        &self.inner.config
    }

    pub fn raw(&self) -> &reqwest::Client {
        &self.inner.client
    }

    pub async fn get(&self, url: &str) -> Result<HttpResponse, WebError> {
        self.send(url, &[]).await
    }

    pub async fn get_with_headers(
        &self,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<HttpResponse, WebError> {
        self.send(url, headers).await
    }

    pub async fn get_json<T: DeserializeOwned>(&self, url: &str) -> Result<T, WebError> {
        self.get(url).await?.json()
    }

    pub async fn get_text(&self, url: &str) -> Result<String, WebError> {
        Ok(self.get(url).await?.text())
    }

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

    fn note_failure(&self, host: &str) {
        let mut hosts = self.lock_hosts();
        let state = hosts.entry(host.to_string()).or_default();
        state.failures = state.failures.saturating_add(1);
        if state.failures >= 3 {
            state.open_until = Some(Instant::now() + self.inner.config.cooldown);
            state.failures = 0;
        }
    }

    fn note_success(&self, host: &str) {
        let mut hosts = self.lock_hosts();
        let state = hosts.entry(host.to_string()).or_default();
        state.failures = 0;
        state.open_until = None;
    }

    fn backoff(&self, attempt: u32) -> Duration {
        let factor = 1u32 << attempt.saturating_sub(1).min(5);
        self.inner.config.backoff_base * factor
    }

    async fn cached_validators(&self, url: &str) -> (Option<String>, Option<String>) {
        let cache = self.inner.cache.lock().await;
        match cache.get(url) {
            Some(entry) => (entry.etag.clone(), entry.last_modified.clone()),
            None => (None, None),
        }
    }

    async fn cached(&self, url: &str) -> Option<CachedResponse> {
        let cache = self.inner.cache.lock().await;
        cache.get(url).cloned()
    }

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
            unreachable!("the default web client configuration must build")
        })
    }
}

fn header_string(response: &reqwest::Response, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.to_string())
}

fn host_of(url: &str) -> Result<String, WebError> {
    let parsed = url::Url::parse(url).map_err(|error| WebError::Guard(error.to_string()))?;
    Ok(parsed.host_str().unwrap_or_default().to_ascii_lowercase())
}

fn is_retryable(status: u16) -> bool {
    status == 408
        || status == 429
        || status == 503
        || status == 504
        || (500..=599).contains(&status)
}

fn is_retryable_error(error: &WebError) -> bool {
    matches!(error, WebError::Request(_) | WebError::Timeout)
}

fn map_request_error(error: &reqwest::Error) -> WebError {
    if error.is_timeout() {
        return WebError::Timeout;
    }
    WebError::Request(error.to_string())
}

pub mod guard {
    use super::is_public_address;
    use std::net::IpAddr;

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

pub fn encode_query_value(value: &str) -> String {
    const ALPHANUMERIC: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'~');
    percent_encoding::utf8_percent_encode(value, ALPHANUMERIC).to_string()
}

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
