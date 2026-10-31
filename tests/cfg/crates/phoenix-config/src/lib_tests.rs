// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-config\src\lib.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn shared_frontend_provider_catalog_defaults_to_alpha_metadata_and_allows_override() {
        let config = Config::default();
        let bundled = config.model_catalog().unwrap();
        assert!(bundled.len() >= 15);
        assert!(bundled.iter().any(|provider| provider.id == "openrouter"));
        assert!(bundled.iter().any(|provider| provider.id == "custom"));

        let mut configured = Config::default();
        configured.model_catalog = vec![ModelCatalogProvider {
            id: "private-gateway".into(),
            name: "Private Gateway".into(),
            category: "custom".into(),
            key_env: None,
            portal_url: String::new(),
            free_tier_note: String::new(),
            base_url: Some("https://gateway.example/v1".into()),
            default_use: None,
            models: Vec::new(),
        }];
        assert_eq!(configured.model_catalog().unwrap()[0].id, "private-gateway");
    }

    #[test]
    fn shared_frontend_provider_catalog_rejects_duplicate_and_unbounded_entries() {
        let mut config = Config::default();
        let entry = ModelCatalogProvider {
            id: "duplicate".into(),
            name: "Duplicate".into(),
            category: "custom".into(),
            key_env: None,
            portal_url: String::new(),
            free_tier_note: String::new(),
            base_url: None,
            default_use: None,
            models: Vec::new(),
        };
        config.model_catalog = vec![entry.clone(), entry];
        assert!(config.model_catalog().is_err());
    }

    #[test]
    fn peer_github_config_is_opt_in_and_rejects_unsafe_targets() {
        let mut config = Config::default();
        assert!(!config.peer_network.enabled);
        assert!(!config.peer_network.mdns_enabled);
        assert!(config.peer_network.github.repo.is_none());
        assert!(config.validate().is_empty());

        config.peer_network.github.repo = Some("phoenix-network/peer-cards".into());
        config.peer_network.github.token = Some(Secret::new("test-token"));
        assert!(config.validate().is_empty());

        config.peer_network.pairing_throttle.max_attempts_per_identity = 0;
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "peer_network.pairing_throttle.max_attempts_per_identity"));
        config.peer_network.pairing_throttle.max_attempts_per_identity = 5;

        config.peer_network.github.directory = "../private".into();
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "peer_network.github.directory"));
        config.peer_network.github.directory = ".alpha-network/peers".into();
        config.peer_network.github.branch = "release/../main".into();
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "peer_network.github.branch"));
    }

    #[test]
    fn peer_network_mdns_field_is_backward_compatible_and_opt_in() {
        let mut config = Config::default();
        config.peer_network.enabled = true;
        config.peer_network.mdns_enabled = true;
        assert!(config.validate().is_empty());
        let decoded: PeerNetworkConfig = toml::from_str("enabled = true").unwrap();
        assert!(decoded.enabled);
        assert!(!decoded.mdns_enabled);
    }

    #[test]
    fn realtime_voice_policy_has_bounded_defaults_and_rejects_invalid_limits() {
        let mut config = Config::default();
        assert_eq!(config.tools.realtime_voice.sample_rate, 16_000);
        assert_eq!(config.tools.realtime_voice.frame_ms, 20);
        assert!(config.validate().is_empty());

        config.tools.realtime_voice.sample_rate = 8_000;
        assert!(config.validate().is_empty());

        config.tools.realtime_voice.max_sessions = 0;
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "tools.realtime_voice"));
    }

    #[test]
    fn batch_result_storage_limits_have_safe_defaults_and_validation() {
        let mut config = Config::default();
        assert_eq!(config.delegation.batch_max_result_chars, 100_000);
        assert_eq!(config.delegation.batch_result_preview_chars, 2_000);
        assert_eq!(config.delegation.batch_max_attempts, 3);
        assert!(config.validate().is_empty());

        config.delegation.batch_max_result_chars = 500;
        config.delegation.batch_result_preview_chars = 2_000;
        let errors = config.validate();
        assert!(errors
            .iter()
            .any(|error| error.path == "delegation.batch_max_result_chars"));
        assert!(errors
            .iter()
            .any(|error| error.path == "delegation.batch_result_preview_chars"));

        config.delegation.batch_max_attempts = 11;
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "delegation.batch_max_attempts"));
    }

    #[test]
    fn per_type_memory_retention_rejects_unknown_names_and_excessive_lifetimes() {
        let mut config = Config::default();
        config.memory.type_retention_days.insert("episodic".into(), 180);
        assert!(config.validate().is_empty());

        config.memory.type_retention_days.insert("episode".into(), 30);
        config.memory.type_retention_days.insert("semantic".into(), 36_501);
        let errors = config.validate();
        assert!(errors.iter().any(|error| {
            error.path == "memory.type_retention_days.episode"
        }));
        assert!(errors.iter().any(|error| {
            error.path == "memory.type_retention_days.semantic"
        }));
    }

    #[test]
    fn memory_config_without_type_overrides_keeps_legacy_retention_behavior() {
        let config: MemoryConfig = toml::from_str("retention_days = 90").unwrap();
        assert_eq!(config.retention_days, 90);
        assert!(config.type_retention_days.is_empty());
    }

    #[test]
    fn per_type_capture_and_retrieval_reject_unknown_memory_names() {
        let mut config = Config::default();
        config
            .memory
            .type_capture_enabled
            .insert("episodic".into(), false);
        config
            .memory
            .type_retrieval_enabled
            .insert("semantic".into(), false);
        assert!(config.validate().is_empty());

        config
            .memory
            .type_capture_enabled
            .insert("episode".into(), false);
        config
            .memory
            .type_retrieval_enabled
            .insert("semantic_memory".into(), false);
        let errors = config.validate();
        assert!(errors.iter().any(|error| {
            error.path == "memory.type_capture_enabled.episode"
        }));
        assert!(errors.iter().any(|error| {
            error.path == "memory.type_retrieval_enabled.semantic_memory"
        }));
    }

    #[test]
    fn an_unrecognised_permission_mode_is_a_configuration_error() {
        let mut config = Config::default();
        config.permissions.default_mode = Some("something_new".into());
        // A name the trust layer does not know is refused rather than silently
        // falling back to the conservative mode.
        let errors = config.validate();
        assert!(
            errors
                .iter()
                .any(|error| error.path == "permissions.default_mode"),
            "the mode was not refused: {errors:?}"
        );
    }

    #[test]
    fn a_widening_mode_is_read_but_not_honoured() {
        let mut config = Config::default();
        config.permissions.default_mode = Some("bypassPermissions".into());
        // The name is valid, so the posture is not a configuration error; it is simply
        // not honoured, because a settings file may not widen what the rules allow.
        assert!(
            !config
                .validate()
                .iter()
                .any(|error| error.path == "permissions.default_mode"),
            "a widening mode must not be a configuration error"
        );
        assert_eq!(
            config.permissions_default_mode_request(),
            Some(phoenix_trust::SessionMode::BypassPermissions)
        );
        assert_eq!(config.permissions_default_mode(), None);
    }

    #[test]
    fn an_unrecognised_inbound_policy_is_a_configuration_error() {
        let mut config = Config::default();
        config.messaging.cross_session_inbound = "maybe".into();
        let errors = config.validate();
        assert!(
            errors
                .iter()
                .any(|error| error.path == "messaging.cross_session_inbound"),
            "the policy was not refused: {errors:?}"
        );
    }

    #[test]
    fn the_messaging_policy_reads_the_configuration() {
        let mut config = Config::default();
        config.messaging.cross_session_inbound = "ask".into();
        config.messaging.isolate_peer_machines = true;
        config.messaging.dialog_expiry_minutes = Some(9);
        let policy = config.messaging_policy();
        assert_eq!(policy.inbound, phoenix_trust::InboundPolicy::Ask);
        assert!(policy.isolate_peer_machines);
        assert_eq!(policy.expiry_seconds(), 540);
    }

    #[test]
    fn the_context_archive_section_parses_and_defaults_to_the_same_values() {
        let raw = r#"
            [agent.context_archive]
            window_span = 10
            max_windows = 5
            lineage_windows = 3
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        let archive = &config.agent.context_archive;
        assert_eq!(archive.window_span, 10);
        assert_eq!(archive.max_windows, 5);
        assert_eq!(archive.lineage_windows, 3);
        // The settings the file did not name keep their defaults.
        assert!(archive.enabled);
        assert!(archive.retrieve_enabled);
    }

    #[test]
    fn the_context_archive_defaults_are_bounded() {
        let archive = Config::default().agent.context_archive;
        assert!(archive.enabled);
        assert!(archive.retrieve_enabled);
        assert!(archive.window_span > 0);
        assert!(archive.max_windows > 0);
        // The lineage cannot name more windows than the archive keeps.
        assert!(archive.lineage_windows <= archive.max_windows);
    }

    #[test]
    fn the_evolution_section_uses_the_same_defaults_as_a_missing_section() {
        let raw = r#"
            [[providers]]
            id = "openai"
            kind = "open_ai_compatible"
            base_url = "https://api.openai.com/v1"
            api_key = "phoenix-test-api-key"
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        let defaults = Config::default();
        assert_eq!(config.evolution.iterations, defaults.evolution.iterations);
        assert_eq!(
            config.evolution.population_size,
            defaults.evolution.population_size
        );
        assert_eq!(config.evolution.max_skill_size, 15_000);
        assert_eq!(config.evolution.max_tool_desc_size, 500);
        assert_eq!(config.evolution.max_growth, 0.2);
        assert_eq!(config.evolution.eval_dataset_size, 20);
        assert!(config.evolution.require_approval);
        assert!(!config.evolution.allow_session_history);
        // The default configuration is valid.
        assert!(config.validate().is_empty());
    }

    #[test]
    fn the_evolution_section_is_read_from_the_configuration_file() {
        let raw = r#"
            [[providers]]
            id = "openai"
            kind = "open_ai_compatible"
            base_url = "https://api.openai.com/v1"
            api_key = "phoenix-test-api-key"

            [evolution]
            iterations = 3
            population_size = 2
            eval_model = "default-chat"
            max_growth = 0.5
            require_approval = false
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        assert_eq!(config.evolution.iterations, 3);
        assert_eq!(config.evolution.population_size, 2);
        assert_eq!(config.evolution.eval_model, "default-chat");
        assert_eq!(config.evolution.max_growth, 0.5);
        assert!(!config.evolution.require_approval);
        assert!(config.validate().is_empty());
    }

    #[test]
    fn an_unusable_evolution_configuration_is_refused() {
        let cases: &[(&str, &str)] = &[
            ("iterations = 0\n", "evolution.iterations"),
            ("population_size = 0\n", "evolution.population_size"),
            ("max_growth = 2.0\n", "evolution.max_growth"),
            ("max_skill_size = 0\n", "evolution.max_skill_size"),
            ("eval_dataset_size = 0\n", "evolution.eval_dataset_size"),
            ("max_concurrent_jobs = 0\n", "evolution.max_concurrent_jobs"),
            ("max_regression = -1.0\n", "evolution.max_regression"),
            (
                "train_ratio = 0.5\nval_ratio = 0.5\nholdout_ratio = 0.5\n",
                "evolution.holdout_ratio",
            ),
        ];
        for (section, expected_path) in cases {
            let raw = format!(
                "[[providers]]\nid = \"openai\"\nkind = \"open_ai_compatible\"\n\
                 base_url = \"https://api.openai.com/v1\"\napi_key = \"test\"\n\
                 \n[evolution]\n{section}"
            );
            let config: Config = toml::from_str(&raw).unwrap();
            let errors = config.validate();
            assert!(
                errors.iter().any(|error| error.path == *expected_path),
                "expected an error on {expected_path}, got {errors:?}"
            );
        }
