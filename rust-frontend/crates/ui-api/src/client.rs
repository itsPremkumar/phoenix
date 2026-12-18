//! HTTP client for the Phoenix gateway.

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use futures_util::{Stream, StreamExt, TryStreamExt};
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::Value;
use ui_core::config::ApiSettings;
use url::Url;

use crate::endpoints::EndpointSource;
use crate::error::ApiError;

/// HTTP request sent through [`ApiClient`].
#[derive(Debug, Clone)]
pub struct ApiRequest {
    /// HTTP method.
    pub method: Method,
    /// Path below the gateway base URL.
    pub path: String,
    /// Optional JSON body.
    pub body: Option<Value>,
}

/// Successful gateway response.
#[derive(Debug, Clone)]
pub struct ApiResponse {
    /// HTTP status of the response.
    pub status: StatusCode,
    /// Decoded JSON body, or a null value for an empty body.
    pub body: Value,
}

/// HTTP client bound to one Phoenix gateway endpoint.
#[derive(Debug)]
pub struct ApiClient {
    /// Client for ordinary requests, bounded by `request_timeout_ms`.
    http: reqwest::Client,
    /// Client for streaming requests, bounded per read by `stream_timeout_ms`.
    stream_http: reqwest::Client,
    /// Root URL every request path is resolved against.
    base_url: Url,
    /// Number of retries attempted after a transport failure.
    retry_attempts: u32,
    /// Delay between retries.
    retry_backoff: Duration,
}

impl ApiClient {
    /// Creates a client from the shared frontend configuration.
    ///
    /// The gateway endpoint comes from the shared endpoint file through
    /// [`EndpointSource::resolve`]; timeouts, retries and the user agent come
    /// from `settings`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::Configuration`] when the endpoint cannot be
    /// resolved or the HTTP clients cannot be built.
    pub fn from_settings(settings: &ApiSettings, workspace_root: &Path) -> Result<Self, ApiError> {
        let endpoint = EndpointSource::resolve(settings, workspace_root)?;
        let base_url = Url::parse(&format!(
            "http://{}:{}",
            endpoint.host, endpoint.phoenix_port
        ))
        .map_err(|error| ApiError::Configuration {
            field: "host".to_owned(),
            message: format!("invalid gateway endpoint: {error}"),
        })?;
        let http = reqwest::Client::builder()
            .user_agent(settings.user_agent.as_str())
            .timeout(Duration::from_millis(settings.request_timeout_ms))
            .build()
            .map_err(|error| client_build_error(&error))?;
        let stream_http = reqwest::Client::builder()
            .user_agent(settings.user_agent.as_str())
            .read_timeout(Duration::from_millis(settings.stream_timeout_ms))
            .build()
            .map_err(|error| client_build_error(&error))?;
        Ok(Self {
            http,
            stream_http,
            base_url,
            retry_attempts: settings.retry_attempts,
            retry_backoff: Duration::from_millis(settings.retry_backoff_ms),
        })
    }

    /// Creates a client for a test server listening at `address`.
    ///
    /// Test-only helper: production code uses [`ApiClient::from_settings`].
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::Configuration`] when `address` cannot form a URL or
    /// the HTTP client cannot be built.
    pub fn for_test(address: SocketAddr) -> Result<Self, ApiError> {
        let base_url =
            Url::parse(&format!("http://{address}")).map_err(|error| ApiError::Configuration {
                field: "host".to_owned(),
                message: format!("invalid test endpoint: {error}"),
            })?;
        let http = reqwest::Client::builder()
            .build()
            .map_err(|error| client_build_error(&error))?;
        Ok(Self {
            stream_http: http.clone(),
            http,
            base_url,
            retry_attempts: 0,
            retry_backoff: Duration::ZERO,
        })
    }

    /// Base URL every request path is resolved against.
    #[must_use]
    pub fn base_url(&self) -> &Url {
        &self.base_url
    }

    /// Sends `request` and decodes its JSON body.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::Transport`] when the request fails,
    /// [`ApiError::Status`] for a non-success HTTP status and
    /// [`ApiError::Decode`] when the body is not valid JSON.
    pub async fn request(&self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        let path = request.path.clone();
        let (status, body) = self.execute(&request).await?;
        let body = if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body).map_err(|source| ApiError::Decode { path, source })?
        };
        Ok(ApiResponse { status, body })
    }

    /// Fetches `path` with GET and decodes the JSON body into `T`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::Transport`] when the request fails,
    /// [`ApiError::Status`] for a non-success HTTP status and
    /// [`ApiError::Decode`] when the body does not match `T`.
    pub async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiError> {
        let response = self
            .request(ApiRequest {
                method: Method::GET,
                path: path.to_owned(),
                body: None,
            })
            .await?;
        serde_json::from_value(response.body).map_err(|source| ApiError::Decode {
            path: path.to_owned(),
            source,
        })
    }

    /// Opens a streaming response for `path` with GET.
    ///
    /// The returned stream yields decoded UTF-8 text chunks. The request is
    /// sent when the stream is first polled, and every read is bounded by
    /// `stream_timeout_ms` from the configuration.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::Configuration`] when `path` cannot be resolved
    /// against the gateway base URL.
    pub fn open_stream(
        &self,
        path: &str,
    ) -> Result<impl Stream<Item = Result<String, ApiError>>, ApiError> {
        let url = self.resolve(path)?;
        let request = self.stream_http.get(url);
        let outer_path = path.to_owned();
        let inner_path = outer_path.clone();
        let chunks = futures_util::stream::once(async move {
            let response = request.send().await.map_err(|source| ApiError::Transport {
                path: outer_path.clone(),
                source: Box::new(source),
            })?;
            let status = response.status();
            if !status.is_success() {
                let body = response
                    .text()
                    .await
                    .map_err(|source| ApiError::Transport {
                        path: outer_path.clone(),
                        source: Box::new(source),
                    })?;
                return Err(ApiError::Status {
                    code: status,
                    path: outer_path,
                    body,
                });
            }
            let bytes = response
                .bytes_stream()
                .map_err(move |source| ApiError::Stream {
                    path: inner_path.clone(),
                    message: source.to_string(),
                });
            Ok(bytes)
        })
        .try_flatten();
        let decoded = chunks.scan(Utf8Accumulator::default(), |accumulator, chunk| {
            futures_util::future::ready(Some(chunk.map(|bytes| accumulator.push(&bytes))))
        });
        Ok(decoded)
    }

    /// Resolves `path` against the gateway base URL.
    fn resolve(&self, path: &str) -> Result<Url, ApiError> {
        self.base_url
            .join(path)
            .map_err(|error| ApiError::Configuration {
                field: "path".to_owned(),
                message: format!("invalid request path `{path}`: {error}"),
            })
    }

    /// Sends a request, retrying transport failures, and reads the body.
    async fn execute(&self, request: &ApiRequest) -> Result<(StatusCode, Vec<u8>), ApiError> {
        let path = request.path.as_str();
        let url = self.resolve(path)?;
        let mut retries = 0;
        loop {
            let mut builder = self.http.request(request.method.clone(), url.clone());
            if let Some(body) = &request.body {
                builder = builder.json(body);
            }
            let response = match builder.send().await {
                Ok(response) => response,
                Err(_) if retries < self.retry_attempts => {
                    retries += 1;
                    tokio::time::sleep(self.retry_backoff).await;
                    continue;
                }
                Err(source) => {
                    return Err(ApiError::Transport {
                        path: path.to_owned(),
                        source: Box::new(source),
                    });
                }
            };
            let status = response.status();
            if !status.is_success() {
                let body = response
                    .text()
                    .await
                    .map_err(|source| ApiError::Transport {
                        path: path.to_owned(),
                        source: Box::new(source),
                    })?;
                return Err(ApiError::Status {
                    code: status,
                    path: path.to_owned(),
                    body,
                });
            }
            let body = response
                .bytes()
                .await
                .map_err(|source| ApiError::Transport {
                    path: path.to_owned(),
                    source: Box::new(source),
                })?
                .to_vec();
            return Ok((status, body));
        }
    }
}

/// Maps a client construction failure to a configuration error.
fn client_build_error(source: &reqwest::Error) -> ApiError {
    ApiError::Configuration {
        field: "api".to_owned(),
        message: format!("failed to build HTTP client: {source}"),
    }
}

/// Incrementally decodes UTF-8 chunks without splitting multi-byte characters.
#[derive(Debug, Default)]
struct Utf8Accumulator {
    /// Bytes of an incomplete character carried into the next chunk.
    pending: Vec<u8>,
}

impl Utf8Accumulator {
    /// Appends `chunk` and returns every complete character decoded so far.
    fn push(&mut self, chunk: &[u8]) -> String {
        self.pending.extend_from_slice(chunk);
        let mut text = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(valid) => {
                    text.push_str(valid);
                    self.pending.clear();
                    return text;
                }
                Err(error) => {
                    let valid_up_to = error.valid_up_to();
                    text.push_str(&String::from_utf8_lossy(&self.pending[..valid_up_to]));
                    if let Some(invalid_len) = error.error_len() {
                        text.push('\u{FFFD}');
                        self.pending.drain(..valid_up_to + invalid_len);
                    } else {
                        self.pending.drain(..valid_up_to);
                        return text;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Utf8Accumulator;

    #[test]
    fn decodes_multibyte_characters_split_across_chunks() {
        let mut accumulator = Utf8Accumulator::default();
        assert_eq!(accumulator.push(b"h\xC3"), "h");
        assert_eq!(accumulator.push(b"\xA9"), "\u{E9}");
    }

    #[test]
    fn replaces_invalid_bytes() {
        let mut accumulator = Utf8Accumulator::default();
        assert_eq!(accumulator.push(b"\xFF"), "\u{FFFD}");
    }
}
