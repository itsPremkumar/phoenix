//! Provider adapters.
//!
//! Each adapter translates Phoenix's normalized [`ChatRequest`]/[`ChatResponse`] to and from a
//! concrete provider wire format. The agent loop only ever sees the normalized types, so adding
//! a new provider family never touches the orchestration code.
//!
//! Streaming is real end-to-end for OpenAI-compatible, Anthropic and Ollama. Gemini supports
//! non-streaming completion, embeddings and model listing; its streaming returns an explicit
//! (non-fabricated) error so callers fall back to completion rather than getting fake chunks.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use uuid::Uuid;

use async_stream::stream;
use async_trait::async_trait;
use futures_util::StreamExt;
use phoenix_core::{
    FinishReason, Message, ProviderKind, Result as PResult, Role, ToolCall, ToolSpec, Usage,
};
use phoenix_security::Secret as SecretType;
use serde_json::{json, Value};

use crate::provider::ChatProvider;
use crate::types::{
    ChatChunk, ChatRequest, ChatResponse, ChatStream, ResponseFormat, ToolChoice, UpstreamModel,
};

/// Configuration needed to construct an adapter.
#[derive(Debug, Clone)]
pub struct AdapterConfig {
    pub id: String,
    pub kind: ProviderKind,
    /// Wire API shape (chat_completions vs responses). Only used for OpenAiCompatible.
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
    /// Build from a resolved provider configuration (api_key already resolved).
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

struct AdapterInner {
    id: String,
    kind: ProviderKind,
    wire_api: phoenix_config::WireApi,
    base_url: String,
    api_key: SecretType,
    client: reqwest::Client,
    headers: HashMap<String, String>,
    /// The debug capture sink, when one is attached.
    capture: Option<Arc<CaptureSlot>>,
}

/// The capture sink and the redactor it applies.
struct CaptureSlot {
    sink: Arc<dyn crate::capture::CaptureSink>,
    redactor: std::sync::Mutex<phoenix_security::redact::Redactor>,
}

/// A concrete provider adapter implementing [`ChatProvider`].
#[derive(Clone)]
pub struct ProviderAdapter {
    inner: Arc<AdapterInner>,
}

impl ProviderAdapter {
    pub fn new(cfg: AdapterConfig) -> PResult<Self> {
        Self::build(cfg, None)
    }

    /// Construct an adapter whose hostname is pinned to addresses already checked by
    /// Phoenix's egress policy. Redirects are disabled for this request-scoped client so
    /// the upstream cannot redirect traffic outside the validated destination.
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
        let mut builder =
            reqwest::Client::builder().timeout(Duration::from_millis(cfg.timeout_ms.max(1)));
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
                headers: cfg.headers,
                capture: None,
            }),
        })
    }

    /// Attach a debug capture sink.
    ///
    /// The capture is redacted before it is written, and the capture never changes the
    /// request: a capture that breaks the call it captured is worse than no capture.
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
            headers: self.inner.headers.clone(),
            capture: Some(Arc::new(CaptureSlot {
                sink,
                redactor: std::sync::Mutex::new(redactor),
            })),
        });
        self
    }

    /// Send one request and record the exchange.
    ///
    /// The request and the response are read once, so the capture sees exactly what the
    /// provider saw. The capture is written after the response is read, which means a
    /// capture always has the status.
    async fn exchange(&self, path: &str, body: &Value) -> PResult<Value> {
        let started = std::time::Instant::now();
        let response = self
            .request_builder(path)
            .json(body)
            .send()
            .await
            .map_err(|error| {
                self.record_capture(
                    "provider-transport-completion",
                    path,
                    body,
                    None,
                    None,
                    started,
                    Some(error.to_string()),
                );
                phoenix_core::PhoenixError::provider(self.inner.id.clone(), error.to_string())
            })?;
        let status = response.status();
        let text = response.text().await.map_err(|error| {
            let detail = transport_detail(&error);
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
            return Err(http_error(&self.inner.id, status.as_u16(), &text));
        }
        serde_json::from_str(&text).map_err(|error| {
            phoenix_core::PhoenixError::provider(self.inner.id.clone(), error.to_string())
        })
    }

    /// Record one exchange in the capture sink, if there is one.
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
        let event = crate::capture::build_event(
            &self.inner.id,
            seam,
            "POST",
            &self.endpoint(path),
            &headers,
            Some(body),
            status,
            response_body,
            started.elapsed().as_millis() as u64,
            error,
            &redactor,
        );
        drop(redactor);
        slot.sink.record(&event);
    }

    fn endpoint(&self, path: &str) -> String {
        let mut base = self.inner.base_url.trim_end_matches('/');
        // A base URL that already names the API version is a common way to write it
        // down, and the version must not be added twice: `/v1` plus `/v1/chat/completions`
        // is a URL the provider does not know.
        if path.starts_with("/v1/") && base.ends_with("/v1") {
            base = base.trim_end_matches("/v1");
        }
        match self.inner.kind {
            ProviderKind::Gemini
                if !self.inner.api_key.is_empty()
                    && !self
                        .inner
                        .headers
                        .keys()
                        .any(|name| name.eq_ignore_ascii_case("x-goog-api-key")) =>
            {
                format!("{}{}?key={}", base, path, self.inner.api_key.expose())
            }
            _ => format!("{}{}", base, path),
        }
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
            ProviderKind::Gemini => { /* key is in the URL */ }
        }
        for (k, v) in &self.inner.headers {
            rb = rb.header(k, v);
        }
        rb
    }

    fn get_builder(&self, path: &str) -> reqwest::RequestBuilder {
        let url = self.endpoint(path);
        let mut rb = self.inner.client.request(reqwest::Method::GET, &url);
        for (k, v) in &self.inner.headers {
            rb = rb.header(k, v);
        }
        rb
    }

    /// Normalize the request's tool schemas for this provider.
    ///
    /// A tool's schema arrives from an MCP server or a plugin and is written against the
    /// whole JSON Schema specification. A provider accepts a narrower subset, and the
    /// rejection is usually a terse "invalid schema" that names nothing. Normalizing here
    /// turns that into a request that works, and the report says what was lost.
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

    async fn complete(&self, req: &ChatRequest) -> PResult<ChatResponse> {
        let normalized = self.with_normalized_tools(req);
        let req = &normalized;
        match self.inner.kind {
            ProviderKind::OpenAiCompatible => {
                if self.inner.wire_api == phoenix_config::WireApi::Responses {
                    let body = self.to_responses_request(req, false)?;
                    let value = self.exchange(self.completion_path(), &body).await?;
                    return self.from_responses_response(value);
                }
                let body = self.to_openai_request(req, false)?;
                let value = self.exchange(self.completion_path(), &body).await?;
                self.from_openai_response(value)
            }
            ProviderKind::Anthropic => {
                let (system, messages) = to_anthropic_messages(&req.messages);
                let body = self.to_anthropic_request(req, &system, &messages, false)?;
                let value = self.exchange(self.completion_path(), &body).await?;
                self.from_anthropic_response(value)
            }
            ProviderKind::Gemini => {
                let body = self.to_gemini_request(req)?;
                // model name is embedded in the request body; endpoint uses a fixed path.
                let path = format!("/v1beta/models/{}:generateContent", req.model);
                let value = self.exchange(&path, &body).await?;
                self.from_gemini_response(value)
            }
            ProviderKind::Ollama => {
                let body = self.to_ollama_request(req)?;
                let value = self.exchange(self.completion_path(), &body).await?;
                self.from_ollama_response(value)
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
                let resp = self.get_builder("/models").send().await.map_err(|e| {
                    phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
                })?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(map_http_error(&self.inner.id, resp).await);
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
                    phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
                })?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(map_http_error(&self.inner.id, resp).await);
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
                        phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
                    })?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(map_http_error(&self.inner.id, resp).await);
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
                        phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
                    })?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(map_http_error(&self.inner.id, resp).await);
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
                        phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
                    })?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(map_http_error(&self.inner.id, resp).await);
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
                        phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
                    })?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(map_http_error(&self.inner.id, resp).await);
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
                                e.to_string(),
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
                                e.to_string(),
                            )
                        })?
                };
                let status = response.status();
                if !status.is_success() {
                    return Err(map_http_error(&self.inner.id, response).await);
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

// ---------------------------------------------------------------------------
// Request translation
// ---------------------------------------------------------------------------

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

    /// Build a Responses-API request body from the normalized chat request.
    ///
    /// The Responses API takes `input` items instead of `messages`; system content becomes an
    /// `instructions` string and tool definitions keep the flat function shape.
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
                    // Gemini expects functionResponse inside a user turn.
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
        // Ollama's own chat API takes a tool call's arguments as an object, where the
        // OpenAI-compatible shape takes them as a JSON string. The message serializer
        // speaks the OpenAI shape, so the arguments are unwrapped here: without it the
        // second turn of a tool call is rejected by Ollama's parser and the run ends
        // with "Value looks like object, but can't find closing '}' symbol".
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

// ---------------------------------------------------------------------------
// Response translation
// ---------------------------------------------------------------------------

impl ProviderAdapter {
    fn from_openai_response(&self, v: Value) -> PResult<ChatResponse> {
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

    /// Parse a non-streaming Responses API payload.
    ///
    /// `output` holds typed items: `message` (with `content` parts) and `function_call`.
    fn from_responses_response(&self, v: Value) -> PResult<ChatResponse> {
        if v["status"] == "failed" || !v["error"].is_null() {
            return Err(phoenix_core::PhoenixError::provider(
                self.inner.id.clone(),
                v["error"]["message"]
                    .as_str()
                    .unwrap_or("Responses generation failed"),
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

    fn from_anthropic_response(&self, v: Value) -> PResult<ChatResponse> {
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

    fn from_gemini_response(&self, v: Value) -> PResult<ChatResponse> {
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

    fn from_ollama_response(&self, v: Value) -> PResult<ChatResponse> {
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
            usage: Usage {
                input_tokens: v["prompt_eval_count"].as_u64().unwrap_or(0),
                output_tokens: v["eval_count"].as_u64().unwrap_or(0),
                ..Default::default()
            },
            model: self.inner.id.clone(),
            latency_ms: 0,
            raw_finish: fr.1,
        })
    }
}

// ---------------------------------------------------------------------------
// Streaming
// ---------------------------------------------------------------------------

impl ProviderAdapter {
    /// Responses has typed events and a flat function-call schema, not chat choices/deltas.
    async fn stream_responses(&self, req: ChatRequest) -> PResult<ChatStream> {
        let body = self.to_responses_request(&req, true)?;
        let started = std::time::Instant::now();
        let resp = self
            .request_builder(self.completion_path())
            .json(&body)
            .send()
            .await
            .map_err(|error| {
                phoenix_core::PhoenixError::provider(self.inner.id.clone(), error.to_string())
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
            return Err(map_http_error(&self.inner.id, resp).await);
        }
        let provider = self.inner.id.clone();
        let events = sse_data_lines(resp, &provider);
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
                        if !calls.contains_key(&index) {
                            chunk.tool_call_id = item["call_id"].as_str().map(str::to_owned);
                            chunk.tool_call_name = item["name"].as_str().map(str::to_owned);
                            calls.insert(index, false);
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
                            usage: Some(parse_responses_usage(&response["usage"])),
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
                            message,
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
                self.record_capture(
                    "provider-transport-stream",
                    self.completion_path(),
                    &body,
                    None,
                    None,
                    started,
                    Some(e.to_string()),
                );
                phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
            })?;
        let status = resp.status();
        // A streamed response is not recorded: the events arrive over time and a capture
        // would be a partial transcript. The request and the status are.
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
            return Err(map_http_error(&self.inner.id, resp).await);
        }
        let provider = self.inner.id.clone();
        let s = sse_data_lines(resp, &provider);
        let st = stream! {
            let mut buf = Box::pin(s);
            while let Some(item) = buf.next().await {
                let data = match item {
                    Ok(d) => d,
                    Err(e) => { yield Err(e); return; }
                };
                let v: Value = match serde_json::from_str(&data) {
                    Ok(v) => v,
                    Err(_) => continue, // ignore keepalive/parse noise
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
                    let u = parse_openai_usage(&Value::Object(usage.clone()));
                    if u.input_tokens > 0 || u.output_tokens > 0 {
                        let mut chunk = ChatChunk::default();
                        chunk.usage = Some(u);
                        yield Ok(chunk);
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
                self.record_capture(
                    "provider-transport-stream",
                    self.completion_path(),
                    &body,
                    None,
                    None,
                    started,
                    Some(e.to_string()),
                );
                phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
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
            return Err(map_http_error(&self.inner.id, resp).await);
        }
        let provider = self.inner.id.clone();
        let s = sse_event_lines(resp, &provider);
        let st = stream! {
            // Accumulate partial JSON tool-call arguments across input_json_delta events.
            let mut buf = Box::pin(s);
            let mut partial_args: std::collections::HashMap<usize, String> = std::collections::HashMap::new();
            let mut usage = Usage::default();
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
                        usage = parse_anthropic_usage(&v["message"]["usage"]);
                        yield Ok(ChatChunk { usage: Some(usage), ..Default::default() });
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
                        // Announce a new tool_use block by name.
                        if v["content_block"]["type"].as_str() == Some("tool_use") {
                            let mut chunk = ChatChunk::default();
                            chunk.tool_call_index = v["index"].as_u64().map(|i| i as usize);
                            chunk.tool_call_id = v["content_block"]["id"].as_str().map(|s| s.to_string());
                            chunk.tool_call_name = v["content_block"]["name"].as_str().map(|s| s.to_string());
                            yield Ok(chunk);
                        }
                    }
                    "message_delta" => {
                        if let Some(output_tokens) = v["usage"]["output_tokens"].as_u64() { usage.output_tokens = output_tokens; }
                        yield Ok(ChatChunk { usage: Some(usage), ..Default::default() });
                        if let Some(fr) = v["delta"]["stop_reason"].as_str() {
                            let m = match fr {
                                "tool_use" => (FinishReason::ToolCalls, Some("tool_use".to_string())),
                                "max_tokens" => (FinishReason::Length, Some("max_tokens".to_string())),
                                _ => (FinishReason::Stop, Some(fr.to_string())),
                            };
                            let mut chunk = ChatChunk::default();
                            chunk.finish_reason = Some(m.0);
                            chunk.raw_finish = m.1;
                            yield Ok(chunk);
                        }
                    }
                    "error" => {
                        yield Err(phoenix_core::PhoenixError::provider(provider.clone(), v["error"]["message"].as_str().unwrap_or("Anthropic streaming failed"))); return;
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
                self.record_capture(
                    "provider-transport-stream",
                    self.completion_path(),
                    &body,
                    None,
                    None,
                    started,
                    Some(e.to_string()),
                );
                phoenix_core::PhoenixError::provider(self.inner.id.clone(), e.to_string())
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
            return Err(map_http_error(&self.inner.id, resp).await);
        }
        let provider = self.inner.id.clone();
        let s = ndjson_lines(resp, &provider);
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
                    chunk.usage = Some(Usage { input_tokens:v["prompt_eval_count"].as_u64().unwrap_or(0),output_tokens:v["eval_count"].as_u64().unwrap_or(0),..Default::default() });
                }
                if !v["error"].is_null() {
                    yield Err(phoenix_core::PhoenixError::provider(provider.clone(),v["error"].as_str().unwrap_or("Ollama failed")));return;
                }
                if !chunk.delta_text.is_empty() || chunk.finish_reason.is_some() || chunk.usage.is_some() {
                    yield Ok(chunk);
                }
            }
        };
        Ok(Box::pin(st))
    }
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

async fn map_http_error(provider: &str, resp: reqwest::Response) -> phoenix_core::PhoenixError {
    let status = resp.status().as_u16();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    let text = resp.text().await.unwrap_or_default();
    let mut error = http_error(provider, status, &text);
    if let phoenix_core::PhoenixError::RateLimited { retry_after_ms, .. } = &mut error {
        if let Some(seconds) = retry_after {
            *retry_after_ms = seconds.saturating_mul(1000);
        }
    }
    error
}

/// Build the provider error for a failed response.
fn http_error(provider: &str, status: u16, text: &str) -> phoenix_core::PhoenixError {
    let retryable = status == 408 || status == 409 || status == 429 || status >= 500;
    if status == 429 {
        phoenix_core::PhoenixError::RateLimited {
            provider: provider.to_string(),
            retry_after_ms: 1000,
        }
    } else {
        phoenix_core::PhoenixError::Provider {
            provider: provider.to_string(),
            message: text.chars().take(500).collect(),
            status: Some(status),
            retryable,
        }
    }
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

fn parse_openai_usage(v: &Value) -> Usage {
    Usage {
        input_tokens: v["prompt_tokens"].as_u64().unwrap_or(0),
        output_tokens: v["completion_tokens"].as_u64().unwrap_or(0),
        cached_input_tokens: v["prompt_tokens_details"]["cached_tokens"].as_u64(),
        reasoning_tokens: v["completion_tokens_details"]["reasoning_tokens"].as_u64(),
        ..Default::default()
    }
}

fn parse_responses_usage(v: &Value) -> Usage {
    Usage {
        input_tokens: v["input_tokens"].as_u64().unwrap_or(0),
        output_tokens: v["output_tokens"].as_u64().unwrap_or(0),
        cached_input_tokens: v["input_tokens_details"]["cached_tokens"].as_u64(),
        reasoning_tokens: v["output_tokens_details"]["reasoning_tokens"].as_u64(),
        ..Default::default()
    }
}

fn parse_anthropic_usage(v: &Value) -> Usage {
    Usage {
        input_tokens: v["input_tokens"].as_u64().unwrap_or(0),
        output_tokens: v["output_tokens"].as_u64().unwrap_or(0),
        ..Default::default()
    }
}

fn parse_gemini_usage(v: &Value) -> Usage {
    Usage {
        input_tokens: v["promptTokenCount"].as_u64().unwrap_or(0),
        output_tokens: v["candidatesTokenCount"].as_u64().unwrap_or(0),
        ..Default::default()
    }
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

/// Convert Phoenix message roles into Anthropic's shape, extracting a system prompt and
/// grouping consecutive tool results into a single user turn.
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
                // Merge into a preceding tool_result user turn when possible.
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

/// The full cause chain of a transport error, as one line.
///
/// reqwest's own top-level message ("error decoding response body") does not say
/// why; the useful diagnosis sits in the source chain (an incomplete message, a
/// closed connection, a timeout). An operator reading a failed run sees one error
/// line, so the chain is flattened into it.
fn transport_detail(error: &reqwest::Error) -> String {
    let mut text = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        text.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    text
}

/// Stream SSE `data:` payloads from an HTTP byte stream.
fn sse_data_lines(
    resp: reqwest::Response,
    provider: &str,
) -> impl futures_util::Stream<Item = PResult<String>> + Send {
    let provider = provider.to_string();
    let mut buf = String::new();
    let mut bytes = Box::pin(resp.bytes_stream());
    stream! {
        while let Some(chunk) = bytes.next().await {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => { yield Err(phoenix_core::PhoenixError::provider(provider.clone(), transport_detail(&e))); return; }
            };
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(nl) = buf.find('\n') {
                let line: String = buf.drain(..=nl).collect();
                let line = line.trim_end_matches(['\r', '\n']).to_string();
                if line.starts_with("data:") {
                    let data = line["data:".len()..].trim_start().to_string();
                    if data == "[DONE]" {
                        return;
                    }
                    yield Ok(data);
                }
            }
        }
    }
}

/// Stream Anthropic SSE `event:`/`data:` pairs.
fn sse_event_lines(
    resp: reqwest::Response,
    provider: &str,
) -> impl futures_util::Stream<Item = PResult<(String, String)>> + Send {
    let provider = provider.to_string();
    let mut buf = String::new();
    let mut bytes = Box::pin(resp.bytes_stream());
    stream! {
        let mut pending_event = String::new();
        while let Some(chunk) = bytes.next().await {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => { yield Err(phoenix_core::PhoenixError::provider(provider.clone(), transport_detail(&e))); return; }
            };
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(nl) = buf.find('\n') {
                let line: String = buf.drain(..=nl).collect();
                let line = line.trim_end_matches(['\r', '\n']).to_string();
                if line.starts_with("event:") {
                    pending_event = line["event:".len()..].trim_start().to_string();
                } else if line.starts_with("data:") {
                    let data = line["data:".len()..].trim_start().to_string();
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

/// Stream newline-delimited JSON (Ollama) payloads.
fn ndjson_lines(
    resp: reqwest::Response,
    provider: &str,
) -> impl futures_util::Stream<Item = PResult<String>> + Send {
    let provider = provider.to_string();
    let mut buf = String::new();
    let mut bytes = Box::pin(resp.bytes_stream());
    stream! {
        while let Some(chunk) = bytes.next().await {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => { yield Err(phoenix_core::PhoenixError::provider(provider.clone(), transport_detail(&e))); return; }
            };
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(nl) = buf.find('\n') {
                let line: String = buf.drain(..=nl).collect();
                let line = line.trim().to_string();
                if !line.is_empty() {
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

    /// Ollama takes a tool call's arguments as an object.
    ///
    /// The OpenAI-compatible shape takes them as a JSON string, and the message
    /// serializer speaks that shape. Without the unwrapping, Ollama's parser rejects
    /// the second turn of a tool call and the run ends there.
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

    /// A message without tool calls is left exactly as it was.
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

    /// A base URL that already names the API version is not doubled.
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

    /// A base URL without the version still gets it.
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
}
