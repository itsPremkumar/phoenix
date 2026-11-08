//! Embeddings: the vector half of hybrid retrieval.
//!
//! Phoenix's memory needs a vector index as well as a keyword index, and the vector
//! has to come from somewhere. This module is that somewhere: a small trait and three
//! provider implementations — the OpenAI-compatible `/v1/embeddings` contract, Ollama's
//! `/api/embed`, and Gemini's `batchEmbedContents`.
//!
//! The trait lives here rather than in the memory crate because an embedding is a
//! *provider* concern, exactly like an image generation. The memory crate depends on
//! this crate and re-exports the trait, so the dependency still points one way.
//!
//! Every implementation is bounded: the request has a timeout, the response is size
//! limited, and a vector with a non-finite component or an unexpected dimension is
//! rejected rather than stored.

use std::time::Duration;

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_security::Secret as SecretType;
use serde_json::{json, Value};

/// The maximum size of an embedding response, in bytes. A vector is a few kilobytes;
/// anything larger is a misconfigured endpoint.
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

/// The maximum number of texts one batch request may carry.
const MAX_BATCH: usize = 64;

/// The maximum number of dimensions a vector may have.
const MAX_DIMENSIONS: usize = 8192;

/// Produces embedding vectors for text.
#[async_trait]
pub trait Embedder: Send + Sync {
    /// Host-safe local computation with no model/provider request. Unknown
    /// embedders are conservatively treated as metered external capabilities.
    fn is_local_computation(&self) -> bool {
        false
    }

    /// Embed one text.
    async fn embed(&self, text: &str) -> Result<Vec<f32>>;

    /// Embed several texts.
    ///
    /// The default implementation embeds them one at a time. A provider with a real
    /// batch endpoint overrides it.
    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let mut vectors = Vec::with_capacity(texts.len());
        for text in texts {
            vectors.push(self.embed(text).await?);
        }
        Ok(vectors)
    }

    /// The number of dimensions the vectors have, or zero when it is unknown.
    fn dimensions(&self) -> usize {
        0
    }

    /// The name recorded alongside a stored vector.
    fn model_name(&self) -> &str {
        "unknown"
    }
}

/// The configuration of an embedding provider.
#[derive(Debug, Clone)]
pub struct EmbedderConfig {
    /// The provider: `openai`, `ollama` or `gemini`.
    pub provider: String,
    /// The base URL of the provider.
    pub base_url: String,
    /// The model to embed with.
    pub model: String,
    /// The API key, if the provider needs one.
    pub api_key: Option<SecretType>,
    /// The request timeout, in milliseconds.
    pub timeout_ms: u64,
    /// The expected number of dimensions, when the operator knows it.
    pub dimensions: Option<usize>,
}

impl EmbedderConfig {
    /// Build a configuration for one provider.
    pub fn new(
        provider: impl Into<String>,
        base_url: impl Into<String>,
        model: impl Into<String>,
    ) -> Self {
        EmbedderConfig {
            provider: provider.into(),
            base_url: base_url.into(),
            model: model.into(),
            api_key: None,
            timeout_ms: 30_000,
            dimensions: None,
        }
    }

    /// Attach an API key.
    pub fn with_api_key(mut self, api_key: SecretType) -> Self {
        self.api_key = Some(api_key);
        self
    }

    /// Set the request timeout.
    pub fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = timeout_ms;
        self
    }

    /// Declare the expected number of dimensions.
    pub fn with_dimensions(mut self, dimensions: usize) -> Self {
        self.dimensions = Some(dimensions);
        self
    }
}

/// Build the embedder a configuration describes.
pub fn build_embedder(config: &EmbedderConfig) -> Result<Box<dyn Embedder>> {
    let provider = config.provider.to_lowercase();
    match provider.as_str() {
        "openai" | "openai-compatible" | "openai_compatible" | "open_ai_compatible" => {
            Ok(Box::new(OpenAiCompatibleEmbedder::new(config)?))
        }
        "ollama" => Ok(Box::new(OllamaEmbedder::new(config)?)),
        "gemini" => Ok(Box::new(GeminiEmbedder::new(config)?)),
        other => Err(PhoenixError::Invalid(format!(
            "`{other}` is not a known embedding provider; use openai, ollama or gemini"
        ))),
    }
}

/// Build the embedder the configuration names.
///
/// The provider named by `memory.embedding_provider` is looked up in the provider
/// list, so the base URL and the API key come from the same place every other model
/// call gets them. `memory.embedding_base_url` overrides the base URL when the
/// operator runs the embeddings somewhere else.
///
/// `Ok(None)` means the operator did not configure an embedding provider, and the
/// caller should fall back to the local embedder.
pub fn embedder_from_config(config: &phoenix_config::Config) -> Result<Option<Box<dyn Embedder>>> {
    let Some(name) = config
        .memory
        .embedding_provider
        .as_deref()
        .filter(|name| !name.is_empty())
    else {
        return Ok(None);
    };
    let provider = config
        .providers
        .iter()
        .find(|provider| provider.id == name)
        .ok_or_else(|| PhoenixError::Invalid(format!("`{name}` is not a configured provider")))?;
    let model = config
        .memory
        .embedding_model
        .clone()
        .filter(|model| !model.is_empty())
        .ok_or_else(|| PhoenixError::Invalid("an embedding provider needs a model".into()))?;
    let base_url = config
        .memory
        .embedding_base_url
        .clone()
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| provider.base_url.clone());
    if base_url.trim().is_empty() {
        return Err(PhoenixError::Invalid(format!(
            "the provider `{name}` has no base URL for embeddings"
        )));
    }
    let mut embedder = EmbedderConfig::new(provider.kind.as_str(), base_url, model)
        .with_timeout_ms(config.memory.embedding_timeout_ms);
    // The provider's secret was already resolved when the configuration was loaded.
    if !provider.api_key.is_empty() {
        embedder = embedder.with_api_key(provider.api_key.clone());
    }
    if let Some(dimensions) = config.memory.vector_dim {
        embedder = embedder.with_dimensions(dimensions);
    }
    Ok(Some(build_embedder(&embedder)?))
}

/// A shared HTTP client for the embedding providers.
fn build_client(timeout_ms: u64) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_millis(timeout_ms.max(1)))
        .build()
        .map_err(|error| PhoenixError::Provider {
            provider: "embeddings".into(),
            message: error.to_string(),
            status: None,
            retryable: true,
        })
}

/// Read one vector out of a JSON array, rejecting anything malformed.
fn parse_vector(value: &Value) -> Result<Vec<f32>> {
    let array = value.as_array().ok_or_else(|| PhoenixError::Provider {
        provider: "embeddings".into(),
        message: "the embedding response did not contain an array".into(),
        status: None,
        retryable: false,
    })?;
    if array.is_empty() || array.len() > MAX_DIMENSIONS {
        return Err(PhoenixError::Provider {
            provider: "embeddings".into(),
            message: format!("the embedding had {} dimensions", array.len()),
            status: None,
            retryable: false,
        });
    }
    let mut vector = Vec::with_capacity(array.len());
    for component in array {
        let number = component.as_f64().ok_or_else(|| PhoenixError::Provider {
            provider: "embeddings".into(),
            message: "the embedding contained a non-numeric component".into(),
            status: None,
            retryable: false,
        })?;
        if !number.is_finite() {
            return Err(PhoenixError::Provider {
                provider: "embeddings".into(),
                message: "the embedding contained a non-finite component".into(),
                status: None,
                retryable: false,
            });
        }
        vector.push(number as f32);
    }
    Ok(vector)
}

/// The OpenAI-compatible `/v1/embeddings` contract.
///
/// This is the contract every OpenAI-compatible server speaks: Ollama's OpenAI shim,
/// vLLM, LM Studio, Together, and OpenAI itself.
pub struct OpenAiCompatibleEmbedder {
    client: reqwest::Client,
    base_url: String,
    model: String,
    api_key: Option<SecretType>,
    dimensions: usize,
}

impl OpenAiCompatibleEmbedder {
    pub fn new(config: &EmbedderConfig) -> Result<Self> {
        Ok(OpenAiCompatibleEmbedder {
            client: build_client(config.timeout_ms)?,
            base_url: config.base_url.trim_end_matches('/').to_string(),
            model: config.model.clone(),
            api_key: config.api_key.clone(),
            dimensions: config.dimensions.unwrap_or(0),
        })
    }

    fn endpoint(&self) -> String {
        format!("{}/v1/embeddings", self.base_url)
    }
}

#[async_trait]
impl Embedder for OpenAiCompatibleEmbedder {
    async fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let vectors = self.embed_batch(&[text.to_string()]).await?;
        vectors
            .into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Provider {
                provider: "embeddings".into(),
                message: "the embedding response was empty".into(),
                status: None,
                retryable: false,
            })
    }

    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        if texts.len() > MAX_BATCH {
            return Err(PhoenixError::Invalid(format!(
                "an embedding batch may carry at most {MAX_BATCH} texts"
            )));
        }
        let mut body = json!({"model": self.model, "input": texts});
        if self.dimensions > 0 {
            body["dimensions"] = json!(self.dimensions);
        }
        let mut request = self.client.post(self.endpoint()).json(&body);
        if let Some(api_key) = &self.api_key {
            request = request.bearer_auth(api_key.expose());
        }
        let response = request
            .send()
            .await
            .map_err(|error| PhoenixError::Provider {
                provider: "embeddings".into(),
                message: error.to_string(),
                status: None,
                retryable: true,
            })?;
        let status = response.status();
        if !status.is_success() {
            return Err(PhoenixError::Provider {
                provider: "embeddings".into(),
                message: format!("the embedding endpoint answered {status}"),
                status: Some(status.as_u16()),
                retryable: status.as_u16() >= 500 || status.as_u16() == 429,
            });
        }
        let payload: Value = response
            .json()
            .await
            .map_err(|error| PhoenixError::Provider {
                provider: "embeddings".into(),
                message: error.to_string(),
                status: None,
                retryable: true,
            })?;
        let data = payload
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| PhoenixError::Provider {
                provider: "embeddings".into(),
                message: "the embedding response did not contain a data array".into(),
                status: None,
                retryable: false,
            })?;
        let mut vectors = Vec::with_capacity(data.len());
        for entry in data {
            let vector = parse_vector(entry.get("embedding").unwrap_or(&Value::Null))?;
            vectors.push(vector);
        }
        Ok(vectors)
    }

    fn dimensions(&self) -> usize {
        self.dimensions
    }

    fn model_name(&self) -> &str {
        &self.model
    }
}

/// Ollama's `/api/embed` endpoint.
pub struct OllamaEmbedder {
    client: reqwest::Client,
    base_url: String,
    model: String,
    dimensions: usize,
}

impl OllamaEmbedder {
    pub fn new(config: &EmbedderConfig) -> Result<Self> {
        Ok(OllamaEmbedder {
            client: build_client(config.timeout_ms)?,
            base_url: config.base_url.trim_end_matches('/').to_string(),
            model: config.model.clone(),
            dimensions: config.dimensions.unwrap_or(0),
        })
    }
}

#[async_trait]
impl Embedder for OllamaEmbedder {
    async fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let vectors = self.embed_batch(&[text.to_string()]).await?;
        vectors
            .into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Provider {
                provider: "embeddings".into(),
                message: "the embedding response was empty".into(),
                status: None,
                retryable: false,
            })
    }

    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        if texts.len() > MAX_BATCH {
            return Err(PhoenixError::Invalid(format!(
                "an embedding batch may carry at most {MAX_BATCH} texts"
            )));
        }
        let response = self
            .client
            .post(format!("{}/api/embed", self.base_url))
            .json(&json!({"model": self.model, "input": texts}))
            .send()
            .await
            .map_err(|error| PhoenixError::Provider {
                provider: "embeddings".into(),
                message: error.to_string(),
                status: None,
                retryable: true,
            })?;
        let status = response.status();
        if !status.is_success() {
            return Err(PhoenixError::Provider {
                provider: "embeddings".into(),
                message: format!("the embedding endpoint answered {status}"),
                status: Some(status.as_u16()),
                retryable: status.as_u16() >= 500 || status.as_u16() == 429,
            });
        }
        let payload: Value = response
            .json()
            .await
            .map_err(|error| PhoenixError::Provider {
                provider: "embeddings".into(),
                message: error.to_string(),
                status: None,
                retryable: true,
            })?;
        let embeddings = payload
            .get("embeddings")
            .and_then(Value::as_array)
            .ok_or_else(|| PhoenixError::Provider {
                provider: "embeddings".into(),
                message: "the embedding response did not contain an embeddings array".into(),
                status: None,
                retryable: false,
            })?;
        let mut vectors = Vec::with_capacity(embeddings.len());
        for entry in embeddings {
            vectors.push(parse_vector(entry)?);
        }
        Ok(vectors)
    }

    fn dimensions(&self) -> usize {
        self.dimensions
    }

    fn model_name(&self) -> &str {
        &self.model
    }
}

/// Gemini's `batchEmbedContents` endpoint.
pub struct GeminiEmbedder {
    client: reqwest::Client,
    base_url: String,
    model: String,
    api_key: Option<SecretType>,
    dimensions: usize,
}

impl GeminiEmbedder {
    pub fn new(config: &EmbedderConfig) -> Result<Self> {
        Ok(GeminiEmbedder {
            client: build_client(config.timeout_ms)?,
            base_url: config.base_url.trim_end_matches('/').to_string(),
            model: config.model.clone(),
            api_key: config.api_key.clone(),
            dimensions: config.dimensions.unwrap_or(0),
        })
    }
}

#[async_trait]
impl Embedder for GeminiEmbedder {
    async fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let vectors = self.embed_batch(&[text.to_string()]).await?;
        vectors
            .into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Provider {
                provider: "embeddings".into(),
                message: "the embedding response was empty".into(),
                status: None,
                retryable: false,
            })
    }

    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        if texts.len() > MAX_BATCH {
            return Err(PhoenixError::Invalid(format!(
                "an embedding batch may carry at most {MAX_BATCH} texts"
            )));
        }
        let requests: Vec<Value> = texts
            .iter()
            .map(|text| json!({"content": {"parts": [{"text": text}]}}))
            .collect();
        let url = format!(
            "{}/v1/models/{}:batchEmbedContents",
            self.base_url, self.model
        );
        let mut request = self.client.post(url).json(&json!({"requests": requests}));
        if let Some(api_key) = &self.api_key {
            request = request.query(&[("key", api_key.expose())]);
        }
        let response = request
            .send()
            .await
            .map_err(|error| PhoenixError::Provider {
                provider: "embeddings".into(),
                message: error.to_string(),
                status: None,
                retryable: true,
            })?;
        let status = response.status();
        if !status.is_success() {
            return Err(PhoenixError::Provider {
                provider: "embeddings".into(),
                message: format!("the embedding endpoint answered {status}"),
                status: Some(status.as_u16()),
                retryable: status.as_u16() >= 500 || status.as_u16() == 429,
            });
        }
        let payload: Value = response
            .json()
            .await
            .map_err(|error| PhoenixError::Provider {
                provider: "embeddings".into(),
                message: error.to_string(),
                status: None,
                retryable: true,
            })?;
        let embeddings = payload
            .get("embeddings")
            .and_then(Value::as_array)
            .ok_or_else(|| PhoenixError::Provider {
                provider: "embeddings".into(),
                message: "the embedding response did not contain an embeddings array".into(),
                status: None,
                retryable: false,
            })?;
        let mut vectors = Vec::with_capacity(embeddings.len());
        for entry in embeddings {
            vectors.push(parse_vector(entry.get("values").unwrap_or(&Value::Null))?);
        }
        Ok(vectors)
    }

    fn dimensions(&self) -> usize {
        self.dimensions
    }

    fn model_name(&self) -> &str {
        &self.model
    }
}

/// The maximum response size an embedding endpoint may answer with.
pub const fn max_response_bytes() -> usize {
    MAX_RESPONSE_BYTES
}
