use super::error::Result;
use super::types::{LLMRequest, LLMResponse, StreamEvent};
use async_trait::async_trait;
use futures::Stream;
use std::pin::Pin;

pub type ProviderStream = Pin<Box<dyn Stream<Item = Result<StreamEvent>> + Send>>;

#[async_trait]
pub trait Provider: Send + Sync {
    async fn complete(&self, request: LLMRequest) -> Result<LLMResponse>;

    async fn stream(&self, request: LLMRequest) -> Result<ProviderStream>;

    fn supports_streaming(&self) -> bool {
        true
    }

    fn supports_tools(&self) -> bool {
        true
    }

    fn supports_vision(&self) -> bool {
        false
    }

    fn cli_handles_tools(&self) -> bool {
        false
    }

    fn cli_manages_context(&self) -> bool {
        self.cli_handles_tools()
    }

    fn name(&self) -> &str;

    fn base_url(&self) -> Option<&str> {
        None
    }

    fn default_model(&self) -> &str;

    fn supported_models(&self) -> Vec<String>;

    async fn fetch_models(&self) -> Vec<String> {
        self.supported_models()
    }

    fn validate_model(&self, model: &str) -> bool {
        self.supported_models().iter().any(|m| m == model)
    }

    fn context_window(&self, model: &str) -> Option<u32>;

    fn configured_context_window(&self) -> Option<u32> {
        None
    }

    fn request_timeout(&self) -> Option<std::time::Duration> {
        None
    }

    fn stream_idle_timeout(&self) -> Option<std::time::Duration> {
        None
    }

    fn thinking_loop_timeout(&self) -> Option<u64> {
        None
    }

    fn force_next_fallback(&self, _reason: &str, _current_model: &str) -> bool {
        false
    }

    fn take_swap_event(&self) -> Option<super::fallback::SwapEvent> {
        None
    }

    fn take_retry_notices(&self) -> Vec<(u32, u32, String)> {
        Vec::new()
    }

    fn active_subprovider_name(&self) -> Option<String> {
        None
    }

    fn active_subprovider_model(&self) -> Option<String> {
        None
    }

    fn provenance_label(&self) -> String {
        format!("'{}'", self.name())
    }

    fn served_model(&self, requested: &str) -> String {
        requested.to_string()
    }

    fn is_fallback_chain(&self) -> bool {
        false
    }

    fn calculate_cost(&self, model: &str, input_tokens: u32, output_tokens: u32) -> f64;

    fn calculate_cost_with_cache(
        &self,
        model: &str,
        input_tokens: u32,
        output_tokens: u32,
        cache_creation_tokens: u32,
        cache_read_tokens: u32,
    ) -> f64 {
        let cost = match crate::usage::pricing::PricingConfig::load() {
            Ok(cfg) => cfg.calculate_cost_with_cache(
                model,
                input_tokens,
                output_tokens,
                cache_creation_tokens,
                cache_read_tokens,
            ),
            Err(e) => {
                tracing::warn!("Pricing config load failed: {}", e);
                0.0
            }
        };
        if cost > 0.0 {
            cost
        } else {
            let total_input = input_tokens + cache_creation_tokens + cache_read_tokens;
            self.calculate_cost(model, total_input, output_tokens)
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ProviderCapabilities {
    pub streaming: bool,
    pub tools: bool,
    pub vision: bool,
    pub json_mode: bool,
}

impl ProviderCapabilities {
    pub fn for_provider(provider: &dyn Provider) -> Self {
        Self {
            streaming: provider.supports_streaming(),
            tools: provider.supports_tools(),
            vision: provider.supports_vision(),
            json_mode: false,
        }
    }
}
