//! Pure typed schema for the editable model configuration.
//!
//! These structs are format-agnostic: they deserialize from TOML (the editable
//! authority) as well as JSON (the generated, hash-verified cache). There is no
//! IO, no embedding, and no environment access here — callers own all of that.
//!
//! Every struct uses `#[serde(deny_unknown_fields)]` so that a typo in an
//! editable file is a hard parse error rather than a silently ignored key.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

/// Wire protocol used to talk to a provider. Data, not a URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WireProtocol {
    /// The plan's TOML spelling is `openai_compatible`; accept the Rust-derived
    /// `open_ai_compatible` spelling too, and emit the documented one.
    #[serde(rename = "openai_compatible", alias = "open_ai_compatible")]
    #[default]
    OpenAiCompatible,
    Anthropic,
    Gemini,
    Ollama,
    Responses,
    Bedrock,
    Vertex,
}

/// How credentials are obtained for a provider. The config stores only the
/// *name* of the environment variable, never a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AuthType {
    #[default]
    ApiKey,
    None,
    #[serde(rename = "oauth_device_code", alias = "o_auth_device_code")]
    OAuthDeviceCode,
    #[serde(rename = "oauth_external", alias = "o_auth_external")]
    OAuthExternal,
    AwsSdk,
}

/// Support level of a model capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityLevel {
    #[default]
    Unsupported,
    Supported,
    Required,
    Unknown,
    // config/models.toml uses `not_verified`; the legacy config accepted it too.
    #[serde(rename = "not_verified")]
    NotVerified,
}

/// Capability declarations for a single model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    #[serde(default)]
    pub text_input: CapabilityLevel,
    #[serde(default)]
    pub tool_calling: CapabilityLevel,
    #[serde(default)]
    pub streaming: CapabilityLevel,
    #[serde(default)]
    pub vision: CapabilityLevel,
    #[serde(default)]
    pub reasoning: CapabilityLevel,
}

/// A token-count price tier. Pricing is keyed by exact canonical model id;
/// there are no family/prefix/contains rules anywhere in this schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceTier {
    pub above_input_tokens: u64,
    pub input: f64,
    pub output: f64,
    #[serde(default)]
    pub cache_read: Option<f64>,
    #[serde(default)]
    pub cache_write: Option<f64>,
}

/// Per-million-token prices for a model. `cache_write = 0.0` means "use the
/// input rate" — the single documented policy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct CostPerMillion {
    pub input: f64,
    pub output: f64,
    #[serde(default)]
    pub cache_read: f64,
    #[serde(default)]
    pub cache_write: f64,
    #[serde(default)]
    pub tiers: Vec<PriceTier>,
}

/// One model in `config/models.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelEntry {
    /// Unique; `<provider>/<model>[:free]`. The pricing key.
    pub canonical_id: String,
    /// Foreign key to `ProviderEntry::id`.
    pub provider: String,
    /// Name sent on the wire.
    pub upstream_name: String,
    pub display_name: String,
    pub context_window: u64,
    pub max_output_tokens: u64,
    pub cost_per_million: CostPerMillion,
    #[serde(default)]
    pub capabilities: Capabilities,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub tiers: Vec<PriceTier>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// Global aliases: alias -> canonical id. Aliases must be unique and must not
/// collide with any canonical id or provider id (checked by `validate`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct ModelsConfig {
    pub schema_version: u32,
    #[serde(default)]
    pub models: Vec<ModelEntry>,
    #[serde(default)]
    pub aliases: BTreeMap<String, String>,
}

/// One provider in `config/providers.toml`. Protocol variants are distinct ids,
/// never multiple base URLs on a single id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct ProviderEntry {
    pub id: String,
    #[serde(default)]
    pub display_name: String,
    /// Family label (data, not a URL).
    #[serde(default)]
    pub api: String,
    #[serde(default)]
    pub wire_protocol: WireProtocol,
    /// Exactly one URL; no `/chat/completions` suffix.
    pub base_url: String,
    /// Environment variable NAME ONLY, or `None` for a keyless provider.
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default)]
    pub auth_type: AuthType,
    #[serde(default)]
    pub aliases: Vec<String>,
    /// Additional environment variable NAMES (never values) referenced by a
    /// templated `base_url`, e.g. `CLOUDFLARE_ACCOUNT_ID` in
    /// `https://.../${CLOUDFLARE_ACCOUNT_ID}/...`. Mirrors `extra_env` in the
    /// tracked `config/providers.toml` authority.
    #[serde(default)]
    pub extra_env: Vec<String>,
    #[serde(default)]
    pub models_url: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct ProvidersConfig {
    pub schema_version: u32,
    #[serde(default)]
    pub providers: Vec<ProviderEntry>,
    /// Environment variable NAMES intentionally shared by more than one
    /// provider; each value is the exact list of provider ids that use the
    /// name (invariant I3). Mirrors the top-level `[shared_env]` table in the
    /// tracked `config/providers.toml` authority.
    #[serde(default)]
    pub shared_env: BTreeMap<String, Vec<String>>,
}

/// Spending/latency limits. These are operator policy, not model facts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    #[serde(default, rename = "max_total_tokens")]
    pub token_limit: Option<u64>,
    #[serde(default, rename = "max_cost_usd")]
    pub cost_limit_usd: Option<f64>,
    #[serde(default, rename = "max_steps")]
    pub step_limit: Option<u32>,
    #[serde(default, rename = "max_tool_calls")]
    pub tool_call_limit: Option<u32>,
    #[serde(default, rename = "max_wall_clock_secs")]
    pub wall_clock_limit_secs: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    pub default_provider: String,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub max_retries: Option<u32>,
    #[serde(default)]
    pub retry_base_delay_ms: Option<u64>,
    #[serde(default)]
    pub retry_max_delay_ms: Option<u64>,
    #[serde(default)]
    pub budget: Budget,
}

/// An operator-local model selection/cap. This is a cap, never authoritative
/// identity, pricing, or wire-name data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Cap {
    pub canonical_id: String,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default, rename = "max_output_tokens_cap")]
    pub max_output_tokens: Option<u64>,
    #[serde(default, rename = "context_window_cap")]
    pub context_window: Option<u64>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub default_model: String,
    /// `None` inherits `default_model`.
    #[serde(default)]
    pub eval_model: Option<String>,
    /// `None` inherits `eval_model`.
    #[serde(default)]
    pub judge_model: Option<String>,
    #[serde(default)]
    pub models: BTreeMap<String, Cap>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct OperatorConfig {
    pub schema_version: u32,
    pub profile: String,
    pub defaults: Defaults,
    #[serde(default)]
    pub profiles: BTreeMap<String, Profile>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn models_config_parses_documented_shape() {
        let cfg: ModelsConfig = serde_json::from_value(json!({
            "schema_version": 1,
            "models": [{
                "canonical_id": "openai/gpt-4o-mini",
                "provider": "openrouter",
                "upstream_name": "openai/gpt-4o-mini",
                "display_name": "GPT-4o mini",
                "context_window": 128_000,
                "max_output_tokens": 16384,
                "cost_per_million": {
                    "input": 0.15,
                    "output": 0.60,
                    "cache_read": 0.075,
                    "cache_write": 0.0,
                    "tiers": [{ "above_input_tokens": 200_000, "input": 0.30, "output": 1.20 }]
                },
                "capabilities": {
                    "text_input": "supported",
                    "tool_calling": "supported",
                    "streaming": "supported"
                },
                "tags": ["chat", "cheap"],
                "enabled": true
            }],
            "aliases": { "chat": "openai/gpt-4o-mini" }
        }))
        .expect("documented model shape must parse");

        assert_eq!(cfg.schema_version, 1);
        assert_eq!(cfg.models.len(), 1);
        assert_eq!(cfg.aliases["chat"], "openai/gpt-4o-mini");
        assert_eq!(
            cfg.models[0].cost_per_million.tiers[0].above_input_tokens,
            200_000
        );
        assert_eq!(
            cfg.models[0].capabilities.text_input,
            CapabilityLevel::Supported
        );
        assert_eq!(
            cfg.models[0].capabilities.vision,
            CapabilityLevel::Unsupported
        );
        assert!(cfg.models[0].enabled);
    }

    #[test]
    fn denies_unknown_fields() {
        let result = serde_json::from_value::<ModelsConfig>(json!({
            "schema_version": 1,
            "unknown_typo": true
        }));
        assert!(result.is_err(), "unknown keys must be a hard parse error");

        let result = serde_json::from_value::<ModelEntry>(json!({
            "canonical_id": "a/b",
            "provider": "p",
            "upstream_name": "a/b",
            "display_name": "A",
            "context_window": 1,
            "max_output_tokens": 1,
            "cost_per_million": { "input": 0.0, "output": 0.0 },
            "family": "gpt-4o"
        }));
        assert!(
            result.is_err(),
            "substring-pricing keys must be rejected by deny_unknown_fields"
        );
    }

    #[test]
    fn provider_defaults_and_wire_enum_spellings() {
        let providers: ProvidersConfig = serde_json::from_value(json!({
            "schema_version": 1,
            "providers": [
                {
                    "id": "openrouter",
                    "base_url": "https://openrouter.ai/api/v1",
                    "api_key_env": "OPENROUTER_API_KEY",
                    "wire_protocol": "openai_compatible",
                    "auth_type": "api_key"
                },
                {
                    "id": "ollama",
                    "display_name": "Ollama",
                    "base_url": "http://127.0.0.1:11434",
                    "wire_protocol": "ollama",
                    "auth_type": "none"
                }
            ]
        }))
        .expect("documented provider shape must parse");

        assert_eq!(
            providers.providers[0].wire_protocol,
            WireProtocol::OpenAiCompatible
        );
        assert_eq!(providers.providers[0].auth_type, AuthType::ApiKey);
        assert!(providers.providers[0].enabled);
        assert_eq!(providers.providers[0].display_name, "");
        assert!(providers.providers[0].api_key_env.is_some());
        assert_eq!(providers.providers[1].api_key_env, None);
        assert_eq!(providers.providers[1].wire_protocol, WireProtocol::Ollama);

        // The Rust-derived spelling is accepted as an alias, but the canonical
        // serialized spelling is the documented one.
        let alt: WireProtocol = serde_json::from_str("\"open_ai_compatible\"").unwrap();
        assert_eq!(alt, WireProtocol::OpenAiCompatible);
        assert_eq!(
            serde_json::to_string(&WireProtocol::OpenAiCompatible).unwrap(),
            "\"openai_compatible\""
        );
        assert_eq!(
            serde_json::to_string(&AuthType::OAuthDeviceCode).unwrap(),
            "\"oauth_device_code\""
        );
    }

    #[test]
    fn all_wire_protocols_and_auth_types_round_trip() {
        for protocol in [
            WireProtocol::OpenAiCompatible,
            WireProtocol::Anthropic,
            WireProtocol::Gemini,
            WireProtocol::Ollama,
            WireProtocol::Responses,
            WireProtocol::Bedrock,
            WireProtocol::Vertex,
        ] {
            let encoded = serde_json::to_string(&protocol).unwrap();
            assert_eq!(
                serde_json::from_str::<WireProtocol>(&encoded).unwrap(),
                protocol
            );
        }
        for auth in [
            AuthType::ApiKey,
            AuthType::None,
            AuthType::OAuthDeviceCode,
            AuthType::OAuthExternal,
            AuthType::AwsSdk,
        ] {
            let encoded = serde_json::to_string(&auth).unwrap();
            assert_eq!(serde_json::from_str::<AuthType>(&encoded).unwrap(), auth);
        }
        assert_eq!(WireProtocol::default(), WireProtocol::OpenAiCompatible);
        assert_eq!(AuthType::default(), AuthType::ApiKey);
    }

    #[test]
    fn operator_config_parses_documented_shape() {
        let cfg: OperatorConfig = serde_json::from_value(json!({
            "schema_version": 1,
            "profile": "default",
            "defaults": {
                "default_provider": "openrouter",
                "timeout_ms": 120_000,
                "max_retries": 2,
                "budget": { "max_total_tokens": 200_000, "max_cost_usd": 1.0, "max_steps": 40 }
            },
            "profiles": {
                "default": {
                    "default_model": "chat",
                    "eval_model": "chat",
                    "judge_model": null,
                    "models": {
                        "fast": {
                            "canonical_id": "openai/gpt-4o-mini",
                            "max_output_tokens_cap": 512,
                            "tags": ["chat"]
                        }
                    }
                }
            }
        }))
        .expect("documented operator shape must parse");

        assert_eq!(
            cfg.profiles["default"].models["fast"].max_output_tokens,
            Some(512)
        );
        assert_eq!(cfg.profiles["default"].judge_model, None);
        assert_eq!(cfg.defaults.budget.step_limit, Some(40));
    }

    #[test]
    fn operator_config_rejects_pricing_keys() {
        let result = serde_json::from_value::<Defaults>(json!({
            "default_provider": "openrouter",
            "cost_per_million": { "input": 1.0 }
        }));
        assert!(result.is_err(), "operator config must never carry prices");
    }

    /// Audit 01 regression: the tracked authority `config/providers.toml`
    /// legitimately declares per-provider `extra_env` lists and a top-level
    /// `[shared_env]` map. `deny_unknown_fields` must not reject those keys.
    /// Serde is format-agnostic, so this exercises the same typed parse path
    /// the `TOML` loader uses (the `serde_json` fixture mirrors the `TOML` shape).
    #[test]
    fn providers_config_parses_authority_extra_env_and_shared_env() {
        let parsed = serde_json::from_value::<ProvidersConfig>(json!({
            "schema_version": 1,
            "providers": [{
                "id": "cloudflare-workers-ai",
                "display_name": "Cloudflare Workers AI",
                "api": "openai-compatible",
                "wire_protocol": "openai_compatible",
                "base_url": "https://api.cloudflare.com/client/v4/accounts/${CLOUDFLARE_ACCOUNT_ID}/ai/v1",
                "api_key_env": "CLOUDFLARE_API_KEY",
                "auth_type": "api_key",
                "aliases": [],
                "extra_env": ["CLOUDFLARE_ACCOUNT_ID"],
                "enabled": true
            }],
            "shared_env": {
                "CLOUDFLARE_API_KEY": ["cloudflare-ai-gateway", "cloudflare-workers-ai"]
            }
        }));

        let providers =
            parsed.expect("the tracked authority shape must parse through the typed schema");
        assert_eq!(
            providers.providers[0].extra_env,
            vec!["CLOUDFLARE_ACCOUNT_ID"]
        );
        assert_eq!(
            providers.shared_env["CLOUDFLARE_API_KEY"],
            vec!["cloudflare-ai-gateway", "cloudflare-workers-ai"]
        );
        let value = serde_json::to_value(&providers).unwrap();
        assert_eq!(
            value["providers"][0]["extra_env"][0],
            "CLOUDFLARE_ACCOUNT_ID"
        );
        assert_eq!(
            value["shared_env"]["CLOUDFLARE_API_KEY"][1],
            "cloudflare-workers-ai"
        );
    }

    #[test]
    fn budget_and_cap_keep_the_original_wire_field_names() {
        let budget = Budget {
            token_limit: Some(1),
            cost_limit_usd: Some(0.5),
            step_limit: Some(40),
            tool_call_limit: Some(7),
            wall_clock_limit_secs: Some(60),
        };
        let value = serde_json::to_value(&budget).unwrap();
        assert_eq!(
            value,
            json!({
                "max_total_tokens": 1,
                "max_cost_usd": 0.5,
                "max_steps": 40,
                "max_tool_calls": 7,
                "max_wall_clock_secs": 60
            })
        );
        let parsed: Budget =
            serde_json::from_value(json!({ "max_steps": 40, "max_total_tokens": 1 })).unwrap();
        assert_eq!(parsed.step_limit, Some(40));
        assert_eq!(parsed.token_limit, Some(1));

        let cap = Cap {
            canonical_id: "openai/gpt-4o-mini".into(),
            provider: None,
            max_output_tokens: Some(512),
            context_window: Some(4096),
            tags: Vec::new(),
        };
        let value = serde_json::to_value(&cap).unwrap();
        assert_eq!(value["max_output_tokens_cap"], 512);
        assert_eq!(value["context_window_cap"], 4096);
        assert!(value.get("max_output_tokens").is_none());
        assert!(value.get("context_window").is_none());
        let parsed: Cap = serde_json::from_value(json!({
            "canonical_id": "openai/gpt-4o-mini",
            "max_output_tokens_cap": 512
        }))
        .unwrap();
        assert_eq!(parsed.max_output_tokens, Some(512));
    }
}
