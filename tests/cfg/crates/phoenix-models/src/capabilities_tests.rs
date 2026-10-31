// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\capabilities.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::{Capabilities, ProviderKind};
    use serde_json::json;

    fn model() -> ModelDescriptor {
        ModelDescriptor {
            id: "test".into(),
            provider: "test".into(),
            kind: ProviderKind::OpenAiCompatible,
            upstream_model: "test".into(),
            display_name: "Test".into(),
            context_window: Some(10_000),
            max_output_tokens: Some(1_000),
            capabilities: Capabilities {
                tool_calling: CapabilityState::Supported,
                structured_output: CapabilityState::Supported,
                image_input: CapabilityState::Supported,
                ..Default::default()
            },
            capability_source: phoenix_core::CapabilitySource::Configured,
            pricing: Default::default(),
            tags: Vec::new(),
            fallbacks: Vec::new(),
            fallback_mode: phoenix_core::FallbackMode::Disabled,
        }
