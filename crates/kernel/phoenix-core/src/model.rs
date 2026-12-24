use serde::{Deserialize, Serialize};

use crate::num::count_as_f64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    #[default]
    OpenAiCompatible,
    Anthropic,
    Gemini,
    Ollama,
}

impl ProviderKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderKind::OpenAiCompatible => "open_ai_compatible",
            ProviderKind::Anthropic => "anthropic",
            ProviderKind::Gemini => "gemini",
            ProviderKind::Ollama => "ollama",
        }
    }
}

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
    #[must_use]
    pub fn is_supported(self) -> bool {
        matches!(self, CapabilityState::Supported)
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            CapabilityState::Supported => "supported",
            CapabilityState::Unsupported => "unsupported",
            CapabilityState::Unknown => "unknown",
            CapabilityState::NotVerified => "not_verified",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilitySource {
    Curated,
    Discovered,
    Configured,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[expect(
    clippy::struct_field_names,
    reason = "the shared `per_million` suffix names the unit; renaming ripples across the workspace and is tracked as a follow-up"
)]
pub struct Pricing {
    pub input_per_million: f64,
    pub output_per_million: f64,
    #[serde(default)]
    pub cached_input_per_million: Option<f64>,
}

impl Pricing {
    #[must_use]
    pub fn is_zero(&self) -> bool {
        self.input_per_million == 0.0 && self.output_per_million == 0.0
    }

    /// A price is usable only when every configured rate is finite and
    /// non-negative. NaN/Inf/negative values used to produce `NaN` or negative
    /// "costs" that were persisted as if they were measured (COST-01).
    #[must_use]
    pub fn is_usable(&self) -> bool {
        !self.is_zero()
            && [self.input_per_million, self.output_per_million]
                .iter()
                .chain(self.cached_input_per_million.iter())
                .all(|rate| rate.is_finite() && *rate >= 0.0)
    }

    #[must_use]
    pub fn estimate(&self, usage: &Usage) -> Option<f64> {
        if !self.is_usable() {
            return None;
        }
        let cached_tokens = usage.cached_input_tokens.unwrap_or(0);
        let uncached_tokens = usage.input_tokens.saturating_sub(cached_tokens);
        let cached_rate = self
            .cached_input_per_million
            .unwrap_or(self.input_per_million);
        Some(
            (count_as_f64(uncached_tokens) / 1_000_000.0) * self.input_per_million
                + (count_as_f64(cached_tokens) / 1_000_000.0) * cached_rate
                + (count_as_f64(usage.output_tokens) / 1_000_000.0) * self.output_per_million,
        )
    }
}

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

fn supported_capability() -> CapabilityState {
    CapabilityState::Supported
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FallbackMode {
    #[default]
    Disabled,
    Configured,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelDescriptor {
    pub id: String,
    pub provider: String,
    pub kind: ProviderKind,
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
    #[serde(default)]
    pub fallbacks: Vec<String>,
    #[serde(default)]
    pub fallback_mode: FallbackMode,
}

impl ModelDescriptor {
    #[must_use]
    pub fn supports_tools(&self) -> bool {
        self.capabilities.tool_calling.is_supported()
    }

    #[must_use]
    pub fn supports_streaming(&self) -> bool {
        self.capabilities.streaming.is_supported()
    }

    #[must_use]
    pub fn supports_images(&self) -> bool {
        self.capabilities.image_input.is_supported()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default)]
    pub cached_input_tokens: Option<u64>,
    #[serde(default)]
    pub reasoning_tokens: Option<u64>,
    #[serde(default)]
    pub reported_cost_usd: Option<f64>,
    #[serde(default)]
    pub estimated_cost_usd: Option<f64>,
}

impl Usage {
    #[must_use]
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
        // A reported cost and an estimated cost are two ways of expressing the
        // same measurement. Collapse them through `cost_usd()` so a mix of the
        // two is not silently reduced to just one of them (COST-02).
        let combined_cost = match (self.cost_usd(), other.cost_usd()) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
        };
        self.reported_cost_usd = combined_cost;
        self.estimated_cost_usd = None;
    }

    #[must_use]
    pub fn cost_usd(&self) -> Option<f64> {
        self.reported_cost_usd.or(self.estimated_cost_usd)
    }
}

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
        let cost = pricing.estimate(&usage).unwrap();
        assert!((cost - (0.5 + 0.05 + 2.0)).abs() < 1e-9);
    }

    #[test]
    fn zero_pricing_is_reported_as_unknown() {
        let pricing = Pricing::default();
        assert!(pricing.estimate(&Usage::default()).is_none());
    }

    #[test]
    fn non_finite_or_negative_pricing_is_reported_as_unknown() {
        let usage = Usage {
            input_tokens: 1_000,
            output_tokens: 1_000,
            ..Default::default()
        };
        let invalid = [
            Pricing {
                input_per_million: f64::NAN,
                output_per_million: 1.0,
                ..Default::default()
            },
            Pricing {
                input_per_million: -1.0,
                output_per_million: 1.0,
                ..Default::default()
            },
            Pricing {
                input_per_million: 1.0,
                output_per_million: f64::INFINITY,
                ..Default::default()
            },
            Pricing {
                input_per_million: 1.0,
                output_per_million: 1.0,
                cached_input_per_million: Some(f64::NAN),
            },
        ];
        for pricing in invalid {
            assert!(!pricing.is_usable());
            assert!(pricing.estimate(&usage).is_none());
        }
        assert!(Pricing {
            input_per_million: 1.0,
            output_per_million: 2.0,
            ..Default::default()
        }
        .is_usable());
    }

    #[test]
    fn usage_accumulation_combines_reported_and_estimated_costs() {
        let mut a = Usage {
            reported_cost_usd: Some(0.10),
            ..Default::default()
        };
        a.accumulate(&Usage {
            estimated_cost_usd: Some(0.05),
            ..Default::default()
        });
        let combined = a.cost_usd().expect("a combined cost");
        assert!((combined - 0.15).abs() < 1e-9);
        assert_eq!(a.estimated_cost_usd, None);

        let mut none = Usage::default();
        none.accumulate(&Usage::default());
        assert_eq!(none.cost_usd(), None);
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
