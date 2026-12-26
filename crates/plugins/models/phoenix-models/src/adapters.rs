use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use uuid::Uuid;

use async_stream::stream;
use async_trait::async_trait;
use futures_util::StreamExt;
use phoenix_core::{
    Capabilities, CapabilityState, FinishReason, Message, ProviderKind, Result as PResult, Role,
    ToolCall, ToolSpec, Usage,
};
use phoenix_model_providers::providers::api_client::DEFAULT_CONNECT_TIMEOUT_SECS;
use phoenix_security::{Redactor, Secret as SecretType};
use serde_json::{json, Value};

use crate::provider::ChatProvider;
use crate::types::{
    ChatChunk, ChatRequest, ChatResponse, ChatStream, ResponseFormat, ToolChoice, UpstreamModel,
};

#[derive(Debug, Clone)]
pub struct AdapterConfig {
    pub id: String,
    pub kind: ProviderKind,
    pub wire_api: phoenix_config::WireApi,
    pub base_url: String,
    pub api_key: SecretType,
    pub timeout_ms: u64,
    pub max_retries: u32,
    pub headers: HashMap<String, String>,
    pub cache_enabled: bool,
    pub cache_ttl_secs: u32,
    pub context_window: Option<u32>,
    pub vision_model: Option<String>,
    pub generation_model: Option<String>,
}

impl AdapterConfig {
    pub fn from_parts(
        id: impl Into<String>,
        kind: ProviderKind,
        wire_api: phoenix_config::WireApi,
        base_url: impl Into<String>,
        api_key: SecretType,
        timeout_ms: u64,
        max_retries: u32,
        headers: HashMap<String, String>,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            wire_api,
            base_url: base_url.into(),
            api_key,
            timeout_ms,
            max_retries,
            headers,
            cache_enabled: true,
            cache_ttl_secs: 300,
            context_window: None,
            vision_model: None,
            generation_model: None,
        }
    }
}

/// Connect attempts are capped independently of the overall model budget.
///
/// A blackholed connect would otherwise consume the whole idle budget before
/// failing. The cap reuses the provider stack's established connect timeout,
/// and a shorter request budget still wins.
fn bounded_connect_timeout(request_timeout: Duration) -> Duration {
    request_timeout.min(Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS))
}

/// The capabilities the native adapter implements for one transport.
///
/// This table is the single source of transport capability truth:
/// [`ProviderAdapter`] answers [`ChatProvider::capabilities`] from it, and
/// [`crate::registry::ModelRegistry`] derives its advertised set from it, so
/// the registry cannot claim something the adapter refuses. A field left
/// `NotVerified` is not a transport claim; model-specific curation decides it.
///
/// Native Gemini has no streaming path yet (`stream` returns a provider
/// error), so it is `Unsupported`, never `Supported`.
pub fn adapter_capabilities(kind: ProviderKind, wire_api: phoenix_config::WireApi) -> Capabilities {
    let mut caps = Capabilities {
        text_input: CapabilityState::Supported,
        text_output: CapabilityState::Supported,
        tool_calling: CapabilityState::Supported,
        ..Capabilities::default()
    };
    caps.streaming = match kind {
        ProviderKind::OpenAiCompatible | ProviderKind::Anthropic | ProviderKind::Ollama => {
            CapabilityState::Supported
        }
        ProviderKind::Gemini => CapabilityState::Unsupported,
    };
    caps.structured_output = match kind {
        ProviderKind::OpenAiCompatible => match wire_api {
            phoenix_config::WireApi::ChatCompletions | phoenix_config::WireApi::Responses => {
                CapabilityState::Supported
            }
        },
        ProviderKind::Gemini => CapabilityState::Supported,
        // `to_ollama_request` sends no response format, so a structured
        // request cannot be honoured on this transport.
        ProviderKind::Ollama => CapabilityState::Unsupported,
        // The Anthropic request carries a response-format field that the
        // provider contract does not document; do not assert it.
        ProviderKind::Anthropic => CapabilityState::NotVerified,
    };
    caps.embeddings = match kind {
        ProviderKind::OpenAiCompatible | ProviderKind::Gemini | ProviderKind::Ollama => {
            CapabilityState::Supported
        }
        ProviderKind::Anthropic => CapabilityState::Unsupported,
    };
    caps.image_output = match kind {
        ProviderKind::OpenAiCompatible => CapabilityState::Supported,
        ProviderKind::Anthropic | ProviderKind::Gemini | ProviderKind::Ollama => {
            CapabilityState::Unsupported
        }
    };
    // Image parts survive only on the encoders that carry them. The Anthropic
    // encoder and the Responses encoder flatten a message to its text parts,
    // so an image would be dropped silently; refuse it instead. The
    // chat-completions, Gemini and Ollama encoders do carry images, but
    // whether a model understands them is model-specific, so the transport
    // makes no positive claim there.
    caps.image_input = match (kind, wire_api) {
        (ProviderKind::Anthropic, _) => CapabilityState::Unsupported,
        (ProviderKind::OpenAiCompatible, phoenix_config::WireApi::Responses) => {
            CapabilityState::Unsupported
        }
        _ => CapabilityState::NotVerified,
    };
    caps
}

struct AdapterInner {
    id: String,
    kind: ProviderKind,
    wire_api: phoenix_config::WireApi,
    base_url: String,
    api_key: SecretType,
    client: reqwest::Client,
    /// Total deadline applied per buffered request. The client itself carries
    /// this value as an idle read timeout so a long streamed response is not
    /// killed while it is still producing data.
    request_timeout: Duration,
    headers: HashMap<String, String>,
    capture: Option<Arc<CaptureSlot>>,
}

struct CaptureSlot {
    sink: Arc<dyn crate::capture::CaptureSink>,
    redactor: std::sync::Mutex<phoenix_security::redact::Redactor>,
}

#[derive(Clone)]
pub struct ProviderAdapter {
    inner: Arc<AdapterInner>,
}

impl ProviderAdapter {
    pub fn new(cfg: AdapterConfig) -> PResult<Self> {
        Self::build(cfg, None)
    }

    pub fn new_with_pinned_addresses(
        cfg: AdapterConfig,
        hostname: &str,
        addresses: &[SocketAddr],
    ) -> PResult<Self> {
        if hostname.trim().is_empty() || addresses.is_empty() {
            return Err(phoenix_core::PhoenixError::Invalid(
                "pinned provider adapters require a hostname and at least one resolved address"
                    .into(),
            ));
        }
        Self::build(cfg, Some((hostname.to_owned(), addresses.to_vec())))
    }

    fn build(
        cfg: AdapterConfig,
        pinned_addresses: Option<(String, Vec<SocketAddr>)>,
    ) -> PResult<Self> {
        let request_timeout = Duration::from_millis(cfg.timeout_ms.max(1));
        // Streams are bounded by silence, not by total wall time: a response
        // that keeps producing data for longer than `timeout_ms` must survive
        // (the legacy provider stack uses the same read-timeout semantics).
        // Buffered requests re-apply the total deadline per request in
        // `exchange`.
        let mut builder = reqwest::Client::builder()
            .read_timeout(request_timeout)
            .connect_timeout(bounded_connect_timeout(request_timeout));
        if let Some((hostname, addresses)) = pinned_addresses {
            builder = builder
                .redirect(reqwest::redirect::Policy::none())
                .resolve_to_addrs(&hostname, &addresses);
        }
        let client = builder
            .build()
            .map_err(|e| phoenix_core::PhoenixError::provider(cfg.id.clone(), e.to_string()))?;
        Ok(Self {
            inner: Arc::new(AdapterInner {
                id: cfg.id,
                kind: cfg.kind,
                wire_api: cfg.wire_api,
                base_url: cfg.base_url,
                api_key: cfg.api_key,
                client,
                request_timeout,
                headers: cfg.headers,
                capture: None,
            }),
        })
    }

    pub fn with_capture(
        mut self,
        sink: Arc<dyn crate::capture::CaptureSink>,
        redactor: phoenix_security::redact::Redactor,
    ) -> Self {
        self.inner = Arc::new(AdapterInner {
            id: self.inner.id.clone(),
            kind: self.inner.kind,
            wire_api: self.inner.wire_api,
            base_url: self.inner.base_url.clone(),
            api_key: self.inner.api_key.clone(),
            client: self.inner.client.clone(),
            request_timeout: self.inner.request_timeout,
            headers: self.inner.headers.clone(),
            capture: Some(Arc::new(CaptureSlot {
                sink,
                redactor: std::sync::Mutex::new(redactor),
            })),
        });
        self
    }

    async fn exchange(&self, path: &str, body: &Value) -> PResult<Value> {
        let started = std::time::Instant::now();
        let redactor = self.redactor();
        let response = self
            .request_builder(path)
            // Buffered calls keep a total deadline; only streams rely on the
            // client's idle read timeout.
            .timeout(self.inner.request_timeout)
            .json(body)
            .send()
            .await
            .map_err(|error| {
                let detail = transport_detail(error, &redactor);
                self.record_capture(
                    "provider-transport-completion",
                    path,
                    body,
                    None,
                    None,
                    started,
                    Some(detail.clone()),
                );
                phoenix_core::PhoenixError::provider(self.inner.id.clone(), detail)
            })?;
        let status = response.status();
        let text = response.text().await.map_err(|error| {
            let detail = transport_detail(error, &redactor);
            self.record_capture(
                "provider-transport-completion",
                path,
                body,
                Some(status.as_u16()),
                None,
                started,
                Some(detail.clone()),
            );
            phoenix_core::PhoenixError::provider(self.inner.id.clone(), detail)
        })?;
        self.record_capture(
            "provider-transport-completion",
            path,
            body,
            Some(status.as_u16()),
            Some(&text),
            started,
            None,
        );
        if !status.is_success() {
            return Err(http_error(
                &self.inner.id,
                !self.inner.api_key.is_empty(),
                status.as_u16(),
                &text,
                &redactor,
            ));
        }
        serde_json::from_str(&text).map_err(|error| {
            phoenix_core::PhoenixError::provider(self.inner.id.clone(), error.to_string())
        })
    }

    fn record_capture(
        &self,
        seam: &str,
        path: &str,
        body: &Value,
        status: Option<u16>,
        response_body: Option<&str>,
        started: std::time::Instant,
        error: Option<String>,
    ) {
        let Some(slot) = self.inner.capture.as_ref() else {
            return;
        };
        let redactor = slot
            .redactor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut headers: Vec<(String, String)> = Vec::new();
        for (name, value) in &self.inner.headers {
            headers.push((name.clone(), value.clone()));
        }
        match self.inner.kind {
            ProviderKind::Anthropic => {
                if !self
                    .inner
                    .headers
                    .keys()
                    .any(|name| name.eq_ignore_ascii_case("x-api-key"))
                {
                    headers.push(("x-api-key".into(), self.inner.api_key.expose().to_string()));
                }
                headers.push(("anthropic-version".into(), "2023-06-01".into()));
            }
            ProviderKind::OpenAiCompatible | ProviderKind::Ollama => {
                if !self.inner.api_key.is_empty()
                    && !self
                        .inner
                        .headers
                        .keys()
                        .any(|name| name.eq_ignore_ascii_case("authorization"))
                {
                    headers.push((
                        "Authorization".into(),
                        format!("Bearer {}", self.inner.api_key.expose()),
                    ));
                }
            }
            ProviderKind::Gemini => {}
        }
        let url = self.endpoint(path);
        let event = crate::capture::build_event(
            crate::capture::CaptureEventInput {
                provider: &self.inner.id,
                seam,
                method: "POST",
                url: &url,
                request_headers: &headers,
                request_body: Some(body),
                status,
                response_body,
                duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                error,
            },
            &redactor,
        );
        drop(redactor);
        slot.sink.record(&event);
    }

    fn endpoint(&self, path: &str) -> String {
        let mut base = self.inner.base_url.trim_end_matches('/');
        if path.starts_with("/v1/") && base.ends_with("/v1") {
            base = base.trim_end_matches("/v1");
        }
        // Credentials never go in URLs (audit Z-01): query strings leak into
        // proxy logs, error messages and captured events. The Gemini key
        // rides in the `x-goog-api-key` header instead — see `request_builder`
        // and `get_builder`, which also cover callers that pass a pre-set
        // header so an operator-configured key always wins.
        format!("{}{}", base, path)
    }

    /// The house redactor with this adapter's API key registered.
    ///
    /// Upstream error bodies and URLs can echo the key that was sent, and the
    /// resulting provider message is persisted as `run.error` and returned by
    /// the run APIs, so every message built from upstream text passes through
    /// this first.
    fn redactor(&self) -> Redactor {
        provider_redactor(&self.inner.api_key)
    }

    fn completion_path(&self) -> &str {
        match self.inner.kind {
            ProviderKind::OpenAiCompatible => self.inner.wire_api.path(),
            ProviderKind::Anthropic => "/v1/messages",
            ProviderKind::Gemini => "/v1/models/{model}:generateContent",
            ProviderKind::Ollama => "/api/chat",
        }
    }

    fn request_builder(&self, path: &str) -> reqwest::RequestBuilder {
        let url = self.endpoint(path);
        let mut rb = self.inner.client.request(reqwest::Method::POST, &url);
        match self.inner.kind {
            ProviderKind::Anthropic => {
                if !self
                    .inner
                    .headers
                    .keys()
                    .any(|name| name.eq_ignore_ascii_case("x-api-key"))
                {
                    rb = rb.header("x-api-key", self.inner.api_key.expose());
                }
                rb = rb
                    .header("anthropic-version", "2023-06-01")
                    .header("anthropic-dangerous-direct-browser-access", "true");
            }
            ProviderKind::OpenAiCompatible | ProviderKind::Ollama => {
                if !self.inner.api_key.is_empty()
                    && !self
                        .inner
                        .headers
                        .keys()
                        .any(|name| name.eq_ignore_ascii_case("authorization"))
                {
                    rb = rb.header(
                        "Authorization",
                        format!("Bearer {}", self.inner.api_key.expose()),
                    );
                }
            }
            ProviderKind::Gemini => {
                if !self.inner.api_key.is_empty()
                    && !self
                        .inner
                        .headers
                        .keys()
                        .any(|name| name.eq_ignore_ascii_case("x-goog-api-key"))
                {
                    rb = rb.header("x-goog-api-key", self.inner.api_key.expose());
                }
            }
        }
        for (k, v) in &self.inner.headers {
            rb = rb.header(k, v);
        }
        rb
    }

    fn get_builder(&self, path: &str) -> reqwest::RequestBuilder {
        let url = self.endpoint(path);
        let mut rb = self.inner.client.request(reqwest::Method::GET, &url);
        // Same credential rule as `request_builder`: Gemini auth rides in the
        // header, never in the URL query (audit Z-01).
        if self.inner.kind == ProviderKind::Gemini
            && !self.inner.api_key.is_empty()
            && !self
                .inner
                .headers
                .keys()
                .any(|name| name.eq_ignore_ascii_case("x-goog-api-key"))
        {
            rb = rb.header("x-goog-api-key", self.inner.api_key.expose());
        }
        for (k, v) in &self.inner.headers {
            rb = rb.header(k, v);
        }
        rb
    }

    fn with_normalized_tools(&self, req: &ChatRequest) -> ChatRequest {
        if req.tools.is_empty() {
            return req.clone();
        }
        let mut normalized = req.clone();
        normalized.tools = req
            .tools
            .iter()
            .map(|tool| {
                let (schema, report) =
                    crate::schema::normalize(&tool.input_schema, self.inner.kind);
                if !report.is_clean() {
                    tracing::debug!(
                        tool = %tool.name,
                        changes = %report.summary(),
                        "the tool schema was normalized for the provider"
                    );
                }
                ToolSpec {
                    input_schema: schema,
                    ..tool.clone()
                }
            })
            .collect();
        normalized
    }
}

#[async_trait]
impl ChatProvider for ProviderAdapter {
    fn id(&self) -> &str {
        &self.inner.id
    }

    fn kind(&self) -> ProviderKind {
        self.inner.kind
    }

    fn capabilities(&self) -> Capabilities {
        adapter_capabilities(self.inner.kind, self.inner.wire_api)
    }

    async fn complete(&self, req: &ChatRequest) -> PResult<ChatResponse> {
        let normalized = self.with_normalized_tools(req);
        let req = &normalized;
        match self.inner.kind {
            ProviderKind::OpenAiCompatible => {
                if self.inner.wire_api == phoenix_config::WireApi::Responses {
                    let body = self.to_responses_request(req, false)?;
                    let value = self.exchange(self.completion_path(), &body).await?;
                    return self.parse_responses_response(value);
                }
                let body = self.to_openai_request(req, false)?;
                let value = self.exchange(self.completion_path(), &body).await?;
                self.parse_openai_response(value)
            }
            ProviderKind::Anthropic => {
                let (system, messages) = to_anthropic_messages(&req.messages);
                let body = self.to_anthropic_request(req, &system, &messages, false)?;
                let value = self.exchange(self.completion_path(), &body).await?;
                self.parse_anthropic_response(value)
            }
            ProviderKind::Gemini => {
                let body = self.to_gemini_request(req)?;
                let path = format!("/v1beta/models/{}:generateContent", req.model);
                let value = self.exchange(&path, &body).await?;
                self.parse_gemini_response(value)
            }
            ProviderKind::Ollama => {
                let body = self.to_ollama_request(req)?;
                let value = self.exchange(self.completion_path(), &body).await?;
                self.parse_ollama_response(value)
            }
        }
    }

    async fn stream(&self, req: ChatRequest) -> PResult<ChatStream> {
        let req = self.with_normalized_tools(&req);
        match self.inner.kind {
            ProviderKind::OpenAiCompatible
                if self.inner.wire_api == phoenix_config::WireApi::Responses =>
            {
                self.stream_responses(req).await
            }
            ProviderKind::OpenAiCompatible => self.stream_openai(req).await,
            ProviderKind::Anthropic => self.stream_anthropic(req).await,
            ProviderKind::Ollama => self.stream_ollama(req).await,
            ProviderKind::Gemini => Err(phoenix_core::PhoenixError::provider(
                self.inner.id.clone(),
                "gemini streaming is not implemented; use complete()",
            )),
        }
    }

    async fn list_models(&self) -> PResult<Vec<UpstreamModel>> {
        match self.inner.kind {
            ProviderKind::OpenAiCompatible => {
                // Model discovery must use the versioned path, like completion_path()
                // does ("/v1/chat/completions"). With a base such as
                // "https://openrouter.ai/api", "/models" produced
                // ".../api/models" and the provider answered 404, so `doctor`
                // reported OpenRouter unreachable even though chat worked.
                // endpoint() strips a base that already ends in "/v1", so a
                // base like "https://api.openai.com/v1" is not doubled.
                let resp = self.get_builder("/v1/models").send().await.map_err(|e| {
                    phoenix_core::PhoenixError::provider(
                        self.inner.id.clone(),
                        transport_detail(e, &self.redactor()),
                    )
                })?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(map_http_error(&self.inner.id, &self.inner.api_key, resp).await);
                }
                let v: Value = resp.json().await.map_err(|e| {
                    phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
                })?;
                let mut out = Vec::new();
                if let Some(arr) = v["data"].as_array() {
                    for m in arr {
                        out.push(UpstreamModel {
                            id: m["id"].as_str().unwrap_or_default().to_string(),
                            owned_by: m["owned_by"].as_str().map(|s| s.to_string()),
                            context_window: None,
                            capabilities: Vec::new(),
                        });
                    }
                }
                Ok(out)
            }
            ProviderKind::Ollama => {
                let resp = self.get_builder("/api/tags").send().await.map_err(|e| {
                    phoenix_core::PhoenixError::provider(
                        self.inner.id.clone(),
                        transport_detail(e, &self.redactor()),
                    )
                })?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(map_http_error(&self.inner.id, &self.inner.api_key, resp).await);
                }
                let v: Value = resp.json().await.map_err(|e| {
                    phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
                })?;
                let mut out = Vec::new();
                if let Some(arr) = v["models"].as_array() {
                    for m in arr {
                        out.push(UpstreamModel {
                            id: m["name"].as_str().unwrap_or_default().to_string(),
                            owned_by: Some("ollama".into()),
                            context_window: m["details"]["parameter_size"]
                                .as_str()
                                .and_then(|s| s.parse::<u32>().ok()),
                            capabilities: Vec::new(),
                        });
                    }
                }
                Ok(out)
            }
            ProviderKind::Gemini => {
                let resp = self
                    .get_builder("/v1beta/models")
                    .send()
                    .await
                    .map_err(|e| {
                        phoenix_core::PhoenixError::provider(
                            self.inner.id.clone(),
                            transport_detail(e, &self.redactor()),
                        )
                    })?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(map_http_error(&self.inner.id, &self.inner.api_key, resp).await);
                }
                let v: Value = resp.json().await.map_err(|e| {
                    phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
                })?;
                let mut out = Vec::new();
                if let Some(arr) = v["models"].as_array() {
                    for m in arr {
                        let name = m["name"].as_str().unwrap_or_default();
                        let short = name.rsplit('/').next().unwrap_or(name).to_string();
                        if short.contains("gemini") {
                            out.push(UpstreamModel {
                                id: short,
                                owned_by: m["ownedBy"].as_str().map(|s| s.to_string()),
                                context_window: m["inputTokenLimit"].as_u64().map(|v| v as u32),
                                capabilities: Vec::new(),
                            });
                        }
                    }
                }
                Ok(out)
            }
            ProviderKind::Anthropic => Ok(Vec::new()),
        }
    }

    async fn embeddings(&self, model: &str, texts: &[String]) -> PResult<Vec<Vec<f32>>> {
        match self.inner.kind {
            ProviderKind::OpenAiCompatible => {
                let body = json!({ "model": model, "input": texts });
                let resp = self
                    .request_builder("/embeddings")
                    .json(&body)
                    .send()
                    .await
                    .map_err(|e| {
                        phoenix_core::PhoenixError::provider(
                            self.inner.id.clone(),
                            transport_detail(e, &self.redactor()),
                        )
                    })?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(map_http_error(&self.inner.id, &self.inner.api_key, resp).await);
                }
                let v: Value = resp.json().await.map_err(|e| {
                    phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
                })?;
                let mut out = Vec::with_capacity(texts.len());
                if let Some(arr) = v["data"].as_array() {
                    for item in arr {
                        if let Some(vec) = item["embedding"].as_array() {
                            out.push(
                                vec.iter()
                                    .filter_map(|x| x.as_f64().map(|f| f as f32))
                                    .collect(),
                            );
                        }
                    }
                }
                Ok(out)
            }
            ProviderKind::Ollama => {
                let body = json!({ "model": model, "input": texts });
                let resp = self
                    .request_builder("/api/embed")
                    .json(&body)
                    .send()
                    .await
                    .map_err(|e| {
                        phoenix_core::PhoenixError::provider(
                            self.inner.id.clone(),
                            transport_detail(e, &self.redactor()),
                        )
                    })?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(map_http_error(&self.inner.id, &self.inner.api_key, resp).await);
                }
                let v: Value = resp.json().await.map_err(|e| {
                    phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
                })?;
                let mut out = Vec::with_capacity(texts.len());
                if let Some(arr) = v["embeddings"].as_array() {
                    for item in arr {
                        if let Some(vec) = item.as_array() {
                            out.push(
                                vec.iter()
                                    .filter_map(|x| x.as_f64().map(|f| f as f32))
                                    .collect(),
                            );
                        }
                    }
                }
                Ok(out)
            }
            ProviderKind::Gemini => {
                let requests: Vec<Value> = texts
                    .iter()
                    .map(|t| {
                        json!({
                            "model": format!("models/{}", model),
                            "content": { "parts": [{ "text": t }] }
                        })
                    })
                    .collect();
                let body = json!({ "requests": requests });
                let resp = self
                    .request_builder(&format!("/v1beta/models/{}:batchEmbedContents", model))
                    .json(&body)
                    .send()
                    .await
                    .map_err(|e| {
                        phoenix_core::PhoenixError::provider(
                            self.inner.id.clone(),
                            transport_detail(e, &self.redactor()),
                        )
                    })?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(map_http_error(&self.inner.id, &self.inner.api_key, resp).await);
                }
                let v: Value = resp.json().await.map_err(|e| {
                    phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
                })?;
                let mut out = Vec::with_capacity(texts.len());
                if let Some(arr) = v["embeddings"].as_array() {
                    for item in arr {
                        if let Some(vec) = item["values"].as_array() {
                            out.push(
                                vec.iter()
                                    .filter_map(|x| x.as_f64().map(|f| f as f32))
                                    .collect(),
                            );
                        }
                    }
                }
                Ok(out)
            }
            ProviderKind::Anthropic => Err(phoenix_core::PhoenixError::provider(
                self.inner.id.clone(),
                "anthropic does not expose a public embeddings endpoint",
            )),
        }
    }

    async fn generate_images(
        &self,
        request: &crate::images::ImageRequest,
    ) -> PResult<crate::images::ImageResponse> {
        match self.inner.kind {
            ProviderKind::OpenAiCompatible => {
                let response = if request.is_edit() {
                    let (content_type, body) = request.multipart_body()?;
                    self.request_builder("/images/edits")
                        .header(reqwest::header::CONTENT_TYPE, content_type)
                        .body(body)
                        .send()
                        .await
                        .map_err(|e| {
                            phoenix_core::PhoenixError::provider(
                                self.inner.id.clone(),
                                transport_detail(e, &self.redactor()),
                            )
                        })?
                } else {
                    let body = request.body();
                    self.request_builder("/images/generations")
                        .json(&body)
                        .send()
                        .await
                        .map_err(|e| {
                            phoenix_core::PhoenixError::provider(
                                self.inner.id.clone(),
                                transport_detail(e, &self.redactor()),
                            )
                        })?
                };
                let status = response.status();
                if !status.is_success() {
                    return Err(
                        map_http_error(&self.inner.id, &self.inner.api_key, response).await,
                    );
                }
                let value: Value = response.json().await.map_err(|e| {
                    phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
                })?;
                crate::images::parse_response(value)
            }
            other => Err(phoenix_core::PhoenixError::provider(
                self.inner.id.clone(),
                format!("{other:?} does not implement image generation"),
            )),
        }
    }
}

impl ProviderAdapter {
    fn to_openai_request(&self, req: &ChatRequest, stream: bool) -> PResult<Value> {
        let messages = req
            .messages
            .iter()
            .map(openai_message)
            .collect::<PResult<Vec<Value>>>()?;
        let mut body = json!({
            "model": req.model,
            "messages": messages,
        });
        if !req.tools.is_empty() {
            body["tools"] = json!(req.tools.iter().map(openai_tool).collect::<Vec<Value>>());
        }
        if let Some(tc) = &req.tool_choice {
            body["tool_choice"] = openai_tool_choice(tc);
        }
        if let Some(mt) = req.max_tokens {
            body["max_tokens"] = json!(mt);
        }
        if let Some(t) = req.temperature {
            body["temperature"] = json!(t);
        }
        if let Some(tp) = req.top_p {
            body["top_p"] = json!(tp);
        }
        if !req.stop.is_empty() {
            body["stop"] = json!(req.stop);
        }
        if let Some(re) = req.reasoning_effort {
            body["reasoning_effort"] = json!(re.as_str());
        }
        if let Some(rf) = &req.response_format {
            body["response_format"] = openai_response_format(rf);
        }
        if stream {
            body["stream"] = json!(true);
            body["stream_options"] = json!({ "include_usage": true });
        }
        for (k, v) in &req.extra {
            body[k] = v.clone();
        }
        Ok(body)
    }

    fn to_responses_request(&self, req: &ChatRequest, stream: bool) -> PResult<Value> {
        let mut instructions: Vec<String> = Vec::new();
        let mut input: Vec<Value> = Vec::new();
        for message in &req.messages {
            let text = message.text();
            match message.role {
                Role::System => {
                    if !text.is_empty() {
                        instructions.push(text);
                    }
                }
                Role::User => {
                    input.push(json!({
                        "role": "user",
                        "content": [{ "type": "input_text", "text": text }],
                    }));
                }
                Role::Assistant => {
                    if !text.is_empty() {
                        input.push(json!({"role":"assistant", "content":[{"type":"output_text","text":text}]}));
                    }
                    for call in &message.tool_calls {
                        input.push(json!({"type":"function_call", "call_id":call.id,
                            "name":call.name, "arguments":call.arguments.to_string()}));
                    }
                }
                Role::Tool => {
                    let call_id = message.tool_call_id.as_deref().ok_or_else(|| {
                        phoenix_core::PhoenixError::Invalid(
                            "Responses tool result is missing its call ID".into(),
                        )
                    })?;
                    input.push(
                        json!({"type":"function_call_output", "call_id":call_id, "output":text}),
                    );
                }
            }
        }
        let mut body = json!({
            "model": req.model,
            "input": input,
        });
        if !instructions.is_empty() {
            body["instructions"] = json!(instructions.join("\n\n"));
        }
        if !req.tools.is_empty() {
            body["tools"] = json!(req
                .tools
                .iter()
                .map(|tool| json!({
                    "type": "function",
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.input_schema,
                }))
                .collect::<Vec<Value>>());
        }
        if let Some(mt) = req.max_tokens {
            body["max_output_tokens"] = json!(mt);
        }
        if let Some(t) = req.temperature {
            body["temperature"] = json!(t);
        }
        if let Some(tp) = req.top_p {
            body["top_p"] = json!(tp);
        }
        if let Some(re) = req.reasoning_effort {
            body["reasoning"] = json!({ "effort": re.as_str() });
        }
        if let Some(rf) = &req.response_format {
            if let ResponseFormat::JsonSchema { schema, name } = rf {
                body["text"] = json!({
                    "format": { "type": "json_schema", "name": name, "schema": schema }
                });
            } else if matches!(rf, ResponseFormat::JsonObject) {
                body["text"] = json!({ "format": { "type": "json_object" } });
            }
        }
        if stream {
            body["stream"] = json!(true);
        }
        for (k, v) in &req.extra {
            body[k] = v.clone();
        }
        Ok(body)
    }

    fn to_anthropic_request(
        &self,
        req: &ChatRequest,
        system: &Option<String>,
        messages: &[Value],
        stream: bool,
    ) -> PResult<Value> {
        let mut body = json!({ "model": req.model, "messages": messages });
        if let Some(sys) = system {
            body["system"] = json!(sys);
        }
        if !req.tools.is_empty() {
            body["tools"] = json!(req.tools.iter().map(anthropic_tool).collect::<Vec<Value>>());
        }
        if let Some(tc) = &req.tool_choice {
            body["tool_choice"] = anthropic_tool_choice(tc);
        }
        body["max_tokens"] = json!(req.max_tokens.unwrap_or(4096));
        if let Some(t) = req.temperature {
            body["temperature"] = json!(t);
        }
        if let Some(tp) = req.top_p {
            body["top_p"] = json!(tp);
        }
        if let Some(rf) = &req.response_format {
            if let ResponseFormat::JsonSchema { schema, name } = rf {
                body["response_format"] = json!({ "type": "json_schema", "json_schema": { "name": name, "schema": schema } });
            } else if matches!(rf, ResponseFormat::JsonObject) {
                body["response_format"] = json!({ "type": "json_object" });
            }
        }
        if stream {
            body["stream"] = json!(true);
        }
        for (k, v) in &req.extra {
            body[k] = v.clone();
        }
        Ok(body)
    }

    fn to_gemini_request(&self, req: &ChatRequest) -> PResult<Value> {
        let mut contents: Vec<Value> = Vec::with_capacity(req.messages.len());
        let mut system_instruction: Option<String> = None;
        for m in &req.messages {
            match m.role {
                Role::System => {
                    system_instruction = Some(m.text());
                }
                Role::User | Role::Assistant => {
                    let role = if m.role == Role::User {
                        "user"
                    } else {
                        "model"
                    };
                    let parts = message_parts_to_gemini(m);
                    contents.push(json!({ "role": role, "parts": parts }));
                }
                Role::Tool => {
                    let parts: Vec<Value> = m
                        .tool_call_id
                        .iter()
                        .map(|_id| {
                            json!({
                                "functionResponse": {
                                    "name": m.name.clone().unwrap_or_default(),
                                    "response": { "content": m.text() }
                                }
                            })
                        })
                        .collect();
                    contents.push(json!({ "role": "user", "parts": parts }));
                }
            }
        }
        let mut body = json!({ "contents": contents });
        if let Some(sys) = system_instruction {
            body["systemInstruction"] = json!({ "parts": [{ "text": sys }] });
        }
        if !req.tools.is_empty() {
            body["tools"] = json!([{
                "functionDeclarations": req.tools.iter().map(gemini_tool).collect::<Vec<Value>>()
            }]);
        }
        let mut gen = json!({});
        if let Some(mt) = req.max_tokens {
            gen["maxOutputTokens"] = json!(mt);
        }
        if let Some(t) = req.temperature {
            gen["temperature"] = json!(t);
        }
        if let Some(tp) = req.top_p {
            gen["topP"] = json!(tp);
        }
        if let Some(rf) = &req.response_format {
            if let ResponseFormat::JsonSchema { schema, .. } = rf {
                gen["responseSchema"] = schema.clone();
                gen["responseMimeType"] = json!("application/json");
            } else if matches!(rf, ResponseFormat::JsonObject) {
                gen["responseMimeType"] = json!("application/json");
            }
        }
        body["generationConfig"] = gen;
        Ok(body)
    }

    fn to_ollama_request(&self, req: &ChatRequest) -> PResult<Value> {
        let mut messages = req
            .messages
            .iter()
            .map(openai_message)
            .collect::<PResult<Vec<Value>>>()?;
        for message in messages.iter_mut() {
            let Some(calls) = message
                .get_mut("tool_calls")
                .and_then(|calls| calls.as_array_mut())
            else {
                continue;
            };
            for call in calls.iter_mut() {
                let Some(arguments) = call.pointer_mut("/function/arguments") else {
                    continue;
                };
                if let Some(text) = arguments.as_str() {
                    if let Ok(value) = serde_json::from_str::<Value>(text) {
                        *arguments = value;
                    }
                }
            }
        }
        let mut body = json!({
            "model": req.model,
            "messages": messages,
            "stream": false,
        });
        if !req.tools.is_empty() {
            body["tools"] = json!(req.tools.iter().map(openai_tool).collect::<Vec<Value>>());
        }
        if let Some(mt) = req.max_tokens {
            body["options"]["num_predict"] = json!(mt);
        }
        if let Some(t) = req.temperature {
            body["options"]["temperature"] = json!(t);
        }
        if let Some(tp) = req.top_p {
            body["options"]["top_p"] = json!(tp);
        }
        Ok(body)
    }
}

impl ProviderAdapter {
    fn parse_openai_response(&self, v: Value) -> PResult<ChatResponse> {
        let mut content = String::new();
        let mut reasoning = None;
        let mut tool_calls: Vec<ToolCall> = Vec::new();
        if let Some(choices) = v["choices"].as_array() {
            if let Some(ch) = choices.first() {
                if let Some(c) = ch["message"]["content"].as_str() {
                    content.push_str(c);
                }
                if let Some(rc) = ch["message"]["reasoning_content"].as_str() {
                    reasoning = Some(rc.to_string());
                }
                if let Some(tcs) = ch["message"]["tool_calls"].as_array() {
                    for tc in tcs {
                        let name = tc["function"]["name"]
                            .as_str()
                            .unwrap_or_default()
                            .to_string();
                        let args = tc["function"]["arguments"]
                            .as_str()
                            .and_then(|s| serde_json::from_str::<Value>(s).ok())
                            .unwrap_or(Value::Null);
                        let id = tc["id"]
                            .as_str()
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| format!("call_{}", Uuid::now_v7().simple()));
                        tool_calls.push(ToolCall {
                            id,
                            name,
                            arguments: args,
                        });
                    }
                }
                let fr = map_finish_reason(ch["finish_reason"].as_str());
                return Ok(ChatResponse {
                    content,
                    tool_calls,
                    reasoning_content: reasoning,
                    finish_reason: fr.0,
                    usage: parse_openai_usage(&v["usage"]),
                    model: v["model"].as_str().unwrap_or_default().to_string(),
                    latency_ms: 0,
                    raw_finish: fr.1,
                });
            }
        }
        Err(phoenix_core::PhoenixError::provider(
            self.inner.id.clone(),
            "response contained no choices",
        ))
    }

    fn parse_responses_response(&self, v: Value) -> PResult<ChatResponse> {
        if v["status"] == "failed" || !v["error"].is_null() {
            let message = v["error"]["message"]
                .as_str()
                .unwrap_or("Responses generation failed");
            return Err(phoenix_core::PhoenixError::provider(
                self.inner.id.clone(),
                self.redactor().redact(message),
            ));
        }
        let mut content = String::new();
        let mut reasoning = None;
        let mut tool_calls: Vec<ToolCall> = Vec::new();
        if let Some(items) = v["output"].as_array() {
            for item in items {
                match item["type"].as_str() {
                    Some("message") => {
                        if let Some(parts) = item["content"].as_array() {
                            for part in parts {
                                if part["type"].as_str() == Some("output_text") {
                                    if let Some(text) = part["text"].as_str() {
                                        content.push_str(text);
                                    }
                                }
                            }
                        }
                    }
                    Some("reasoning") => {
                        if let Some(parts) = item["summary"].as_array() {
                            let summary: Vec<&str> = parts
                                .iter()
                                .filter_map(|part| part["text"].as_str())
                                .collect();
                            if !summary.is_empty() {
                                reasoning = Some(summary.join("\n"));
                            }
                        }
                    }
                    Some("function_call") => {
                        let name = item["name"].as_str().unwrap_or_default().to_string();
                        let id = item["call_id"]
                            .as_str()
                            .or_else(|| item["id"].as_str())
                            .map(|value| value.to_string())
                            .unwrap_or_else(|| format!("call_{}", Uuid::now_v7().simple()));
                        let arguments = item["arguments"]
                            .as_str()
                            .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                            .unwrap_or(Value::Null);
                        tool_calls.push(ToolCall {
                            id,
                            name,
                            arguments,
                        });
                    }
                    _ => {}
                }
            }
        }
        Ok(ChatResponse {
            content,
            tool_calls,
            reasoning_content: reasoning,
            finish_reason: if !v["output"]
                .as_array()
                .is_none_or(|items| items.iter().all(|item| item["type"] != "function_call"))
            {
                FinishReason::ToolCalls
            } else if v["status"] == "incomplete" {
                FinishReason::Length
            } else {
                FinishReason::Stop
            },
            usage: parse_responses_usage(&v["usage"]),
            model: v["model"].as_str().unwrap_or_default().to_string(),
            latency_ms: 0,
            raw_finish: Some(v["status"].as_str().unwrap_or_default().to_string()),
        })
    }

    fn parse_anthropic_response(&self, v: Value) -> PResult<ChatResponse> {
        let mut content = String::new();
        let mut tool_calls: Vec<ToolCall> = Vec::new();
        if let Some(blocks) = v["content"].as_array() {
            for b in blocks {
                match b["type"].as_str() {
                    Some("text") => {
                        if let Some(t) = b["text"].as_str() {
                            content.push_str(t);
                        }
                    }
                    Some("tool_use") => {
                        let name = b["name"].as_str().unwrap_or_default().to_string();
                        let id = b["id"].as_str().unwrap_or_default().to_string();
                        let input = b["input"].clone();
                        tool_calls.push(ToolCall {
                            id,
                            name,
                            arguments: if input.is_null() {
                                Value::Object(serde_json::Map::new())
                            } else {
                                input
                            },
                        });
                    }
                    _ => {}
                }
            }
        }
        let fr = match v["stop_reason"].as_str() {
            Some("tool_use") => (FinishReason::ToolCalls, Some("tool_use".to_string())),
            Some("max_tokens") => (FinishReason::Length, Some("max_tokens".to_string())),
            Some("stop_sequence") => (FinishReason::Stop, Some("stop_sequence".to_string())),
            _ => (FinishReason::Stop, None),
        };
        Ok(ChatResponse {
            content,
            tool_calls,
            reasoning_content: None,
            finish_reason: fr.0,
            usage: parse_anthropic_usage(&v["usage"]),
            model: self.inner.id.clone(),
            latency_ms: 0,
            raw_finish: fr.1,
        })
    }

    fn parse_gemini_response(&self, v: Value) -> PResult<ChatResponse> {
        let mut content = String::new();
        let mut tool_calls: Vec<ToolCall> = Vec::new();
        if let Some(cands) = v["candidates"].as_array() {
            if let Some(c) = cands.first() {
                if let Some(parts) = c["content"]["parts"].as_array() {
                    for p in parts {
                        if let Some(t) = p["text"].as_str() {
                            content.push_str(t);
                        }
                        if let Some(fncall) = p["functionCall"].as_object() {
                            let name = fncall
                                .get("name")
                                .and_then(|x| x.as_str())
                                .unwrap_or_default()
                                .to_string();
                            let args = fncall
                                .get("args")
                                .cloned()
                                .unwrap_or(Value::Object(serde_json::Map::new()));
                            tool_calls.push(ToolCall {
                                id: format!("call_{}", Uuid::now_v7().simple()),
                                name,
                                arguments: args,
                            });
                        }
                    }
                }
                let fr = match c["finishReason"].as_str() {
                    Some("STOP") => (FinishReason::Stop, Some("STOP".to_string())),
                    Some("MAX_TOKENS") => (FinishReason::Length, Some("MAX_TOKENS".to_string())),
                    Some("SAFETY") => (FinishReason::ContentFilter, Some("SAFETY".to_string())),
                    _ => (
                        FinishReason::Unknown(c["finishReason"].as_str().unwrap_or("").to_string()),
                        None,
                    ),
                };
                return Ok(ChatResponse {
                    content,
                    tool_calls,
                    reasoning_content: None,
                    finish_reason: fr.0,
                    usage: parse_gemini_usage(&v["usageMetadata"]),
                    model: self.inner.id.clone(),
                    latency_ms: 0,
                    raw_finish: fr.1,
                });
            }
        }
        Err(phoenix_core::PhoenixError::provider(
            self.inner.id.clone(),
            "gemini response contained no candidates",
        ))
    }

    fn parse_ollama_response(&self, v: Value) -> PResult<ChatResponse> {
        let mut content = String::new();
        let mut tool_calls: Vec<ToolCall> = Vec::new();
        if let Some(msg) = v["message"].as_object() {
            if let Some(t) = msg.get("content").and_then(|x| x.as_str()) {
                content.push_str(t);
            }
            if let Some(tcs) = msg.get("tool_calls").and_then(|x| x.as_array()) {
                for tc in tcs {
                    let name = tc["function"]["name"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string();
                    let raw_args = &tc["function"]["arguments"];
                    let args = if raw_args.is_null() {
                        Value::Object(serde_json::Map::new())
                    } else {
                        raw_args.clone()
                    };
                    tool_calls.push(ToolCall {
                        id: format!("call_{}", Uuid::now_v7().simple()),
                        name,
                        arguments: args,
                    });
                }
            }
        }
        let fr = if v["done"].as_bool().unwrap_or(true) {
            (FinishReason::Stop, Some("stop".to_string()))
        } else {
            (FinishReason::Unknown("incomplete".into()), None)
        };
        Ok(ChatResponse {
            content,
            tool_calls,
            reasoning_content: None,
            finish_reason: fr.0,
            usage: if v["prompt_eval_count"].is_null() && v["eval_count"].is_null() {
                None
            } else {
                Some(Usage {
                    input_tokens: v["prompt_eval_count"].as_u64().unwrap_or(0),
                    output_tokens: v["eval_count"].as_u64().unwrap_or(0),
                    ..Default::default()
                })
            },
            model: self.inner.id.clone(),
            latency_ms: 0,
            raw_finish: fr.1,
        })
    }
}

impl ProviderAdapter {
    async fn stream_responses(&self, req: ChatRequest) -> PResult<ChatStream> {
        let body = self.to_responses_request(&req, true)?;
        let started = std::time::Instant::now();
        let resp = self
            .request_builder(self.completion_path())
            .json(&body)
            .send()
            .await
            .map_err(|error| {
                phoenix_core::PhoenixError::provider(
                    self.inner.id.clone(),
                    transport_detail(error, &self.redactor()),
                )
            })?;
        let status = resp.status();
        self.record_capture(
            "provider-transport-stream",
            self.completion_path(),
            &body,
            Some(status.as_u16()),
            None,
            started,
            None,
        );
        if !status.is_success() {
            return Err(map_http_error(&self.inner.id, &self.inner.api_key, resp).await);
        }
        let provider = self.inner.id.clone();
        let redactor = self.redactor();
        let events = sse_data_lines(resp, &provider, redactor.clone());
        let result = stream! {
            let mut events = Box::pin(events);
            let mut ended = false;
            let mut text_seen = false;
            let mut calls: HashMap<usize, bool> = HashMap::new();
            while let Some(event) = events.next().await {
                let data = match event { Ok(data) => data, Err(error) => { yield Err(error); return; } };
                let value: Value = match serde_json::from_str(&data) {
                    Ok(value) => value,
                    Err(error) => { yield Err(phoenix_core::PhoenixError::provider(provider.clone(), format!("invalid Responses event: {error}"))); return; }
                };
                match value["type"].as_str().unwrap_or_default() {
                    "response.output_text.delta" => {
                        text_seen = true;
                        yield Ok(ChatChunk {
                            delta_text: value["delta"].as_str().unwrap_or_default().into(),
                            ..Default::default()
                        });
                    }
                    "response.reasoning_summary_text.delta" => {
                        yield Ok(ChatChunk {
                            delta_reasoning: value["delta"].as_str().unwrap_or_default().into(),
                            ..Default::default()
                        });
                    }
                    "response.output_item.added" | "response.output_item.done"
                        if value["item"]["type"] == "function_call" =>
                    {
                        let index = value["output_index"].as_u64().unwrap_or(0) as usize;
                        let item = &value["item"];
                        let mut chunk = ChatChunk {
                            tool_call_index: Some(index),
                            ..Default::default()
                        };
                        if let std::collections::hash_map::Entry::Vacant(entry) =
                            calls.entry(index)
                        {
                            chunk.tool_call_id = item["call_id"].as_str().map(str::to_owned);
                            chunk.tool_call_name = item["name"].as_str().map(str::to_owned);
                            entry.insert(false);
                        }
                        if !calls[&index] {
                            if let Some(args) =
                                item["arguments"].as_str().filter(|args| !args.is_empty())
                            {
                                chunk.tool_call_arguments_delta = Some(args.into());
                                calls.insert(index, true);
                            }
                        }
                        if chunk.tool_call_name.is_some()
                            || chunk.tool_call_arguments_delta.is_some()
                        {
                            yield Ok(chunk);
                        }
                    }
                    "response.function_call_arguments.delta" => {
                        let index = value["output_index"].as_u64().unwrap_or(0) as usize;
                        calls.insert(index, true);
                        yield Ok(ChatChunk {
                            tool_call_index: Some(index),
                            tool_call_arguments_delta: value["delta"].as_str().map(str::to_owned),
                            ..Default::default()
                        });
                    }
                    "response.completed" | "response.incomplete" => {
                        let response = &value["response"];
                        if let Some(output) = response["output"].as_array() {
                            for (index, item) in output.iter().enumerate() {
                                if item["type"] == "function_call" && !calls.contains_key(&index) {
                                    calls.insert(index, true);
                                    yield Ok(ChatChunk {
                                        tool_call_index: Some(index),
                                        tool_call_id: item["call_id"].as_str().map(str::to_owned),
                                        tool_call_name: item["name"].as_str().map(str::to_owned),
                                        tool_call_arguments_delta: item["arguments"]
                                            .as_str()
                                            .map(str::to_owned),
                                        ..Default::default()
                                    });
                                }
                                if !text_seen && item["type"] == "message" {
                                    if let Some(parts) = item["content"].as_array() {
                                        for part in parts {
                                            if let Some(text) = part["text"].as_str() {
                                                yield Ok(ChatChunk {
                                                    delta_text: text.into(),
                                                    ..Default::default()
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        let finish = if value["type"] == "response.incomplete" {
                            FinishReason::Length
                        } else if calls.is_empty() {
                            FinishReason::Stop
                        } else {
                            FinishReason::ToolCalls
                        };
                        yield Ok(ChatChunk {
                            finish_reason: Some(finish),
                            usage: parse_responses_usage(&response["usage"]),
                            raw_finish: response["status"].as_str().map(str::to_owned),
                            ..Default::default()
                        });
                        ended = true;
                    }
                    "response.failed" | "error" => {
                        let message = value["error"]["message"]
                            .as_str()
                            .or_else(|| value["response"]["error"]["message"].as_str())
                            .or_else(|| value["message"].as_str())
                            .unwrap_or("Responses generation failed");
                        yield Err(phoenix_core::PhoenixError::provider(
                            provider.clone(),
                            redactor.redact(message),
                        ));
                        return;
                    }
                    _ => {}
                }
            }
            if !ended { yield Err(phoenix_core::PhoenixError::provider(provider, "Responses stream ended before a terminal event")); }
        };
        Ok(Box::pin(result))
    }

    async fn stream_openai(&self, req: ChatRequest) -> PResult<ChatStream> {
        let body = self.to_openai_request(&req, true)?;
        let started = std::time::Instant::now();
        let resp = self
            .request_builder(self.completion_path())
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                let detail = transport_detail(e, &self.redactor());
                self.record_capture(
                    "provider-transport-stream",
                    self.completion_path(),
                    &body,
                    None,
                    None,
                    started,
                    Some(detail.clone()),
                );
                phoenix_core::PhoenixError::provider(self.inner.id.clone(), detail)
            })?;
        let status = resp.status();
        self.record_capture(
            "provider-transport-stream",
            self.completion_path(),
            &body,
            Some(status.as_u16()),
            None,
            started,
            None,
        );
        if !status.is_success() {
            return Err(map_http_error(&self.inner.id, &self.inner.api_key, resp).await);
        }
        let provider = self.inner.id.clone();
        let s = sse_data_lines(resp, &provider, self.redactor());
        let st = stream! {
            let mut buf = Box::pin(s);
            while let Some(item) = buf.next().await {
                let data = match item {
                    Ok(d) => d,
                    Err(e) => { yield Err(e); return; }
                };
                let v: Value = match serde_json::from_str(&data) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                if let Some(choices) = v["choices"].as_array() {
                    for ch in choices {
                        let mut chunk = ChatChunk::default();
                        if let Some(text) = ch["delta"]["content"].as_str() {
                            chunk.delta_text = text.to_string();
                        }
                        if let Some(rc) = ch["delta"]["reasoning_content"].as_str() {
                            chunk.delta_reasoning = rc.to_string();
                        }
                        if let Some(tcs) = ch["delta"]["tool_calls"].as_array() {
                            for tc in tcs {
                                let mut tool_chunk = ChatChunk::default();
                                let idx = tc["index"].as_u64().unwrap_or(0) as usize;
                                tool_chunk.tool_call_index = Some(idx);
                                if let Some(id) = tc["id"].as_str() {
                                    tool_chunk.tool_call_id = Some(id.to_string());
                                }
                                if let Some(name) = tc["function"]["name"].as_str() {
                                    tool_chunk.tool_call_name = Some(name.to_string());
                                }
                                if let Some(args) = tc["function"]["arguments"].as_str() {
                                    tool_chunk.tool_call_arguments_delta = Some(args.to_string());
                                }
                                yield Ok(tool_chunk);
                            }
                        }
                        if let Some(fr) = ch["finish_reason"].as_str() {
                            let m = map_finish_reason(Some(fr));
                            chunk.finish_reason = Some(m.0);
                            chunk.raw_finish = m.1;
                        }
                        if !chunk.delta_text.is_empty()
                            || !chunk.delta_reasoning.is_empty()
                            || chunk.tool_call_id.is_some()
                            || chunk.tool_call_name.is_some()
                            || chunk.tool_call_arguments_delta.is_some()
                            || chunk.finish_reason.is_some()
                        {
                            yield Ok(chunk);
                        }
                    }
                }
                if let Some(usage) = v["usage"].as_object() {
                    if let Some(u) = parse_openai_usage(&Value::Object(usage.clone())) {
                        if u.input_tokens > 0 || u.output_tokens > 0 {
                            yield Ok(ChatChunk {
                                usage: Some(u),
                                ..Default::default()
                            });
                        }
                    }
                }
            }
        };
        Ok(Box::pin(st))
    }

    async fn stream_anthropic(&self, req: ChatRequest) -> PResult<ChatStream> {
        let (system, messages) = to_anthropic_messages(&req.messages);
        let body = self.to_anthropic_request(&req, &system, &messages, true)?;
        let started = std::time::Instant::now();
        let resp = self
            .request_builder(self.completion_path())
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                let detail = transport_detail(e, &self.redactor());
                self.record_capture(
                    "provider-transport-stream",
                    self.completion_path(),
                    &body,
                    None,
                    None,
                    started,
                    Some(detail.clone()),
                );
                phoenix_core::PhoenixError::provider(self.inner.id.clone(), detail)
            })?;
        let status = resp.status();
        self.record_capture(
            "provider-transport-stream",
            self.completion_path(),
            &body,
            Some(status.as_u16()),
            None,
            started,
            None,
        );
        if !status.is_success() {
            return Err(map_http_error(&self.inner.id, &self.inner.api_key, resp).await);
        }
        let provider = self.inner.id.clone();
        let redactor = self.redactor();
        let s = sse_event_lines(resp, &provider, redactor.clone());
        let st = stream! {
            let mut buf = Box::pin(s);
            let mut partial_args: std::collections::HashMap<usize, String> = std::collections::HashMap::new();
            let mut usage: Option<Usage> = None;
            while let Some(item) = buf.next().await {
                let (event, data) = match item {
                    Ok(d) => d,
                    Err(e) => { yield Err(e); return; }
                };
                let v: Value = match serde_json::from_str(&data) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                match event.as_str() {
                    "message_start" => {
                        // AL-05: no usage object in message_start => no usage
                        // chunk is emitted; the agent records "unknown".
                        usage = parse_anthropic_usage(&v["message"]["usage"]);
                        yield Ok(ChatChunk { usage, ..Default::default() });
                    }
                    "content_block_delta" => {
                        if let Some(delta) = v["delta"].as_object() {
                            let mut chunk = ChatChunk::default();
                            if delta.get("type").and_then(|x| x.as_str()) == Some("text_delta") {
                                if let Some(t) = delta.get("text").and_then(|x| x.as_str()) {
                                    chunk.delta_text = t.to_string();
                                }
                            } else if delta.get("type").and_then(|x| x.as_str()) == Some("input_json_delta") {
                                if let Some(pj) = delta.get("partial_json").and_then(|x| x.as_str()) {
                                    let idx = v["index"].as_u64().unwrap_or(0) as usize;
                                    partial_args.entry(idx).or_default().push_str(pj);
                                    chunk.tool_call_index = Some(idx);
                                    chunk.tool_call_arguments_delta = Some(pj.to_string());
                                }
                            }
                            if !chunk.delta_text.is_empty() || chunk.tool_call_arguments_delta.is_some() {
                                yield Ok(chunk);
                            }
                        }
                    }
                    "content_block_start" => {
                        if v["content_block"]["type"].as_str() == Some("tool_use") {
                            yield Ok(ChatChunk {
                                tool_call_index: v["index"].as_u64().map(|i| i as usize),
                                tool_call_id: v["content_block"]["id"]
                                    .as_str()
                                    .map(str::to_owned),
                                tool_call_name: v["content_block"]["name"]
                                    .as_str()
                                    .map(str::to_owned),
                                ..Default::default()
                            });
                        }
                    }
                    "message_delta" => {
                        if usage.is_none() && v["usage"]["output_tokens"].as_u64().is_some() {
                            usage = Some(Usage::default());
                        }
                        let merged = if let Some(u) = usage.as_mut() {
                            if let Some(output_tokens) = v["usage"]["output_tokens"].as_u64() { u.output_tokens = output_tokens; }
                            Some(*u)
                        } else {
                            None
                        };
                        if let Some(u) = merged {
                            yield Ok(ChatChunk { usage: Some(u), ..Default::default() });
                        }
                        if let Some(fr) = v["delta"]["stop_reason"].as_str() {
                            let m = match fr {
                                "tool_use" => (FinishReason::ToolCalls, Some("tool_use".to_string())),
                                "max_tokens" => (FinishReason::Length, Some("max_tokens".to_string())),
                                _ => (FinishReason::Stop, Some(fr.to_string())),
                            };
                            yield Ok(ChatChunk {
                                finish_reason: Some(m.0),
                                raw_finish: m.1,
                                ..Default::default()
                            });
                        }
                    }
                    "error" => {
                        yield Err(phoenix_core::PhoenixError::provider(provider.clone(), redactor.redact(v["error"]["message"].as_str().unwrap_or("Anthropic streaming failed")))); return;
                    }
                    _ => {}
                }
            }
        };
        Ok(Box::pin(st))
    }

    async fn stream_ollama(&self, req: ChatRequest) -> PResult<ChatStream> {
        let mut body = self.to_ollama_request(&req)?;
        body["stream"] = json!(true);
        let started = std::time::Instant::now();
        let resp = self
            .request_builder(self.completion_path())
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                let detail = transport_detail(e, &self.redactor());
                self.record_capture(
                    "provider-transport-stream",
                    self.completion_path(),
                    &body,
                    None,
                    None,
                    started,
                    Some(detail.clone()),
                );
                phoenix_core::PhoenixError::provider(self.inner.id.clone(), detail)
            })?;
        let status = resp.status();
        self.record_capture(
            "provider-transport-stream",
            self.completion_path(),
            &body,
            Some(status.as_u16()),
            None,
            started,
            None,
        );
        if !status.is_success() {
            return Err(map_http_error(&self.inner.id, &self.inner.api_key, resp).await);
        }
        let provider = self.inner.id.clone();
        let redactor = self.redactor();
        let s = ndjson_lines(resp, &provider, redactor.clone());
        let st = stream! {
            let mut buf = Box::pin(s);
            while let Some(item) = buf.next().await {
                let data = match item {
                    Ok(d) => d,
                    Err(e) => { yield Err(e); return; }
                };
                let v: Value = match serde_json::from_str(&data) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                let mut chunk = ChatChunk::default();
                if let Some(t) = v["message"]["content"].as_str() {
                    chunk.delta_text = t.to_string();
                }
                if let Some(tcs) = v["message"]["tool_calls"].as_array() {
                    for (index, tc) in tcs.iter().enumerate() {
                        let mut tool_chunk = ChatChunk {tool_call_index:Some(index),tool_call_id:Some(format!("call_{}",Uuid::now_v7().simple())), ..Default::default()};
                        if let Some(name) = tc["function"]["name"].as_str() {
                            tool_chunk.tool_call_name = Some(name.to_string());
                        }
                        if !tc["function"]["arguments"].is_null() {
                            tool_chunk.tool_call_arguments_delta = Some(tc["function"]["arguments"].as_str().map(str::to_owned)
                                .unwrap_or_else(||tc["function"]["arguments"].to_string()));
                        }
                        yield Ok(tool_chunk);
                    }
                }
                if v["done"] == true {
                    chunk.finish_reason = Some(if v["message"]["tool_calls"].as_array().is_some_and(|calls| !calls.is_empty()) {FinishReason::ToolCalls} else {FinishReason::Stop});
                    // AL-05: an Ollama `done` frame without token counters is not
                    // a measured zero-token usage observation.
                    if v.get("prompt_eval_count").is_some() || v.get("eval_count").is_some() {
                        chunk.usage = Some(Usage { input_tokens:v["prompt_eval_count"].as_u64().unwrap_or(0),output_tokens:v["eval_count"].as_u64().unwrap_or(0),..Default::default() });
                    }
                }
                if !v["error"].is_null() {
                    yield Err(phoenix_core::PhoenixError::provider(provider.clone(), redactor.redact(v["error"].as_str().unwrap_or("Ollama failed"))));return;
                }
                if !chunk.delta_text.is_empty() || chunk.finish_reason.is_some() || chunk.usage.is_some() {
                    yield Ok(chunk);
                }
            }
        };
        Ok(Box::pin(st))
    }
}

async fn map_http_error(
    provider: &str,
    api_key: &SecretType,
    resp: reqwest::Response,
) -> phoenix_core::PhoenixError {
    let status = resp.status().as_u16();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    let text = resp.text().await.unwrap_or_default();
    let redactor = provider_redactor(api_key);
    let mut error = http_error(provider, !api_key.is_empty(), status, &text, &redactor);
    if let phoenix_core::PhoenixError::RateLimited { retry_after_ms, .. } = &mut error {
        if let Some(seconds) = retry_after {
            *retry_after_ms = seconds.saturating_mul(1000);
        }
    }
    error
}

/// The house redactor with `api_key` registered as a secret to mask.
fn provider_redactor(api_key: &SecretType) -> Redactor {
    let mut redactor = Redactor::new();
    redactor.register_secret(api_key.expose());
    redactor
}

fn http_error(
    provider: &str,
    api_key_configured: bool,
    status: u16,
    text: &str,
    redactor: &Redactor,
) -> phoenix_core::PhoenixError {
    let retryable = status == 408 || status == 409 || status == 429 || status >= 500;
    if status == 429 {
        return phoenix_core::PhoenixError::RateLimited {
            provider: provider.to_string(),
            retry_after_ms: 1000,
        };
    }
    let missing_key = !api_key_configured && matches!(status, 401 | 403);
    let message = if missing_key {
        format!(
            "no API key is configured for this provider; HTTP {status}: {}",
            provider_detail(text, redactor)
        )
    } else {
        format!("HTTP {status}: {}", provider_detail(text, redactor))
    };
    phoenix_core::PhoenixError::Provider {
        provider: provider.to_string(),
        message,
        status: Some(status),
        retryable,
    }
}

/// Bounded, human-readable detail from a provider failure body.
///
/// A bot-challenge or gateway error page is HTML (often a Cloudflare
/// interstitial) that says nothing useful when quoted into a run error;
/// collapse it to one sentence instead of copying markup.
fn provider_detail(text: &str, redactor: &Redactor) -> String {
    if text.trim_start().starts_with('<') {
        let lower = text.to_ascii_lowercase();
        let cause = if lower.contains("cloudflare") {
            "a Cloudflare challenge page"
        } else {
            "an HTML error page"
        };
        return format!(
            "the endpoint returned {cause} instead of an API response; it is likely blocked by a bot check or is not an OpenAI-compatible API"
        );
    }
    // Redact before truncating: a key that straddles the bound must be
    // masked whole, never kept as a prefix.
    redactor.redact(text).chars().take(500).collect()
}

fn map_finish_reason(reason: Option<&str>) -> (FinishReason, Option<String>) {
    match reason {
        Some("stop") => (FinishReason::Stop, Some("stop".into())),
        Some("tool_calls") | Some("tool_use") => {
            (FinishReason::ToolCalls, Some("tool_calls".into()))
        }
        Some("length") => (FinishReason::Length, Some("length".into())),
        Some("content_filter") => (FinishReason::ContentFilter, Some("content_filter".into())),
        Some(other) => (
            FinishReason::Unknown(other.to_string()),
            Some(other.to_string()),
        ),
        None => (FinishReason::Stop, None),
    }
}

/// AL-05: a missing usage object is "unknown", not a measured zero. The same
/// applies to an object that carries none of the provider's token fields —
/// `{}` is an absent observation, not a measured zero-token response.
fn usage_object_has_counts(value: &Value, fields: &[&str]) -> bool {
    value.is_object() && fields.iter().any(|field| value.get(*field).is_some())
}

fn parse_openai_usage(v: &Value) -> Option<Usage> {
    if !usage_object_has_counts(v, &["prompt_tokens", "completion_tokens", "total_tokens"]) {
        return None;
    }
    Some(Usage {
        input_tokens: v["prompt_tokens"].as_u64().unwrap_or(0),
        output_tokens: v["completion_tokens"].as_u64().unwrap_or(0),
        cached_input_tokens: v["prompt_tokens_details"]["cached_tokens"].as_u64(),
        reasoning_tokens: v["completion_tokens_details"]["reasoning_tokens"].as_u64(),
        ..Default::default()
    })
}

fn parse_responses_usage(v: &Value) -> Option<Usage> {
    if !usage_object_has_counts(v, &["input_tokens", "output_tokens", "total_tokens"]) {
        return None;
    }
    Some(Usage {
        input_tokens: v["input_tokens"].as_u64().unwrap_or(0),
        output_tokens: v["output_tokens"].as_u64().unwrap_or(0),
        cached_input_tokens: v["input_tokens_details"]["cached_tokens"].as_u64(),
        reasoning_tokens: v["output_tokens_details"]["reasoning_tokens"].as_u64(),
        ..Default::default()
    })
}

fn parse_anthropic_usage(v: &Value) -> Option<Usage> {
    if !usage_object_has_counts(v, &["input_tokens", "output_tokens"]) {
        return None;
    }
    Some(Usage {
        input_tokens: v["input_tokens"].as_u64().unwrap_or(0),
        output_tokens: v["output_tokens"].as_u64().unwrap_or(0),
        ..Default::default()
    })
}

fn parse_gemini_usage(v: &Value) -> Option<Usage> {
    if !usage_object_has_counts(
        v,
        &[
            "promptTokenCount",
            "candidatesTokenCount",
            "totalTokenCount",
        ],
    ) {
        return None;
    }
    Some(Usage {
        input_tokens: v["promptTokenCount"].as_u64().unwrap_or(0),
        output_tokens: v["candidatesTokenCount"].as_u64().unwrap_or(0),
        ..Default::default()
    })
}

fn openai_message(m: &Message) -> PResult<Value> {
    let mut parts = Vec::new();
    let mut has_image = false;
    for p in &m.parts {
        match p {
            phoenix_core::ContentPart::Text { text } => {
                parts.push(json!({ "type": "text", "text": text }))
            }
            phoenix_core::ContentPart::Image {
                media_type,
                url,
                data_base64,
            } => {
                has_image = true;
                if let Some(d) = data_base64 {
                    parts.push(json!({ "type": "image_url", "image_url": { "url": format!("data:{};base64,{}", media_type, d) } }));
                } else if let Some(u) = url {
                    parts.push(json!({ "type": "image_url", "image_url": { "url": u } }));
                }
            }
            phoenix_core::ContentPart::File { .. } => {
                parts.push(json!({ "type": "text", "text": "[file attachment]" }))
            }
        }
    }
    let content = if has_image {
        Value::Array(parts)
    } else {
        json!(m.text())
    };

    let mut msg = json!({ "role": m.role.as_str(), "content": content });
    if m.role == Role::Assistant && !m.tool_calls.is_empty() {
        msg["tool_calls"] = json!(m
            .tool_calls
            .iter()
            .map(|tc| json!({
                "id": tc.id,
                "type": "function",
                "function": { "name": tc.name, "arguments": tc.arguments.to_string() }
            }))
            .collect::<Vec<Value>>());
    }
    if m.role == Role::Tool {
        if let Some(id) = &m.tool_call_id {
            msg["tool_call_id"] = json!(id);
        }
        if let Some(name) = &m.name {
            msg["name"] = json!(name);
        }
        msg["role"] = json!("tool");
    }
    Ok(msg)
}

fn openai_tool(t: &ToolSpec) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": t.name,
            "description": t.description,
            "parameters": t.input_schema,
        }
    })
}

fn openai_tool_choice(tc: &ToolChoice) -> Value {
    match tc {
        ToolChoice::Auto => json!("auto"),
        ToolChoice::None => json!("none"),
        ToolChoice::Required => json!("required"),
        ToolChoice::Tool(name) => json!({ "type": "function", "function": { "name": name } }),
    }
}

fn openai_response_format(rf: &ResponseFormat) -> Value {
    match rf {
        ResponseFormat::Text => json!("text"),
        ResponseFormat::JsonObject => json!({ "type": "json_object" }),
        ResponseFormat::JsonSchema { schema, name } => json!({
            "type": "json_schema",
            "json_schema": { "name": name, "schema": schema }
        }),
    }
}

fn anthropic_tool(t: &ToolSpec) -> Value {
    json!({
        "name": t.name,
        "description": t.description,
        "input_schema": t.input_schema,
    })
}

fn anthropic_tool_choice(tc: &ToolChoice) -> Value {
    match tc {
        ToolChoice::Auto => json!({ "type": "auto" }),
        ToolChoice::None => json!({ "type": "none" }),
        ToolChoice::Required => json!({ "type": "any" }),
        ToolChoice::Tool(name) => json!({ "type": "tool", "name": name }),
    }
}

fn gemini_tool(t: &ToolSpec) -> Value {
    json!({
        "name": t.name,
        "description": t.description,
        "parameters": t.input_schema,
    })
}

fn message_parts_to_gemini(m: &Message) -> Vec<Value> {
    let mut parts = Vec::new();
    for p in &m.parts {
        match p {
            phoenix_core::ContentPart::Text { text } => parts.push(json!({ "text": text })),
            phoenix_core::ContentPart::Image {
                media_type,
                url,
                data_base64,
            } => {
                if let Some(d) = data_base64 {
                    parts.push(json!({ "inline_data": { "mime_type": media_type, "data": d } }));
                } else if let Some(u) = url {
                    parts.push(json!({ "file_data": { "mime_type": media_type, "file_uri": u } }));
                }
            }
            phoenix_core::ContentPart::File {
                media_type,
                name,
                data_base64,
            } => {
                if let Some(d) = data_base64 {
                    parts.push(json!({ "inline_data": { "mime_type": media_type, "data": d } }));
                } else {
                    parts.push(json!({ "text": format!("[file: {}]", name) }));
                }
            }
        }
    }
    if parts.is_empty() {
        parts.push(json!({ "text": "" }));
    }
    parts
}

fn to_anthropic_messages(messages: &[Message]) -> (Option<String>, Vec<Value>) {
    let mut system: Option<String> = None;
    let mut out: Vec<Value> = Vec::new();
    for m in messages {
        match m.role {
            Role::System => {
                system = Some(m.text());
            }
            Role::Assistant => {
                let mut content = Vec::new();
                let text = m.text();
                if !text.is_empty() {
                    content.push(json!({ "type": "text", "text": text }));
                }
                for tc in &m.tool_calls {
                    content.push(json!({
                        "type": "tool_use",
                        "id": tc.id,
                        "name": tc.name,
                        "input": tc.arguments
                    }));
                }
                out.push(json!({ "role": "assistant", "content": content }));
            }
            Role::User => {
                out.push(json!({ "role": "user", "content": m.text() }));
            }
            Role::Tool => {
                let result_block = json!({
                    "type": "tool_result",
                    "tool_use_id": m.tool_call_id.clone().unwrap_or_default(),
                    "content": m.text(),
                });
                if let Some(last) = out.last_mut() {
                    if last["role"].as_str() == Some("user") && last["content"].is_array() {
                        let arr = last["content"].as_array_mut().unwrap();
                        if !arr.is_empty() && arr[0]["type"].as_str() == Some("tool_result") {
                            arr.push(result_block);
                            continue;
                        }
                    }
                }
                out.push(json!({ "role": "user", "content": vec![result_block] }));
            }
        }
    }
    (system, out)
}

/// Bounded, redacted detail from a transport failure.
///
/// `reqwest::Error`'s `Display` quotes the request URL, which may carry
/// credentials in its userinfo or query string, so the URL is dropped and only
/// the host is kept. The cause chain is appended and the whole text passes
/// through the redactor before it can reach a persisted run error.
fn transport_detail(error: reqwest::Error, redactor: &Redactor) -> String {
    let host = error
        .url()
        .and_then(reqwest::Url::host_str)
        .map(str::to_owned);
    let stripped = error.without_url();
    let mut text = stripped.to_string();
    let mut source = std::error::Error::source(&stripped);
    while let Some(cause) = source {
        text.push_str(&format!(": {cause}"));
        source = std::error::Error::source(cause);
    }
    let text = redactor.redact(&text);
    match host {
        Some(host) => format!("{host}: {text}"),
        None => text,
    }
}

/// Incremental newline splitter for streamed provider payloads.
///
/// Chunks are appended to one buffer and complete lines are handed out as
/// ranges; the consumed prefix is reclaimed once per chunk instead of once per
/// line. The old `drain(..=nl).collect()` moved the whole remaining buffer for
/// every line, which is quadratic in the number of lines in a chunk.
struct LineBuffer {
    buf: String,
    start: usize,
}

impl LineBuffer {
    fn new() -> Self {
        Self {
            buf: String::new(),
            start: 0,
        }
    }

    fn push_str(&mut self, chunk: &str) {
        if self.start > 0 {
            let consumed = self.start;
            self.buf.drain(..consumed);
            self.start = 0;
        }
        self.buf.push_str(chunk);
    }

    /// The range of the next complete line, without its trailing `\n`.
    fn next_line(&mut self) -> Option<std::ops::Range<usize>> {
        let start = self.start;
        let newline = self.buf[start..].find('\n')?;
        let line = start..start + newline;
        self.start = line.end + 1;
        Some(line)
    }

    fn slice(&self, range: std::ops::Range<usize>) -> &str {
        &self.buf[range]
    }
}

/// The payload of an SSE `data:` line, if the line carries one.
fn sse_data(line: &str) -> Option<&str> {
    line.trim_end_matches(['\r', '\n'])
        .strip_prefix("data:")
        .map(str::trim_start)
}

/// The event name of an SSE `event:` line, if the line carries one.
fn sse_event(line: &str) -> Option<&str> {
    line.trim_end_matches(['\r', '\n'])
        .strip_prefix("event:")
        .map(str::trim_start)
}

fn sse_data_lines(
    resp: reqwest::Response,
    provider: &str,
    redactor: Redactor,
) -> impl futures_util::Stream<Item = PResult<String>> + Send {
    let provider = provider.to_string();
    let mut lines = LineBuffer::new();
    let mut bytes = Box::pin(resp.bytes_stream());
    stream! {
        while let Some(chunk) = bytes.next().await {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => { yield Err(phoenix_core::PhoenixError::provider(provider.clone(), transport_detail(e, &redactor))); return; }
            };
            lines.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(range) = lines.next_line() {
                let payload = {
                    let line = lines.slice(range);
                    match sse_data(line) {
                        Some("[DONE]") => return,
                        Some(data) => Some(data.to_string()),
                        None => None,
                    }
                };
                if let Some(data) = payload {
                    yield Ok(data);
                }
            }
        }
    }
}

fn sse_event_lines(
    resp: reqwest::Response,
    provider: &str,
    redactor: Redactor,
) -> impl futures_util::Stream<Item = PResult<(String, String)>> + Send {
    let provider = provider.to_string();
    let mut lines = LineBuffer::new();
    let mut bytes = Box::pin(resp.bytes_stream());
    stream! {
        let mut pending_event = String::new();
        while let Some(chunk) = bytes.next().await {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => { yield Err(phoenix_core::PhoenixError::provider(provider.clone(), transport_detail(e, &redactor))); return; }
            };
            lines.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(range) = lines.next_line() {
                let (event, data) = {
                    let line = lines.slice(range);
                    (
                        sse_event(line).map(str::to_string),
                        sse_data(line).map(str::to_string),
                    )
                };
                if let Some(event) = event {
                    pending_event = event;
                } else if let Some(data) = data {
                    if data == "[DONE]" {
                        return;
                    }
                    let event = std::mem::take(&mut pending_event);
                    yield Ok((event, data));
                }
            }
        }
    }
}

fn ndjson_lines(
    resp: reqwest::Response,
    provider: &str,
    redactor: Redactor,
) -> impl futures_util::Stream<Item = PResult<String>> + Send {
    let provider = provider.to_string();
    let mut lines = LineBuffer::new();
    let mut bytes = Box::pin(resp.bytes_stream());
    stream! {
        while let Some(chunk) = bytes.next().await {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => { yield Err(phoenix_core::PhoenixError::provider(provider.clone(), transport_detail(e, &redactor))); return; }
            };
            lines.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(range) = lines.next_line() {
                let payload = {
                    let line = lines.slice(range).trim();
                    if line.is_empty() {
                        None
                    } else {
                        Some(line.to_string())
                    }
                };
                if let Some(line) = payload {
                    yield Ok(line);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn an_ollama_adapter() -> ProviderAdapter {
        ProviderAdapter::new(AdapterConfig::from_parts(
            "ollama",
            ProviderKind::Ollama,
            phoenix_config::WireApi::ChatCompletions,
            "http://localhost:11434",
            SecretType::new(""),
            30_000,
            0,
            HashMap::new(),
        ))
        .expect("the adapter builds")
    }

    /// AL-05 regression: an omitted usage object must not become a measured
    /// zero-token observation.
    #[test]
    fn an_absent_usage_object_is_unknown_for_every_wire_format() {
        assert_eq!(parse_openai_usage(&Value::Null), None);
        assert_eq!(parse_responses_usage(&Value::Null), None);
        assert_eq!(parse_anthropic_usage(&Value::Null), None);
        assert_eq!(parse_gemini_usage(&Value::Null), None);

        // An empty/unrecognized usage object is also an absent observation:
        // collapsing it to Usage::default() would claim zero billed tokens.
        assert_eq!(parse_openai_usage(&json!({})), None);
        assert_eq!(parse_openai_usage(&json!({"unrecognized": 7})), None);
        assert_eq!(parse_responses_usage(&json!({})), None);
        assert_eq!(parse_anthropic_usage(&json!({})), None);
        assert_eq!(parse_gemini_usage(&json!({})), None);

        let measured = parse_openai_usage(&json!({
            "prompt_tokens": 11,
            "completion_tokens": 4
        }))
        .expect("a reported usage object is preserved");
        assert_eq!(measured.input_tokens, 11);
        assert_eq!(measured.output_tokens, 4);
    }

    #[test]
    fn an_ollama_request_carries_tool_arguments_as_an_object() {
        let adapter = an_ollama_adapter();
        let call = ToolCall::new("fs_write", json!({"path": "probe.txt", "content": "hello"}));
        let request = ChatRequest::new(
            "llama3.1:8b",
            vec![Message::assistant_tool_calls(vec![call], "")],
        );
        let body = adapter
            .to_ollama_request(&request)
            .expect("the body builds");
        let arguments = &body["messages"][0]["tool_calls"][0]["function"]["arguments"];
        assert!(
            arguments.is_object(),
            "the arguments must be an object for Ollama: {arguments}"
        );
        assert_eq!(arguments["path"], json!("probe.txt"));
        assert_eq!(arguments["content"], json!("hello"));
    }

    #[test]
    fn an_ollama_request_without_tool_calls_is_unchanged() {
        let adapter = an_ollama_adapter();
        let request = ChatRequest::new("llama3.1:8b", vec![Message::user("hello")]);
        let body = adapter
            .to_ollama_request(&request)
            .expect("the body builds");
        assert_eq!(body["messages"][0]["role"], json!("user"));
        assert_eq!(body["messages"][0]["content"], json!("hello"));
        assert!(body["messages"][0].get("tool_calls").is_none());
    }

    #[test]
    fn a_base_url_that_names_the_version_is_not_doubled() {
        let adapter = ProviderAdapter::new(AdapterConfig::from_parts(
            "ovh",
            ProviderKind::OpenAiCompatible,
            phoenix_config::WireApi::ChatCompletions,
            "https://gateway.example/v1",
            SecretType::new(""),
            30_000,
            0,
            HashMap::new(),
        ))
        .expect("the adapter builds");
        assert_eq!(
            adapter.endpoint("/v1/chat/completions"),
            "https://gateway.example/v1/chat/completions"
        );
    }

    #[test]
    fn a_base_url_without_the_version_gets_it() {
        let adapter = ProviderAdapter::new(AdapterConfig::from_parts(
            "openrouter",
            ProviderKind::OpenAiCompatible,
            phoenix_config::WireApi::ChatCompletions,
            "https://openrouter.ai/api",
            SecretType::new(""),
            30_000,
            0,
            HashMap::new(),
        ))
        .expect("the adapter builds");
        assert_eq!(
            adapter.endpoint("/v1/chat/completions"),
            "https://openrouter.ai/api/v1/chat/completions"
        );
    }

    /// The same input split into different chunk boundaries: one piece, empty
    /// pieces, one char per piece, and a split near the middle.
    fn chunk_variants(input: &str) -> Vec<Vec<&str>> {
        let mut variants = vec![vec![input], vec![""], vec!["", input, ""]];
        let one_char: Vec<&str> = input
            .char_indices()
            .map(|(index, ch)| &input[index..index + ch.len_utf8()])
            .collect();
        variants.push(one_char);
        let mid = (0..=input.len() / 2)
            .rev()
            .find(|index| input.is_char_boundary(*index))
            .unwrap();
        variants.push(vec![&input[..mid], &input[mid..]]);
        variants
    }

    #[test]
    fn the_line_buffer_yields_the_same_lines_as_the_old_drain_loop() {
        fn old(chunks: &[&str]) -> Vec<String> {
            let mut buf = String::new();
            let mut out = Vec::new();
            for chunk in chunks {
                buf.push_str(chunk);
                while let Some(nl) = buf.find('\n') {
                    let line: String = buf.drain(..=nl).collect();
                    out.push(line.trim_end_matches(['\r', '\n']).to_string());
                }
            }
            out
        }
        fn new(chunks: &[&str]) -> Vec<String> {
            let mut lines = LineBuffer::new();
            let mut out = Vec::new();
            for chunk in chunks {
                lines.push_str(chunk);
                while let Some(range) = lines.next_line() {
                    let line = lines
                        .slice(range)
                        .trim_end_matches(['\r', '\n'])
                        .to_string();
                    out.push(line);
                }
            }
            out
        }
        let input = "alpha\r\nbeta\n\nmulti-byte héllo 🦀\nno trailing newline";
        for chunks in chunk_variants(input) {
            assert_eq!(new(&chunks), old(&chunks), "chunks: {chunks:?}");
        }
    }

    #[test]
    fn the_sse_data_reader_extracts_the_same_payloads_as_before() {
        fn old(chunks: &[&str]) -> Vec<String> {
            let mut buf = String::new();
            let mut out = Vec::new();
            'chunks: for chunk in chunks {
                buf.push_str(chunk);
                while let Some(nl) = buf.find('\n') {
                    let line: String = buf.drain(..=nl).collect();
                    let line = line.trim_end_matches(['\r', '\n']).to_string();
                    if let Some(rest) = line.strip_prefix("data:") {
                        let data = rest.trim_start().to_string();
                        if data == "[DONE]" {
                            break 'chunks;
                        }
                        out.push(data);
                    }
                }
            }
            out
        }
        fn new(chunks: &[&str]) -> Vec<String> {
            let mut lines = LineBuffer::new();
            let mut out = Vec::new();
            'chunks: for chunk in chunks {
                lines.push_str(chunk);
                while let Some(range) = lines.next_line() {
                    let payload = sse_data(lines.slice(range)).map(str::to_string);
                    match payload {
                        Some(data) if data == "[DONE]" => break 'chunks,
                        Some(data) => out.push(data),
                        None => {}
                    }
                }
            }
            out
        }
        let input = "data: first\r\n\ndata: second\n: comment\ndata: multi héllo 🦀\n\ndata: [DONE]\ndata: after done\n";
        for chunks in chunk_variants(input) {
            assert_eq!(new(&chunks), old(&chunks), "chunks: {chunks:?}");
        }
    }

    #[test]
    fn the_sse_event_reader_pairs_the_same_events_as_before() {
        fn old(chunks: &[&str]) -> Vec<(String, String)> {
            let mut buf = String::new();
            let mut out = Vec::new();
            let mut pending_event = String::new();
            'chunks: for chunk in chunks {
                buf.push_str(chunk);
                while let Some(nl) = buf.find('\n') {
                    let line: String = buf.drain(..=nl).collect();
                    let line = line.trim_end_matches(['\r', '\n']).to_string();
                    if let Some(rest) = line.strip_prefix("event:") {
                        pending_event = rest.trim_start().to_string();
                    } else if let Some(rest) = line.strip_prefix("data:") {
                        let data = rest.trim_start().to_string();
                        if data == "[DONE]" {
                            break 'chunks;
                        }
                        let event = std::mem::take(&mut pending_event);
                        out.push((event, data));
                    }
                }
            }
            out
        }
        fn new(chunks: &[&str]) -> Vec<(String, String)> {
            let mut lines = LineBuffer::new();
            let mut out = Vec::new();
            let mut pending_event = String::new();
            'chunks: for chunk in chunks {
                lines.push_str(chunk);
                while let Some(range) = lines.next_line() {
                    let (event, data) = {
                        let line = lines.slice(range);
                        (
                            sse_event(line).map(str::to_string),
                            sse_data(line).map(str::to_string),
                        )
                    };
                    if let Some(event) = event {
                        pending_event = event;
                    } else if let Some(data) = data {
                        if data == "[DONE]" {
                            break 'chunks;
                        }
                        let event = std::mem::take(&mut pending_event);
                        out.push((event, data));
                    }
                }
            }
            out
        }
        let input = "event: message_start\r\ndata: {\"a\": 1}\n\nevent: content\ndata: héllo 🦀\n\ndata: orphan\nevent: done\ndata: [DONE]\ndata: after done\n";
        for chunks in chunk_variants(input) {
            assert_eq!(new(&chunks), old(&chunks), "chunks: {chunks:?}");
        }
    }

    #[test]
    fn the_ndjson_reader_extracts_the_same_lines_as_before() {
        fn old(chunks: &[&str]) -> Vec<String> {
            let mut buf = String::new();
            let mut out = Vec::new();
            for chunk in chunks {
                buf.push_str(chunk);
                while let Some(nl) = buf.find('\n') {
                    let line: String = buf.drain(..=nl).collect();
                    let line = line.trim().to_string();
                    if !line.is_empty() {
                        out.push(line);
                    }
                }
            }
            out
        }
        fn new(chunks: &[&str]) -> Vec<String> {
            let mut lines = LineBuffer::new();
            let mut out = Vec::new();
            for chunk in chunks {
                lines.push_str(chunk);
                while let Some(range) = lines.next_line() {
                    let line = lines.slice(range).trim().to_string();
                    if !line.is_empty() {
                        out.push(line);
                    }
                }
            }
            out
        }
        let input = "{\"a\": 1}\r\n\n   \n{\"b\": \"héllo 🦀\"}\n{\"c\": 3}";
        for chunks in chunk_variants(input) {
            assert_eq!(new(&chunks), old(&chunks), "chunks: {chunks:?}");
        }
    }

    /// `reqwest::Error` has no public constructor, so the detail formatter is
    /// exercised with a real request to a closed loopback port: the URL is
    /// present in the raw error and must not survive formatting.
    #[tokio::test]
    async fn a_transport_error_keeps_the_host_but_not_a_url_credential() {
        let redactor = Redactor::new().with_secrets(&["sk-test-123"]);
        let error = reqwest::Client::new()
            .post("http://127.0.0.1:9/v1/chat/completions?api_key=sk-test-123")
            .send()
            .await
            .expect_err("a closed port must fail");
        // RED evidence: the raw reqwest display carries the URL, and with it
        // the credential; the formatter under test must drop it.
        let raw = error.to_string();
        assert!(raw.contains("sk-test-123"), "{raw}");
        let detail = transport_detail(error, &redactor);
        assert!(!detail.contains("sk-test-123"), "{detail}");
        assert!(detail.contains("127.0.0.1"), "{detail}");
    }

    /// Flattens a provider error into its parts for assertions; a different
    /// class yields values the assertions below reject with a readable diff.
    fn provider_parts(error: &phoenix_core::PhoenixError) -> (String, String, Option<u16>, bool) {
        match error {
            phoenix_core::PhoenixError::Provider {
                provider,
                message,
                status,
                retryable,
            } => (provider.clone(), message.clone(), *status, *retryable),
            other => (
                format!("unexpected {}", other.class().as_str()),
                other.to_string(),
                None,
                true,
            ),
        }
    }

    #[test]
    fn provider_http_errors_name_the_provider_and_collapse_html_challenges() {
        let unauthorized = http_error(
            "kenari",
            false,
            401,
            "missing authorization",
            &Redactor::new(),
        );
        let (provider, message, status, retryable) = provider_parts(&unauthorized);
        assert_eq!(provider, "kenari");
        assert_eq!(status, Some(401));
        assert!(!retryable);
        assert!(
            message.contains("no API key is configured"),
            "a missing credential must be named: {message}"
        );
        assert!(message.contains("missing authorization"), "{message}");
        assert!(unauthorized.to_string().contains("provider `kenari`"));

        let html = http_error(
            "nous-portal",
            true,
            403,
            "<!DOCTYPE html><html><head><title>Just a moment...</title></head><body>Cloudflare</body></html>",
            &Redactor::new(),
        );
        let (_, message, status, _) = provider_parts(&html);
        assert_eq!(status, Some(403));
        assert!(message.contains("Cloudflare challenge"), "{message}");
        assert!(
            !message.contains("<html"),
            "markup must not leak: {message}"
        );

        let limited = http_error(
            "kilo",
            true,
            400,
            "At most 64 tools are supported per request",
            &Redactor::new(),
        );
        let (_, message, _, _) = provider_parts(&limited);
        assert!(message.contains("HTTP 400"), "{message}");
        assert!(message.contains("64 tools"), "{message}");

        let rate_limited = http_error("openrouter", true, 429, "", &Redactor::new());
        assert!(matches!(
            rate_limited,
            phoenix_core::PhoenixError::RateLimited { .. }
        ));
    }

    /// An upstream body can echo the key that was sent; the provider message
    /// is persisted as `run.error` and served by the run APIs, so the key
    /// must be masked while the status and the useful text stay.
    #[test]
    fn an_upstream_body_that_echoes_the_api_key_is_redacted() {
        let redactor = Redactor::new().with_secrets(&["sk-test-123"]);
        let error = http_error(
            "openrouter",
            true,
            401,
            r#"{"error":{"message":"Incorrect API key provided: sk-test-123"}}"#,
            &redactor,
        );
        let (_, message, status, _) = provider_parts(&error);
        assert_eq!(status, Some(401));
        assert!(!message.contains("sk-test-123"), "{message}");
        assert!(message.contains("[REDACTED]"), "{message}");
        assert!(message.contains("Incorrect API key provided"), "{message}");
    }

    #[test]
    fn provider_detail_is_bounded() {
        let redactor = Redactor::new();
        let long = "x".repeat(2_000);
        assert_eq!(provider_detail(&long, &redactor).chars().count(), 500);
        assert_eq!(
            provider_detail("invalid_api_key", &redactor),
            "invalid_api_key"
        );
    }

    #[test]
    fn the_connect_timeout_is_capped_by_the_request_timeout() {
        let long_budget = Duration::from_secs(120);
        assert_eq!(
            bounded_connect_timeout(long_budget),
            Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS),
            "a blackholed connect must not consume the whole model budget"
        );
        let short_budget = Duration::from_millis(1_500);
        assert_eq!(bounded_connect_timeout(short_budget), short_budget);
        assert_eq!(
            bounded_connect_timeout(Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS)),
            Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS)
        );
    }

    // ---------- F16a: adapter capability declaration ----------

    fn an_adapter(kind: ProviderKind, wire_api: phoenix_config::WireApi) -> ProviderAdapter {
        ProviderAdapter::new(AdapterConfig::from_parts(
            "native",
            kind,
            wire_api,
            "http://127.0.0.1:9",
            SecretType::new(""),
            1_000,
            0,
            HashMap::new(),
        ))
        .expect("the adapter builds without a network")
    }

    #[test]
    fn every_native_transport_declares_what_it_implements() {
        for kind in [
            ProviderKind::OpenAiCompatible,
            ProviderKind::Anthropic,
            ProviderKind::Gemini,
            ProviderKind::Ollama,
        ] {
            for wire_api in [
                phoenix_config::WireApi::ChatCompletions,
                phoenix_config::WireApi::Responses,
            ] {
                let adapter = an_adapter(kind, wire_api);
                assert_eq!(adapter.capabilities(), adapter_capabilities(kind, wire_api));
                assert_eq!(
                    adapter.capabilities().text_input,
                    CapabilityState::Supported
                );
                assert_eq!(
                    adapter.capabilities().text_output,
                    CapabilityState::Supported
                );
                assert_eq!(
                    adapter.capabilities().tool_calling,
                    CapabilityState::Supported
                );
            }
        }
    }

    #[test]
    fn gemini_is_the_only_native_stream_without_a_streaming_path() {
        for wire_api in [
            phoenix_config::WireApi::ChatCompletions,
            phoenix_config::WireApi::Responses,
        ] {
            assert_eq!(
                adapter_capabilities(ProviderKind::Gemini, wire_api).streaming,
                CapabilityState::Unsupported,
                "the native Gemini adapter has no streaming path"
            );
            for kind in [
                ProviderKind::OpenAiCompatible,
                ProviderKind::Anthropic,
                ProviderKind::Ollama,
            ] {
                assert_eq!(
                    adapter_capabilities(kind, wire_api).streaming,
                    CapabilityState::Supported,
                    "{kind:?}"
                );
            }
        }
    }

    #[tokio::test]
    async fn the_gemini_streaming_refusal_matches_its_declaration() {
        let adapter = an_adapter(
            ProviderKind::Gemini,
            phoenix_config::WireApi::ChatCompletions,
        );
        let request = ChatRequest::new("gemini-2.0-flash", vec![Message::user("hello")]);
        let error = adapter
            .stream(request)
            .await
            .err()
            .expect("gemini has no streaming path");
        assert!(matches!(
            &error,
            phoenix_core::PhoenixError::Provider { .. }
        ));
        assert!(error.to_string().contains("streaming"), "{error}");
    }

    // ---------- F16a: image input truth ----------

    fn image_message() -> Message {
        let mut message = Message::user("describe");
        message.parts.push(phoenix_core::ContentPart::Image {
            media_type: "image/png".into(),
            url: Some("https://example.com/a.png".into()),
            data_base64: None,
        });
        message
    }

    #[test]
    fn transports_that_discard_images_do_not_advertise_image_input() {
        let cases = [
            (
                ProviderKind::Anthropic,
                phoenix_config::WireApi::ChatCompletions,
                CapabilityState::Unsupported,
            ),
            (
                ProviderKind::Anthropic,
                phoenix_config::WireApi::Responses,
                CapabilityState::Unsupported,
            ),
            (
                ProviderKind::OpenAiCompatible,
                phoenix_config::WireApi::Responses,
                CapabilityState::Unsupported,
            ),
            (
                ProviderKind::OpenAiCompatible,
                phoenix_config::WireApi::ChatCompletions,
                CapabilityState::NotVerified,
            ),
            (
                ProviderKind::Gemini,
                phoenix_config::WireApi::ChatCompletions,
                CapabilityState::NotVerified,
            ),
            (
                ProviderKind::Ollama,
                phoenix_config::WireApi::ChatCompletions,
                CapabilityState::NotVerified,
            ),
        ];
        for (kind, wire_api, expected) in cases {
            assert_eq!(
                adapter_capabilities(kind, wire_api).image_input,
                expected,
                "{kind:?}/{wire_api:?}"
            );
        }
    }

    #[test]
    fn the_anthropic_encoder_drops_image_parts() {
        let (system, converted) = to_anthropic_messages(&[image_message()]);
        assert_eq!(system, None);
        assert_eq!(converted[0]["content"], json!("describe"));
    }

    #[test]
    fn the_responses_encoder_flattens_messages_to_text() {
        let adapter = an_adapter(
            ProviderKind::OpenAiCompatible,
            phoenix_config::WireApi::Responses,
        );
        let request = ChatRequest::new("gpt-4o", vec![image_message()]);
        let body = adapter
            .to_responses_request(&request, false)
            .expect("the request builds");
        let content = body["input"][0]["content"]
            .as_array()
            .expect("the input content is an array");
        assert_eq!(content.len(), 1);
        assert_eq!(content[0]["type"], json!("input_text"));
        assert_eq!(content[0]["text"], json!("describe"));
    }

    #[test]
    fn the_chat_completions_encoder_keeps_image_parts() {
        let adapter = an_adapter(
            ProviderKind::OpenAiCompatible,
            phoenix_config::WireApi::ChatCompletions,
        );
        let request = ChatRequest::new("gpt-4o", vec![image_message()]);
        let body = adapter
            .to_openai_request(&request, false)
            .expect("the request builds");
        let content = body["messages"][0]["content"]
            .as_array()
            .expect("the image-carrying message keeps its parts");
        assert!(content
            .iter()
            .any(|part| part["type"] == json!("image_url")));
        assert!(content
            .iter()
            .any(|part| part["image_url"]["url"] == json!("https://example.com/a.png")));
    }

    /// `reqwest::Error` cannot be built in a unit test, so the call sites are
    /// pinned by source: every `.send()` error mapping must keep the cause
    /// chain instead of falling back to the top-level message.
    #[test]
    fn every_send_error_mapping_carries_the_transport_detail() {
        let production = include_str!("adapters.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("the production module precedes the tests");
        let mut rest = production;
        let mut pinned = 0;
        while let Some(index) = rest.find(".send()") {
            rest = &rest[index..];
            let mapping_start = rest
                .find(".map_err(")
                .expect("every .send() maps its error");
            let mapping_len = rest[mapping_start..]
                .find("})?")
                .expect("every .send() mapping is a closure followed by `?`");
            let mapping = &rest[mapping_start..mapping_start + mapping_len];
            assert!(
                !mapping.contains(".send()"),
                "the pin skipped a .send() without an error mapping: {mapping}"
            );
            assert!(
                mapping.contains("transport_detail"),
                "a .send() error mapping drops the cause chain: {mapping}"
            );
            pinned += 1;
            rest = &rest[mapping_start + mapping_len..];
        }
        assert!(pinned > 0, "the pin found no .send() call sites");
    }

    // ---------- streaming is bounded by silence, not total time ----------

    /// A chunked HTTP server that answers with one valid OpenAI-style SSE data
    /// frame every `gap_ms`, then `[DONE]`.
    async fn spawn_chunked_sse_server(gap_ms: u64, chunks: usize) -> std::net::SocketAddr {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("the test server binds");
        let addr = listener
            .local_addr()
            .expect("the test server has an address");
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buffer = [0u8; 8192];
                    let _ = socket.read(&mut buffer).await;
                    if socket
                        .write_all(
                            b"HTTP/1.1 200 OK\r\n\
                              content-type: text/event-stream\r\n\
                              transfer-encoding: chunked\r\n\r\n",
                        )
                        .await
                        .is_err()
                    {
                        return;
                    }
                    for index in 0..chunks {
                        if index > 0 {
                            tokio::time::sleep(Duration::from_millis(gap_ms)).await;
                        }
                        let data = format!(
                            "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{index}\"}}}}]}}\n\n"
                        );
                        let frame = format!("{:x}\r\n{data}\r\n", data.len());
                        if socket.write_all(frame.as_bytes()).await.is_err() {
                            return;
                        }
                    }
                    let _ = socket.write_all(b"0\r\n\r\n").await;
                });
            }
        });
        addr
    }

    fn chunked_adapter(addr: std::net::SocketAddr, timeout_ms: u64) -> ProviderAdapter {
        ProviderAdapter::new(AdapterConfig::from_parts(
            "chunked",
            ProviderKind::OpenAiCompatible,
            phoenix_config::WireApi::ChatCompletions,
            format!("http://{addr}"),
            SecretType::new(""),
            timeout_ms,
            0,
            HashMap::new(),
        ))
        .expect("the adapter builds")
    }

    #[tokio::test]
    async fn an_active_stream_survives_beyond_the_total_timeout() {
        // 12 chunks x 50 ms outlast the 400 ms budget. A total timeout would
        // cut the response; the idle read timeout must not.
        let addr = spawn_chunked_sse_server(50, 12).await;
        let adapter = chunked_adapter(addr, 400);
        let request = ChatRequest::new("m1", vec![Message::user("hello")]);
        let mut stream = adapter.stream(request).await.expect("the stream opens");
        let mut text = String::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.expect("a producing stream must not time out");
            text.push_str(&chunk.delta_text);
        }
        assert_eq!(text, "01234567891011");
    }

    #[tokio::test]
    async fn a_stalled_stream_still_times_out() {
        let addr = spawn_chunked_sse_server(5_000, 2).await;
        let adapter = chunked_adapter(addr, 400);
        let request = ChatRequest::new("m1", vec![Message::user("hello")]);
        let mut stream = adapter.stream(request).await.expect("the stream opens");
        let first = stream.next().await.expect("the first chunk arrives");
        assert!(first.is_ok(), "{first:?}");
        let stalled = stream
            .next()
            .await
            .expect("the stalled stream yields one error item");
        assert!(
            stalled.is_err(),
            "a silent stream must be bounded by the idle timeout"
        );
    }

    #[tokio::test]
    async fn a_buffered_request_keeps_its_total_deadline() {
        // The same slow server outlasts the budget; a buffered call has no
        // incremental consumer and must still be cut at the total deadline.
        let addr = spawn_chunked_sse_server(50, 12).await;
        let adapter = chunked_adapter(addr, 400);
        let request = ChatRequest::new("m1", vec![Message::user("hello")]);
        let error = adapter
            .complete(&request)
            .await
            .expect_err("a buffered call must respect the total deadline");
        assert!(
            error.to_string().to_lowercase().contains("timed out")
                || error.to_string().to_lowercase().contains("timeout"),
            "expected a timeout, got: {error}"
        );
    }
}
