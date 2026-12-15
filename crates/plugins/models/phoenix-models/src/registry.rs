use std::collections::HashMap;

// R2.2: registry estimation uses the canonical cost engine directly
// (phoenix-agent-ai still re-exports the same module for legacy callers).
use phoenix_provider_contracts::cost::{CostInput, CostMath, CostRates, TokenCounts};
use phoenix_core::{
    Capabilities, CapabilitySource, CapabilityState, ModelDescriptor, Pricing, ProviderKind, Usage,
};

use crate::adapters::{adapter_capabilities, AdapterConfig};
use crate::provider::ChatProvider;

struct Curated {
    provider: &'static str,
    upstream: &'static str,
    display: &'static str,
    caps: Capabilities,
    pricing: Pricing,
}

fn curated_table() -> Vec<Curated> {
    use CapabilityState as C;
    // Model-specific claims only. Transport capabilities (streaming, tool
    // calling, structured output, embeddings, image output) are declared by
    // the adapter in `crate::adapters::adapter_capabilities`, the single
    // source of truth; the curated entry must not keep a second copy.
    let model = |reasoning: C| Capabilities {
        reasoning,
        streaming: C::NotVerified,
        ..Capabilities::default()
    };
    vec![
        Curated {
            provider: "openai",
            upstream: "gpt-4o",
            display: "GPT-4o",
            caps: model(C::Unsupported),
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
            caps: model(C::Unsupported),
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
            caps: model(C::Supported),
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
            caps: model(C::Unsupported),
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
            caps: model(C::Supported),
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
            caps: model(C::Supported),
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
            caps: model(C::Unsupported),
            pricing: Pricing::default(),
        },
    ]
}

#[derive(Clone)]
pub struct ModelRegistry {
    models: HashMap<String, ModelDescriptor>,
    aliases: HashMap<String, String>,
}

impl ModelRegistry {
    pub fn build(
        model_configs: &[phoenix_config::ModelConfig],
        provider_configs: &[phoenix_config::ProviderConfig],
    ) -> Self {
        let mut models = HashMap::new();
        let mut aliases: HashMap<String, String> = HashMap::new();
        let curated = curated_table();
        let mut provider_kind: HashMap<String, ProviderKind> = HashMap::new();
        let mut provider_wire: HashMap<String, phoenix_config::WireApi> = HashMap::new();
        let mut provider_base: HashMap<String, String> = HashMap::new();
        for p in provider_configs {
            provider_kind.insert(p.id.clone(), p.kind);
            provider_wire.insert(p.id.clone(), p.wire_api);
            provider_base.insert(p.id.clone(), p.base_url.clone());
        }
        for m in model_configs {
            let kind = provider_kind
                .get(&m.provider)
                .copied()
                .unwrap_or(ProviderKind::OpenAiCompatible);
            let wire_api = provider_wire.get(&m.provider).copied().unwrap_or_default();
            // The adapter for this provider is the transport evidence; its
            // declaration is the only source for transport capabilities.
            let evidence = adapter_capabilities(kind, wire_api);
            let curated_caps = curated
                .iter()
                .find(|c| c.provider == m.provider && c.upstream == m.model)
                .map(|c| (c.caps.clone(), c.pricing, c.display));
            let (claimed, pricing, display) = match curated_caps {
                Some((caps, pricing, display)) => {
                    let claimed = m.capabilities.clone().unwrap_or(caps);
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
                    (claimed, pricing, display)
                }
                None => (
                    m.capabilities.clone().unwrap_or_default(),
                    m.pricing,
                    if m.display_name.is_empty() {
                        m.model.clone()
                    } else {
                        m.display_name.clone()
                    },
                ),
            };
            let configured = m.capabilities.is_some();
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
                capabilities: reconcile(claimed, &evidence, configured),
                capability_source: if configured {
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

    pub fn estimate_cost(&self, model_id: &str, usage: &Usage) -> Option<f64> {
        let descriptor = self.get(model_id)?;
        let pricing = &descriptor.pricing;
        // Keep the legacy usability gate exactly; only the arithmetic moves.
        if !pricing.is_usable() {
            return None;
        }
        let cached = usage.cached_input_tokens.unwrap_or(0);
        let fresh = usage.input_tokens.saturating_sub(cached);
        Some(CostMath::estimate_cost(CostInput::new(
            CostRates {
                input: pricing.input_per_million,
                output: pricing.output_per_million,
                cache_read: pricing
                    .cached_input_per_million
                    .unwrap_or(pricing.input_per_million),
                cache_write: 0.0,
            },
            TokenCounts {
                input: fresh,
                output: usage.output_tokens,
                cache_read: cached,
                cache_write: 0,
            },
        )))
    }

    /// Registration guard for an adapter that joins the registry after
    /// [`ModelRegistry::build`] (custom providers, test doubles, future
    /// plugin adapters).
    ///
    /// `build` derives its advertised set from the same declaration, so a
    /// contradiction can only come from an adapter supplied out of band; it
    /// is rejected here with the model, the capability and both states named
    /// rather than silently advertising something the adapter refuses.
    pub fn verify_adapter(&self, adapter: &dyn ChatProvider) -> Result<(), CapabilityMismatch> {
        let evidence = adapter.capabilities();
        let provider_id = adapter.id();
        let mut models: Vec<&ModelDescriptor> = self
            .models
            .values()
            .filter(|model| model.provider == provider_id)
            .collect();
        models.sort_by(|left, right| left.id.cmp(&right.id));
        for model in models {
            if let Some(mismatch) = first_contradiction(model, &evidence) {
                return Err(mismatch);
            }
        }
        Ok(())
    }
}

/// A registry capability claim that exceeds what the adapter implements.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityMismatch {
    pub model_id: String,
    pub provider_id: String,
    pub capability: &'static str,
    pub registry: CapabilityState,
    pub adapter: CapabilityState,
}

impl std::fmt::Display for CapabilityMismatch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "model `{}` on provider `{}` advertises {} as {}, but its adapter declares {}",
            self.model_id,
            self.provider_id,
            self.capability,
            self.registry.as_str(),
            self.adapter.as_str()
        )
    }
}

impl std::error::Error for CapabilityMismatch {}

/// The first advertised claim the adapter does not back, in a stable order.
fn first_contradiction(
    model: &ModelDescriptor,
    evidence: &Capabilities,
) -> Option<CapabilityMismatch> {
    let claimed = &model.capabilities;
    let states = [
        ("text input", claimed.text_input, evidence.text_input),
        ("text output", claimed.text_output, evidence.text_output),
        ("image input", claimed.image_input, evidence.image_input),
        ("image output", claimed.image_output, evidence.image_output),
        ("audio input", claimed.audio_input, evidence.audio_input),
        ("audio output", claimed.audio_output, evidence.audio_output),
        ("video input", claimed.video_input, evidence.video_input),
        ("file input", claimed.file_input, evidence.file_input),
        ("tool calling", claimed.tool_calling, evidence.tool_calling),
        (
            "structured output",
            claimed.structured_output,
            evidence.structured_output,
        ),
        ("embeddings", claimed.embeddings, evidence.embeddings),
        ("rerank", claimed.rerank, evidence.rerank),
        ("reasoning", claimed.reasoning, evidence.reasoning),
        ("streaming", claimed.streaming, evidence.streaming),
    ];
    states
        .into_iter()
        .find_map(|(capability, registry, adapter)| {
            // `NotVerified`/`Unknown` on the adapter side is "no claim", not a
            // refusal; only an explicit `Unsupported` contradicts a `Supported`
            // registry claim.
            (registry.is_supported() && adapter == CapabilityState::Unsupported).then(|| {
                CapabilityMismatch {
                    model_id: model.id.clone(),
                    provider_id: model.provider.clone(),
                    capability,
                    registry,
                    adapter,
                }
            })
        })
}

/// Overlays the adapter's declaration on a registry claim.
///
/// An explicit adapter refusal always wins: a model entry can never advertise
/// streaming an adapter cannot deliver. `configured` marks a claim the
/// operator wrote down deliberately - it is never widened, because strict mode
/// exists to enforce exactly those statements. A curated (or default) claim
/// that is merely unverified adopts what the adapter implements, so the
/// registry advertises the same transport set as the adapter. Fields the
/// adapter leaves `NotVerified` keep the registry's claim.
fn reconcile(mut claimed: Capabilities, evidence: &Capabilities, configured: bool) -> Capabilities {
    claimed.text_input = narrower(claimed.text_input, evidence.text_input, configured);
    claimed.text_output = narrower(claimed.text_output, evidence.text_output, configured);
    claimed.image_input = narrower(claimed.image_input, evidence.image_input, configured);
    claimed.image_output = narrower(claimed.image_output, evidence.image_output, configured);
    claimed.audio_input = narrower(claimed.audio_input, evidence.audio_input, configured);
    claimed.audio_output = narrower(claimed.audio_output, evidence.audio_output, configured);
    claimed.video_input = narrower(claimed.video_input, evidence.video_input, configured);
    claimed.file_input = narrower(claimed.file_input, evidence.file_input, configured);
    claimed.tool_calling = narrower(claimed.tool_calling, evidence.tool_calling, configured);
    claimed.structured_output = narrower(
        claimed.structured_output,
        evidence.structured_output,
        configured,
    );
    claimed.embeddings = narrower(claimed.embeddings, evidence.embeddings, configured);
    claimed.rerank = narrower(claimed.rerank, evidence.rerank, configured);
    claimed.reasoning = narrower(claimed.reasoning, evidence.reasoning, configured);
    claimed.streaming = narrower(claimed.streaming, evidence.streaming, configured);
    claimed
}

fn narrower(
    claimed: CapabilityState,
    evidence: CapabilityState,
    configured: bool,
) -> CapabilityState {
    match evidence {
        CapabilityState::Unsupported => CapabilityState::Unsupported,
        CapabilityState::Supported
            if !configured && claimed == CapabilityState::NotVerified =>
        {
            CapabilityState::Supported
        }
        _ => claimed,
    }
}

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
        let models = vec![mc("mystery", "nobody", "gpt-9-ultra")];
        let providers = vec![phoenix_config::ProviderConfig {
            id: "nobody".into(),
            kind: ProviderKind::OpenAiCompatible,
            ..Default::default()
        }];
        let reg = ModelRegistry::build(&models, &providers);
        assert_eq!(reg.get("mystery").unwrap().context_window, None);
    }

    // ---------- F16a: capabilities derive from adapter evidence ----------

    fn provider(
        id: &str,
        kind: ProviderKind,
        wire_api: phoenix_config::WireApi,
    ) -> phoenix_config::ProviderConfig {
        phoenix_config::ProviderConfig {
            id: id.into(),
            kind,
            wire_api,
            ..Default::default()
        }
    }

    fn native_adapter(
        id: &str,
        kind: ProviderKind,
        wire_api: phoenix_config::WireApi,
    ) -> crate::adapters::ProviderAdapter {
        crate::adapters::ProviderAdapter::new(crate::adapters::AdapterConfig::from_parts(
            id,
            kind,
            wire_api,
            "http://127.0.0.1:9",
            phoenix_security::Secret::new(""),
            1_000,
            0,
            std::collections::HashMap::new(),
        ))
        .expect("the native adapter builds without a network")
    }

    /// Every field the adapter actually claims must be advertised verbatim;
    /// `not_verified` on the adapter side is "no claim", so the registry may
    /// keep model-specific curation there.
    fn assert_claims_match(model: &str, advertised: &Capabilities, declared: &Capabilities) {
        let advertised = serde_json::to_value(advertised).expect("the advertised set serializes");
        let declared = serde_json::to_value(declared).expect("the declared set serializes");
        for (field, state) in declared.as_object().expect("a capability object") {
            let authoritative = matches!(state.as_str(), Some("supported" | "unsupported"));
            if authoritative {
                assert_eq!(
                    advertised.get(field).and_then(|value| value.as_str()),
                    state.as_str(),
                    "model `{model}`: registry and adapter disagree on {field}"
                );
            }
        }
    }

    #[test]
    fn every_native_adapter_matches_the_registry_it_serves() {
        let cases = [
            (
                "openai",
                "gpt-4o",
                ProviderKind::OpenAiCompatible,
                phoenix_config::WireApi::ChatCompletions,
            ),
            (
                "openai",
                "gpt-4o",
                ProviderKind::OpenAiCompatible,
                phoenix_config::WireApi::Responses,
            ),
            (
                "anthropic",
                "claude-sonnet-4-5",
                ProviderKind::Anthropic,
                phoenix_config::WireApi::ChatCompletions,
            ),
            (
                "google",
                "gemini-2.0-flash",
                ProviderKind::Gemini,
                phoenix_config::WireApi::ChatCompletions,
            ),
            (
                "ollama",
                "llama3.1",
                ProviderKind::Ollama,
                phoenix_config::WireApi::ChatCompletions,
            ),
        ];
        for (provider_id, upstream, kind, wire_api) in cases {
            let models = vec![mc("model", provider_id, upstream)];
            let providers = vec![provider(provider_id, kind, wire_api)];
            let registry = ModelRegistry::build(&models, &providers);
            let adapter = native_adapter(provider_id, kind, wire_api);
            if let Err(mismatch) = registry.verify_adapter(&adapter) {
                panic!("{provider_id}/{upstream} ({kind:?}, {wire_api:?}): {mismatch}");
            }
            let descriptor = registry.get("model").expect("the model is registered");
            assert_claims_match(
                &descriptor.id,
                &descriptor.capabilities,
                &adapter.capabilities(),
            );
        }
    }

    #[test]
    fn gemini_streaming_is_advertised_as_unsupported() {
        let models = vec![mc("gemini", "google", "gemini-2.0-flash")];
        let native = vec![provider(
            "google",
            ProviderKind::Gemini,
            phoenix_config::WireApi::ChatCompletions,
        )];
        let registry = ModelRegistry::build(&models, &native);
        let descriptor = registry.get("gemini").expect("the model is registered");
        assert_eq!(
            descriptor.capabilities.streaming,
            CapabilityState::Unsupported,
            "the native Gemini adapter has no streaming path"
        );

        // The same provider family over an OpenAI-compatible transport can
        // stream: the claim is per adapter, never provider-wide.
        let compatible = vec![provider(
            "google",
            ProviderKind::OpenAiCompatible,
            phoenix_config::WireApi::ChatCompletions,
        )];
        let registry = ModelRegistry::build(&models, &compatible);
        let descriptor = registry.get("gemini").expect("the model is registered");
        assert_eq!(
            descriptor.capabilities.streaming,
            CapabilityState::Supported
        );
    }

    #[test]
    fn adapter_evidence_narrows_even_a_configured_streaming_claim() {
        let mut model = mc("gemini", "google", "gemini-2.0-flash");
        model.capabilities = Some(Capabilities {
            streaming: CapabilityState::Supported,
            ..Capabilities::default()
        });
        let providers = vec![provider(
            "google",
            ProviderKind::Gemini,
            phoenix_config::WireApi::ChatCompletions,
        )];
        let registry = ModelRegistry::build(&[model], &providers);
        assert_eq!(
            registry
                .get("gemini")
                .expect("the model is registered")
                .capabilities
                .streaming,
            CapabilityState::Unsupported,
            "a configured claim cannot outlive the adapter that refuses it"
        );
    }

    #[test]
    fn a_configured_image_claim_cannot_outlive_an_adapter_that_drops_images() {
        let mut model = mc("claude", "anthropic", "claude-sonnet-4-5");
        model.capabilities = Some(Capabilities {
            image_input: CapabilityState::Supported,
            ..Capabilities::default()
        });
        let providers = vec![provider(
            "anthropic",
            ProviderKind::Anthropic,
            phoenix_config::WireApi::ChatCompletions,
        )];
        let registry = ModelRegistry::build(&[model], &providers);
        let descriptor = registry.get("claude").expect("the model is registered");
        assert_eq!(
            descriptor.capabilities.image_input,
            CapabilityState::Unsupported,
            "the anthropic adapter drops images, so a configured claim cannot stand"
        );
        let mut message = phoenix_core::Message::user("what is this?");
        message.parts.push(phoenix_core::ContentPart::Image {
            media_type: "image/png".into(),
            url: Some("https://example.com/a.png".into()),
            data_base64: None,
        });
        let request = crate::types::ChatRequest::new("claude", vec![message]);
        let error = crate::capabilities::enforce(descriptor, &request, true)
            .expect_err("an image request must be refused");
        assert!(matches!(
            error,
            phoenix_core::PhoenixError::UnsupportedCapability { .. }
        ));
    }

    #[test]
    fn configured_capabilities_are_never_widened_by_the_adapter() {
        // Strict mode enforces the operator's unverified claim; transport
        // evidence must not silently promote it.
        let mut model = mc("gpt", "openai", "gpt-4o");
        model.capabilities = Some(Capabilities::default());
        let providers = vec![provider(
            "openai",
            ProviderKind::OpenAiCompatible,
            phoenix_config::WireApi::ChatCompletions,
        )];
        let registry = ModelRegistry::build(&[model], &providers);
        let advertised = &registry
            .get("gpt")
            .expect("the model is registered")
            .capabilities;
        assert_eq!(advertised.tool_calling, CapabilityState::NotVerified);
        assert_eq!(advertised.structured_output, CapabilityState::NotVerified);
    }

    #[test]
    fn model_specific_curation_survives_the_adapter_evidence() {
        // The adapter makes no reasoning claim, so the curated per-model
        // value decides.
        let openai = ModelRegistry::build(
            &[mc("gpt", "openai", "gpt-4o")],
            &[provider(
                "openai",
                ProviderKind::OpenAiCompatible,
                phoenix_config::WireApi::ChatCompletions,
            )],
        );
        assert_eq!(
            openai
                .get("gpt")
                .expect("the model is registered")
                .capabilities
                .reasoning,
            CapabilityState::Unsupported
        );

        let anthropic = ModelRegistry::build(
            &[mc("claude", "anthropic", "claude-sonnet-4-5")],
            &[provider(
                "anthropic",
                ProviderKind::Anthropic,
                phoenix_config::WireApi::ChatCompletions,
            )],
        );
        assert_eq!(
            anthropic
                .get("claude")
                .expect("the model is registered")
                .capabilities
                .reasoning,
            CapabilityState::Supported
        );
    }

    struct ContradictingAdapter {
        id: String,
        capabilities: Capabilities,
    }

    #[async_trait::async_trait]
    impl ChatProvider for ContradictingAdapter {
        fn id(&self) -> &str {
            &self.id
        }

        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }

        fn capabilities(&self) -> Capabilities {
            self.capabilities.clone()
        }

        async fn complete(
            &self,
            _request: &crate::types::ChatRequest,
        ) -> phoenix_core::Result<crate::types::ChatResponse> {
            Err(phoenix_core::PhoenixError::provider(
                &self.id,
                "test double",
            ))
        }

        async fn stream(
            &self,
            _request: crate::types::ChatRequest,
        ) -> phoenix_core::Result<crate::types::ChatStream> {
            Err(phoenix_core::PhoenixError::provider(
                &self.id,
                "test double",
            ))
        }

        async fn list_models(&self) -> phoenix_core::Result<Vec<crate::types::UpstreamModel>> {
            Ok(Vec::new())
        }

        async fn embeddings(
            &self,
            _model: &str,
            _texts: &[String],
        ) -> phoenix_core::Result<Vec<Vec<f32>>> {
            Err(phoenix_core::PhoenixError::provider(
                &self.id,
                "test double",
            ))
        }
    }

    #[test]
    fn a_contradictory_adapter_registration_is_rejected() {
        let models = vec![mc("gpt", "openai", "gpt-4o")];
        let providers = vec![provider(
            "openai",
            ProviderKind::OpenAiCompatible,
            phoenix_config::WireApi::ChatCompletions,
        )];
        let registry = ModelRegistry::build(&models, &providers);
        let advertised = registry
            .get("gpt")
            .expect("the model is registered")
            .capabilities
            .clone();
        let mut declared = advertised.clone();
        declared.streaming = CapabilityState::Unsupported;
        let adapter = ContradictingAdapter {
            id: "openai".into(),
            capabilities: declared,
        };
        let mismatch = registry
            .verify_adapter(&adapter)
            .expect_err("the contradictory registration is rejected");
        assert_eq!(mismatch.model_id, "gpt");
        assert_eq!(mismatch.provider_id, "openai");
        assert_eq!(mismatch.capability, "streaming");
        assert_eq!(mismatch.registry, CapabilityState::Supported);
        assert_eq!(mismatch.adapter, CapabilityState::Unsupported);
        let message = mismatch.to_string();
        for needle in ["openai", "streaming", "supported", "unsupported"] {
            assert!(message.contains(needle), "{message}");
        }
    }
}
