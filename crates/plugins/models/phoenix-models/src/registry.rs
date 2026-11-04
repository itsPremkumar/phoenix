//! Model registry: curated capability table plus operator configuration.
//!
//! Phoenix never infers a model's capabilities from its name. The curated table records what we
//! have verified against provider documentation; operator configuration can override it; and
//! discovery (from `list_models`) can supplement it. Everything else stays `NotVerified`.

use std::collections::HashMap;

use phoenix_core::{
    Capabilities, CapabilitySource, CapabilityState, ModelDescriptor, Pricing, ProviderKind, Usage,
};

use crate::adapters::AdapterConfig;

/// Verified, shipped baseline for well-known models. `None` fields fall back to `NotVerified`.
/// This is intentionally conservative: only capabilities we are reasonably sure of are marked.
struct Curated {
    provider: &'static str,
    upstream: &'static str,
    display: &'static str,
    kind: ProviderKind,
    caps: Capabilities,
    pricing: Pricing,
}

fn curated_table() -> Vec<Curated> {
    use CapabilityState as C;
    let tool = |tool_calling: C, structured: C, reasoning: C, streaming: C| Capabilities {
        text_input: C::Supported,
        text_output: C::Supported,
        image_input: C::NotVerified,
        image_output: C::NotVerified,
        audio_input: C::NotVerified,
        audio_output: C::NotVerified,
        video_input: C::NotVerified,
        file_input: C::NotVerified,
        tool_calling,
        structured_output: structured,
        embeddings: C::NotVerified,
        rerank: C::NotVerified,
        reasoning,
        streaming,
    };
    vec![
        Curated {
            provider: "openai",
            upstream: "gpt-4o",
            display: "GPT-4o",
            kind: ProviderKind::OpenAiCompatible,
            caps: tool(C::Supported, C::Supported, C::Unsupported, C::Supported),
            pricing: Pricing {
                input_per_million: 2.5,
                output_per_million: 10.0,
                cached_input_per_million: Some(1.25),
            },
        },
        Curated {
            provider: "openai",
            upstream: "gpt-4o-mini",
            display: "GPT-4o mini",
            kind: ProviderKind::OpenAiCompatible,
            caps: tool(C::Supported, C::Supported, C::Unsupported, C::Supported),
            pricing: Pricing {
                input_per_million: 0.15,
                output_per_million: 0.6,
                cached_input_per_million: Some(0.075),
            },
        },
        Curated {
            provider: "anthropic",
            upstream: "claude-sonnet-4-5",
            display: "Claude Sonnet 4.5",
            kind: ProviderKind::Anthropic,
            caps: tool(C::Supported, C::Supported, C::Supported, C::Supported),
            pricing: Pricing {
                input_per_million: 3.0,
                output_per_million: 15.0,
                cached_input_per_million: Some(0.30),
            },
        },
        Curated {
            provider: "anthropic",
            upstream: "claude-3-5-haiku",
            display: "Claude 3.5 Haiku",
            kind: ProviderKind::Anthropic,
            caps: tool(C::Supported, C::Supported, C::Unsupported, C::Supported),
            pricing: Pricing {
                input_per_million: 0.8,
                output_per_million: 4.0,
                cached_input_per_million: Some(0.08),
            },
        },
        Curated {
            provider: "deepseek",
            upstream: "deepseek-chat",
            display: "DeepSeek Chat",
            kind: ProviderKind::OpenAiCompatible,
            caps: tool(C::Supported, C::Supported, C::Supported, C::Supported),
            pricing: Pricing {
                input_per_million: 0.27,
                output_per_million: 1.10,
                cached_input_per_million: None,
            },
        },
        Curated {
            provider: "google",
            upstream: "gemini-2.0-flash",
            display: "Gemini 2.0 Flash",
            kind: ProviderKind::Gemini,
            caps: tool(C::Supported, C::Supported, C::Supported, C::Supported),
            pricing: Pricing {
                input_per_million: 0.10,
                output_per_million: 0.40,
                cached_input_per_million: Some(0.025),
            },
        },
        Curated {
            provider: "ollama",
            upstream: "llama3.1",
            display: "Llama 3.1 (local)",
            kind: ProviderKind::Ollama,
            caps: tool(C::Supported, C::Supported, C::Unsupported, C::Supported),
            pricing: Pricing::default(),
        },
    ]
}

/// Resolves model ids to descriptors and tracks which providers are available.
#[derive(Clone)]
pub struct ModelRegistry {
    models: HashMap<String, ModelDescriptor>,
    /// Alias name -> configured model id.
    aliases: HashMap<String, String>,
}

impl ModelRegistry {
    /// Build from operator model configs, overlaying curated knowledge by (provider, upstream).
    pub fn build(
        model_configs: &[phoenix_config::ModelConfig],
        provider_configs: &[phoenix_config::ProviderConfig],
    ) -> Self {
        let mut models = HashMap::new();
        let mut aliases: HashMap<String, String> = HashMap::new();
        let curated = curated_table();
        let mut provider_kind: HashMap<String, ProviderKind> = HashMap::new();
        let mut provider_base: HashMap<String, String> = HashMap::new();
        for p in provider_configs {
            provider_kind.insert(p.id.clone(), p.kind);
            provider_base.insert(p.id.clone(), p.base_url.clone());
        }
        for m in model_configs {
            let kind = provider_kind
                .get(&m.provider)
                .copied()
                .unwrap_or(ProviderKind::OpenAiCompatible);
            let curated_caps = curated
                .iter()
                .find(|c| c.provider == m.provider && c.upstream == m.model)
                .map(|c| (c.caps.clone(), c.pricing.clone(), c.display, c.kind));
            let (caps, pricing, display, kind) = match curated_caps {
                Some((caps, pricing, display, ckind)) => {
                    let caps = m.capabilities.clone().unwrap_or(caps);
                    let pricing = if m.pricing.is_zero() {
                        pricing
                    } else {
                        m.pricing
                    };
                    let display = if m.display_name.is_empty() {
                        display.to_string()
                    } else {
                        m.display_name.clone()
                    };
                    (caps, pricing, display, ckind)
                }
                None => (
                    m.capabilities.clone().unwrap_or_default(),
                    m.pricing,
                    if m.display_name.is_empty() {
                        m.model.clone()
                    } else {
                        m.display_name.clone()
                    },
                    kind,
                ),
            };
            let descriptor = ModelDescriptor {
                id: m.id.clone(),
                provider: m.provider.clone(),
                kind,
                upstream_model: if m.model.is_empty() {
                    m.id.clone()
                } else {
                    m.model.clone()
                },
                display_name: display,
                // A context window the operator did not set is filled in from the curated
                // metadata table, when the model is in it. A model that is not in the table
                // keeps the operator's value, and an unset value stays unset: the window is
                // never guessed.
                context_window: match m.context_window {
                    Some(window) if window > 0 => Some(window),
                    _ => crate::metadata::lookup(&m.provider, &m.model)
                        .metadata()
                        .map(|metadata| metadata.context_window),
                },
                max_output_tokens: match m.max_output_tokens {
                    Some(tokens) if tokens > 0 => Some(tokens),
                    _ => crate::metadata::lookup(&m.provider, &m.model)
                        .metadata()
                        .map(|metadata| metadata.max_output_tokens),
                },
                capabilities: caps,
                capability_source: if m.capabilities.is_some() {
                    CapabilitySource::Configured
                } else {
                    CapabilitySource::Curated
                },
                pricing,
                tags: m.tags.clone(),
                fallbacks: m.fallbacks.clone(),
                fallback_mode: m.fallback_mode.unwrap_or(if m.fallbacks.is_empty() {
                    phoenix_core::FallbackMode::Disabled
                } else {
                    phoenix_core::FallbackMode::Configured
                }),
            };
            models.insert(descriptor.id.clone(), descriptor);
            for alias in &m.aliases {
                let alias = alias.trim();
                if !alias.is_empty() {
                    aliases.insert(alias.to_string(), m.id.clone());
                }
            }
        }
        Self { models, aliases }
    }

    pub fn get(&self, id: &str) -> Option<&ModelDescriptor> {
        self.models.get(id)
    }

    /// Resolve a model name that may be a configured id or one of its aliases.
    pub fn resolve(&self, name: &str) -> Option<&ModelDescriptor> {
        if let Some(descriptor) = self.models.get(name) {
            return Some(descriptor);
        }
        self.aliases.get(name).and_then(|id| self.models.get(id))
    }

    pub fn all(&self) -> Vec<ModelDescriptor> {
        self.models.values().cloned().collect()
    }

    pub fn supports_tools(&self, id: &str) -> bool {
        self.get(id).map(|m| m.supports_tools()).unwrap_or(false)
    }

    pub fn providers_for(&self, id: &str) -> Option<String> {
        self.get(id).map(|m| m.provider.clone())
    }

    /// Estimate cost for a given model id using its pricing table.
    pub fn estimate_cost(&self, model_id: &str, usage: &Usage) -> Option<f64> {
        self.get(model_id).and_then(|m| m.pricing.estimate(usage))
    }
}

/// Build adapter configs from provider configs. Requires resolved secrets (already resolved at
/// load time by `phoenix-config`).
pub fn adapter_configs(providers: &[phoenix_config::ProviderConfig]) -> Vec<AdapterConfig> {
    providers
        .iter()
        .map(|p| {
            let mut config = AdapterConfig::from_parts(
                p.id.clone(),
                p.kind,
                p.wire_api,
                p.base_url.clone(),
                p.api_key.clone(),
                p.timeout_ms,
                p.max_retries,
                p.headers.clone(),
            );
            config.cache_enabled = p.cache_enabled;
            config.cache_ttl_secs = p.cache_ttl_secs;
            config.context_window = p.context_window;
            config.vision_model = p.vision_model.clone();
            config.generation_model = p.generation_model.clone();
            config
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_config::ModelConfig;

    fn mc(id: &str, provider: &str, model: &str) -> ModelConfig {
        ModelConfig {
            id: id.into(),
            provider: provider.into(),
            model: model.into(),
            ..Default::default()
        }
    }

    #[test]
    fn aliases_resolve_to_their_model_id() {
        let mut model = mc("gpt-4o", "openai", "gpt-4o");
        model.aliases = vec!["fast".into(), "default".into()];
        let models = vec![model];
        let providers = vec![phoenix_config::ProviderConfig {
            id: "openai".into(),
            kind: ProviderKind::OpenAiCompatible,
            ..Default::default()
        }];
        let reg = ModelRegistry::build(&models, &providers);
        assert_eq!(reg.resolve("fast").map(|d| d.id.as_str()), Some("gpt-4o"));
        assert_eq!(reg.resolve("gpt-4o").map(|d| d.id.as_str()), Some("gpt-4o"));
        assert!(reg.resolve("missing").is_none());
    }

    #[test]
    fn curated_knowledge_applied_without_override() {
        let models = vec![mc("gpt", "openai", "gpt-4o")];
        let providers = vec![phoenix_config::ProviderConfig {
            id: "openai".into(),
            kind: ProviderKind::OpenAiCompatible,
            ..Default::default()
        }];
        let reg = ModelRegistry::build(&models, &providers);
        let d = reg.get("gpt").unwrap();
        assert!(d.capabilities.tool_calling.is_supported());
        assert_eq!(d.pricing.input_per_million, 2.5);
        assert_eq!(d.kind, ProviderKind::OpenAiCompatible);
    }

    #[test]
    fn configured_capabilities_override_curated() {
        let mut models = vec![mc("gpt", "openai", "gpt-4o")];
        models[0].capabilities = Some(Capabilities {
            tool_calling: CapabilityState::Unsupported,
            ..Default::default()
        });
        let providers = vec![phoenix_config::ProviderConfig {
            id: "openai".into(),
            kind: ProviderKind::OpenAiCompatible,
            ..Default::default()
        }];
        let reg = ModelRegistry::build(&models, &providers);
        assert!(!reg.get("gpt").unwrap().supports_tools());
    }

    #[test]
    fn an_unset_context_window_is_filled_in_from_the_curated_metadata() {
        let models = vec![mc("gpt", "openai", "gpt-4o")];
        let providers = vec![phoenix_config::ProviderConfig {
            id: "openai".into(),
            kind: ProviderKind::OpenAiCompatible,
            ..Default::default()
        }];
        let reg = ModelRegistry::build(&models, &providers);
        assert_eq!(reg.get("gpt").unwrap().context_window, Some(128_000));
    }

    #[test]
    fn a_configured_context_window_beats_the_curated_one() {
        let mut models = vec![mc("gpt", "openai", "gpt-4o")];
        models[0].context_window = Some(4096);
        let providers = vec![phoenix_config::ProviderConfig {
            id: "openai".into(),
            kind: ProviderKind::OpenAiCompatible,
            ..Default::default()
        }];
        let reg = ModelRegistry::build(&models, &providers);
        assert_eq!(reg.get("gpt").unwrap().context_window, Some(4096));
    }

    #[test]
    fn an_unknown_model_keeps_its_context_window_unknown() {
        // The window is never guessed: a model that is not in the table has an unknown
        // window, not an assumed one.
        let models = vec![mc("mystery", "nobody", "gpt-9-ultra")];
        let providers = vec![phoenix_config::ProviderConfig {
            id: "nobody".into(),
            kind: ProviderKind::OpenAiCompatible,
            ..Default::default()
        }];
        let reg = ModelRegistry::build(&models, &providers);
        assert_eq!(reg.get("mystery").unwrap().context_window, None);
    }
}
