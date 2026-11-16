use std::time::Duration;

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_security::Secret as SecretType;
use serde_json::{json, Value};

const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

const MAX_BATCH: usize = 64;

const MAX_DIMENSIONS: usize = 8192;

#[async_trait]
pub trait Embedder: Send + Sync {
    fn is_local_computation(&self) -> bool {
        false
    }

    async fn embed(&self, text: &str) -> Result<Vec<f32>>;

    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let mut vectors = Vec::with_capacity(texts.len());
        for text in texts {
            vectors.push(self.embed(text).await?);
        }
        Ok(vectors)
    }

    fn dimensions(&self) -> usize {
        0
    }

    fn model_name(&self) -> &str {
        "unknown"
    }
}

#[derive(Debug, Clone)]
pub struct EmbedderConfig {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub api_key: Option<SecretType>,
    pub timeout_ms: u64,
    pub dimensions: Option<usize>,
}

impl EmbedderConfig {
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

    pub fn with_api_key(mut self, api_key: SecretType) -> Self {
        self.api_key = Some(api_key);
        self
    }

    pub fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = timeout_ms;
        self
    }

    pub fn with_dimensions(mut self, dimensions: usize) -> Self {
        self.dimensions = Some(dimensions);
        self
    }
}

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
    if !provider.api_key.is_empty() {
        embedder = embedder.with_api_key(provider.api_key.clone());
    }
    if let Some(dimensions) = config.memory.vector_dim {
        embedder = embedder.with_dimensions(dimensions);
    }
    Ok(Some(build_embedder(&embedder)?))
}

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

pub const fn max_response_bytes() -> usize {
    MAX_RESPONSE_BYTES
}
