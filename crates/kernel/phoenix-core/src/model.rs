//! Model, capability and usage domain types.
//!
//! Capability reporting is deliberately explicit: a value is either verified from provider
//! documentation/discovery, declared by configuration, or unknown. Phoenix never infers a
//! capability from a model's name.

use serde::{Deserialize, Serialize};

/// Wire protocol family of a provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// OpenAI `/v1/chat/completions` shape. Covers OpenAI, Azure-style gateways, DeepSeek,
    /// Groq, OpenRouter, Together, Fireworks, Mistral, xAI, vLLM, LM Studio and similar.
    OpenAiCompatible,
    /// Anthropic `/v1/messages`.
    Anthropic,
    /// Google Generative Language API.
    Gemini,
    /// Native Ollama `/api/chat`.
    Ollama,
}

impl ProviderKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProviderKind::OpenAiCompatible => "open_ai_compatible",
            ProviderKind::Anthropic => "anthropic",
            ProviderKind::Gemini => "gemini",
            ProviderKind::Ollama => "ollama",
        }
    }
}

impl Default for ProviderKind {
    fn default() -> Self {
        Self::OpenAiCompatible
    }
}

/// Tri-state capability value. `NotVerified` is distinct from `Unsupported`: the former means
/// "we have no evidence", the latter means "the provider documents this as unavailable".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityState {
    Supported,
    Unsupported,
    Unknown,
    #[default]
    NotVerified,
}

impl CapabilityState {
    pub fn is_supported(&self) -> bool {
        matches!(self, CapabilityState::Supported)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            CapabilityState::Supported => "supported",
            CapabilityState::Unsupported => "unsupported",
            CapabilityState::Unknown => "unknown",
            CapabilityState::NotVerified => "not_verified",
        }
    }
}

/// Where a capability value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilitySource {
    /// Curated table shipped with Phoenix, verified against provider docs on the recorded date.
    Curated,
    /// Read from the provider's own model discovery endpoint.
    Discovered,
    /// Explicitly set by the operator in configuration.
    Configured,
    /// No evidence.
    None,
}

/// Pricing in USD per one million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Pricing {
    pub input_per_million: f64,
    pub output_per_million: f64,
    #[serde(default)]
    pub cached_input_per_million: Option<f64>,
}

impl Pricing {
    pub fn is_zero(&self) -> bool {
        self.input_per_million == 0.0 && self.output_per_million == 0.0
    }

    /// Estimate cost for a usage record. Returns `None` when no pricing is known, rather than
    /// pretending the call was free.
    pub fn estimate(&self, usage: &Usage) -> Option<f64> {
        if self.is_zero() {
            return None;
        }
        let cached = usage.cached_input_tokens.unwrap_or(0) as f64;
        let uncached = (usage.input_tokens.saturating_sub(cached as u64)) as f64;
        let cached_rate = self
            .cached_input_per_million
            .unwrap_or(self.input_per_million);
        Some(
            (uncached / 1_000_000.0) * self.input_per_million
                + (cached / 1_000_000.0) * cached_rate
                + (usage.output_tokens as f64 / 1_000_000.0) * self.output_per_million,
        )
    }
}

/// Declared capabilities of one model.
///
/// Every field defaults to the state `Capabilities::default()` carries, so a
/// configuration may declare the one capability it means — the tool-calling one, say —
/// without listing the other thirteen, and without demoting the ones Phoenix already
/// assumes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Capabilities {
    #[serde(default = "supported_capability")]
    pub text_input: CapabilityState,
    #[serde(default = "supported_capability")]
    pub text_output: CapabilityState,
    #[serde(default = "not_verified_capability")]
    pub image_input: CapabilityState,
    #[serde(default = "not_verified_capability")]
    pub image_output: CapabilityState,
    #[serde(default = "not_verified_capability")]
    pub audio_input: CapabilityState,
    #[serde(default = "not_verified_capability")]
    pub audio_output: CapabilityState,
    #[serde(default = "not_verified_capability")]
    pub video_input: CapabilityState,
    #[serde(default = "not_verified_capability")]
    pub file_input: CapabilityState,
    #[serde(default = "not_verified_capability")]
    pub tool_calling: CapabilityState,
    #[serde(default = "not_verified_capability")]
    pub structured_output: CapabilityState,
    #[serde(default = "not_verified_capability")]
    pub embeddings: CapabilityState,
    #[serde(default = "not_verified_capability")]
    pub rerank: CapabilityState,
    #[serde(default = "not_verified_capability")]
    pub reasoning: CapabilityState,
    #[serde(default = "supported_capability")]
    pub streaming: CapabilityState,
}

/// The capability state a model is assumed to have unless it is told otherwise.
fn supported_capability() -> CapabilityState {
    CapabilityState::Supported
}

/// The capability state a model is not known to have.
fn not_verified_capability() -> CapabilityState {
    CapabilityState::NotVerified
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            text_input: CapabilityState::Supported,
            text_output: CapabilityState::Supported,
            image_input: CapabilityState::NotVerified,
            image_output: CapabilityState::NotVerified,
            audio_input: CapabilityState::NotVerified,
            audio_output: CapabilityState::NotVerified,
            video_input: CapabilityState::NotVerified,
            file_input: CapabilityState::NotVerified,
            tool_calling: CapabilityState::NotVerified,
            structured_output: CapabilityState::NotVerified,
            embeddings: CapabilityState::NotVerified,
            rerank: CapabilityState::NotVerified,
            reasoning: CapabilityState::NotVerified,
            streaming: CapabilityState::Supported,
        }
    }
}

/// How a model may move to another model after a failed request.
///
/// Phoenix never chooses an alternate model on its own: `Configured` only permits the
/// operator-authored `fallbacks` list, and every switch is reported to the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FallbackMode {
    /// Never use an alternate model.
    #[default]
    Disabled,
    /// Use only the ordered `fallbacks` named in configuration.
    Configured,
}

/// A model as Phoenix knows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelDescriptor {
    /// Phoenix-facing identifier, unique across the installation.
    pub id: String,
    pub provider: String,
    pub kind: ProviderKind,
    /// The model name sent on the wire.
    pub upstream_model: String,
    pub display_name: String,
    pub context_window: Option<u32>,
    pub max_output_tokens: Option<u32>,
    pub capabilities: Capabilities,
    pub capability_source: CapabilitySource,
    #[serde(default)]
    pub pricing: Pricing,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Ordered fallback model ids. Only consulted when `fallback_mode` is `Configured`.
    #[serde(default)]
    pub fallbacks: Vec<String>,
    /// Whether this model may use its configured fallbacks.
    #[serde(default)]
    pub fallback_mode: FallbackMode,
}

impl ModelDescriptor {
    pub fn supports_tools(&self) -> bool {
        self.capabilities.tool_calling.is_supported()
    }

    pub fn supports_streaming(&self) -> bool {
        self.capabilities.streaming.is_supported()
    }

    pub fn supports_images(&self) -> bool {
        self.capabilities.image_input.is_supported()
    }
}

/// Token and cost accounting for one provider request.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default)]
    pub cached_input_tokens: Option<u64>,
    #[serde(default)]
    pub reasoning_tokens: Option<u64>,
    /// Cost reported by the provider itself, when it reports one.
    #[serde(default)]
    pub reported_cost_usd: Option<f64>,
    /// Phoenix estimate derived from the pricing table.
    #[serde(default)]
    pub estimated_cost_usd: Option<f64>,
}

impl Usage {
    pub fn total_tokens(&self) -> u64 {
        self.input_tokens + self.output_tokens
    }

    pub fn accumulate(&mut self, other: &Usage) {
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cached_input_tokens = match (self.cached_input_tokens, other.cached_input_tokens) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
        };
        self.reasoning_tokens = match (self.reasoning_tokens, other.reasoning_tokens) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
        };
        self.reported_cost_usd = match (self.reported_cost_usd, other.reported_cost_usd) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
        };
        self.estimated_cost_usd = match (self.estimated_cost_usd, other.estimated_cost_usd) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
        };
    }

    /// Best available cost figure.
    pub fn cost_usd(&self) -> Option<f64> {
        self.reported_cost_usd.or(self.estimated_cost_usd)
    }
}

/// Why the model stopped generating.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
    Stop,
    ToolCalls,
    Length,
    ContentFilter,
    Cancelled,
    Unknown(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A configuration may name the one capability it means.
    ///
    /// The capabilities it does not name keep the defaults, so confirming the
    /// tool-calling one does not quietly demote text input and output.
    #[test]
    fn a_partial_capability_map_keeps_the_other_defaults() {
        let capabilities: Capabilities =
            serde_json::from_value(serde_json::json!({"tool_calling": "supported"}))
                .expect("a partial map reads");
        assert_eq!(capabilities.tool_calling, CapabilityState::Supported);
        assert_eq!(capabilities.text_input, CapabilityState::Supported);
        assert_eq!(capabilities.text_output, CapabilityState::Supported);
        assert_eq!(capabilities.streaming, CapabilityState::Supported);
        assert_eq!(capabilities.image_input, CapabilityState::NotVerified);
    }

    #[test]
    fn cost_estimation_separates_cached_tokens() {
        let pricing = Pricing {
            input_per_million: 1.0,
            output_per_million: 2.0,
            cached_input_per_million: Some(0.1),
        };
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 1_000_000,
            cached_input_tokens: Some(500_000),
            ..Default::default()
        };
        // 500k uncached @1 + 500k cached @0.1 + 1M output @2
        let cost = pricing.estimate(&usage).unwrap();
        assert!((cost - (0.5 + 0.05 + 2.0)).abs() < 1e-9);
    }

    #[test]
    fn zero_pricing_is_reported_as_unknown() {
        let pricing = Pricing::default();
        assert!(pricing.estimate(&Usage::default()).is_none());
    }

    #[test]
    fn usage_accumulation_preserves_absent_optionals() {
        let mut a = Usage {
            input_tokens: 1,
            output_tokens: 2,
            ..Default::default()
        };
        a.accumulate(&Usage {
            input_tokens: 3,
            output_tokens: 4,
            ..Default::default()
        });
        assert_eq!(a.input_tokens, 4);
        assert_eq!(a.output_tokens, 6);
        assert!(a.cached_input_tokens.is_none());
    }

    #[test]
    fn capability_defaults_are_not_overclaimed() {
        let caps = Capabilities::default();
        assert_eq!(caps.image_input, CapabilityState::NotVerified);
        assert!(!caps.image_input.is_supported());
    }
}
