use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result as PResult, Usage};

use crate::types::{ChatRequest, ChatResponse, ChatStream, UpstreamModel};

#[async_trait]
pub trait ChatProvider: Send + Sync {
    fn id(&self) -> &str;

    fn kind(&self) -> phoenix_core::ProviderKind;

    async fn complete(&self, req: &ChatRequest) -> PResult<ChatResponse>;

    async fn stream(&self, req: ChatRequest) -> PResult<ChatStream>;

    async fn list_models(&self) -> PResult<Vec<UpstreamModel>>;

    async fn embeddings(&self, model: &str, texts: &[String]) -> PResult<Vec<Vec<f32>>>;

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

#[async_trait]
pub trait UsageSink: Send + Sync {
    /// Persist one usage observation. A failure must reach the caller: a turn
    /// with unrecorded usage cannot be reported as fully accounted.
    async fn record(&self, rec: UsageRecord) -> phoenix_core::Result<()>;
}

pub fn provider_error(provider: &str, message: impl Into<String>) -> PhoenixError {
    PhoenixError::provider(provider, message)
}
