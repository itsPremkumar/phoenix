// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\registry.rs
// original inline module name: tests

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
