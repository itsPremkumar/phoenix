//! Provider abstraction and shared records.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result as PResult, Usage};

use crate::types::{ChatRequest, ChatResponse, ChatStream, UpstreamModel};

/// A normalized chat completion provider.
#[async_trait]
pub trait ChatProvider: Send + Sync {
    /// Stable provider identifier (matches `ProviderConfig.id`).
    fn id(&self) -> &str;

    /// Wire protocol family implemented by this adapter.
    fn kind(&self) -> phoenix_core::ProviderKind;

    /// One non-streaming completion.
    async fn complete(&self, req: &ChatRequest) -> PResult<ChatResponse>;

    /// Streaming completion. Adapters that do not implement streaming must return an explicit,
    /// non-retryable `Provider` error rather than fabricating chunks.
    async fn stream(&self, req: ChatRequest) -> PResult<ChatStream>;

    /// Discover available models. Returns an empty list when the provider does not publish one
    /// (capabilities remain `NotVerified`).
    async fn list_models(&self) -> PResult<Vec<UpstreamModel>>;

    /// Embedding vectors for the given texts, when the provider supports them.
    async fn embeddings(&self, model: &str, texts: &[String]) -> PResult<Vec<Vec<f32>>>;

    /// Generate images, when the provider supports it.
    ///
    /// Providers without an image surface return an explicit, non-retryable error rather
    /// than an empty result.
    async fn generate_images(
        &self,
        request: &crate::images::ImageRequest,
    ) -> PResult<crate::images::ImageResponse> {
        let _ = request;
        Err(PhoenixError::provider(
            "image",
            "this provider does not implement image generation".to_string(),
        ))
    }
}

/// A single usage observation, forwarded to whatever persists accounting.
#[derive(Debug, Clone)]
pub struct UsageRecord {
    pub provider: String,
    pub model: String,
    pub run_id: Option<String>,
    pub latency_ms: u64,
    pub ok: bool,
    pub error_kind: Option<String>,
    pub usage: Usage,
}

/// Sink for usage records. Implemented by the runtime against the storage layer.
#[async_trait]
pub trait UsageSink: Send + Sync {
    async fn record(&self, rec: UsageRecord);
}

/// Helper so non-Rust providers and tests can build a response easily.
pub fn provider_error(provider: &str, message: impl Into<String>) -> PhoenixError {
    PhoenixError::provider(provider, message)
}
