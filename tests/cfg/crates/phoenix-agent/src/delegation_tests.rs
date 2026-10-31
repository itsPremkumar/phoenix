// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\delegation.rs
// original inline module name: tests

    use super::*;

    fn config() -> DelegationConfig {
        DelegationConfig::default()
    }

    fn task(goal: &str) -> DelegationTaskInput {
        DelegationTaskInput {
            goal: goal.into(),
            context: String::new(),
            index: 0,
            parameters: BTreeMap::new(),
        }
    }

    #[test]
    fn service_tier_words_parse_exactly() {
        assert_eq!(ServiceTier::parse("fast").unwrap(), Some(ServiceTier::Priority));
        assert_eq!(
            ServiceTier::parse("priority").unwrap(),
            Some(ServiceTier::Priority)
        );
        assert_eq!(ServiceTier::parse("on").unwrap(), Some(ServiceTier::Priority));
        assert_eq!(
            ServiceTier::parse("ultrafast").unwrap(),
            Some(ServiceTier::UltraFast)
        );
        assert_eq!(ServiceTier::parse("").unwrap(), None);
        assert_eq!(ServiceTier::parse("normal").unwrap(), None);
        assert!(ServiceTier::parse("auto").is_err());
        assert_eq!(
            ServiceTier::parse("turbo").unwrap_err(),
            "Unknown service_tier 'turbo'. Use normal, fast, or ultrafast."
        );
        assert_eq!(ServiceTier::word(Some(ServiceTier::Priority)), "fast");
        assert_eq!(ServiceTier::word(None), "normal");
    }

    #[test]
    fn provider_parameter_values_are_checked_against_declared_types_and_bounds() {
        let schema = json!({
            "type": "string",
            "enum": ["shallow", "deep"],
            "minLength": 4,
            "maxLength": 8
        });
        assert!(validate_provider_parameter("depth", &json!("deep"), &schema).is_none());
        assert!(validate_provider_parameter("depth", &json!("wide"), &schema).is_some());
        assert!(validate_provider_parameter("depth", &json!(42), &schema).is_some());
    }

    struct SchemaBackend(BTreeMap<String, Value>);

    impl DelegationProvider for SchemaBackend {
        fn name(&self) -> &str {
            "schema_test"
        }

        fn task_parameters(
            &self,
            _settings: Option<&toml_deps::Settings>,
        ) -> Result<BTreeMap<String, Value>, DelegationRouteError> {
            Ok(self.0.clone())
        }

        fn route_task(
            &self,
            _task: &DelegationTaskInput,
            _config: &DelegationConfig,
        ) -> Result<DelegationRoute, DelegationRouteError> {
            Ok(DelegationRoute::default())
        }
    }

    #[test]
    fn provider_schema_rejects_constraints_the_runtime_does_not_validate() {
        let unsupported = SchemaBackend(BTreeMap::from([(
            "depth".into(),
            json!({"type":"string","pattern":"^(shallow|deep)$"}),
        )]));
        let error = declared_parameters(&unsupported, &config()).unwrap_err();
        assert!(error.to_string().contains("unsupported schema keyword 'pattern'"));

        let malformed_enum = SchemaBackend(BTreeMap::from([(
            "depth".into(),
            json!({"type":"string","enum":["deep",42]}),
        )]));
        let error = declared_parameters(&malformed_enum, &config()).unwrap_err();
        assert!(error.to_string().contains("invalid enum values"));
    }

    #[test]
    fn the_default_backend_routes_on_the_configured_model() {
        let mut config = config();
        config.model = Some("gpt-4o-mini".into());
        config.provider = Some("openai-compatible".into());
        let (routes, error) = resolve_task_routes(&[task("summarise the diff")], &config, None);
        assert!(error.is_none());
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].route.model.as_deref(), Some("gpt-4o-mini"));
        assert_eq!(
            routes[0].route.provider.as_deref(),
            Some("openai-compatible")
        );
        // The default backend with no label reports nothing.
        assert!(routes[0].route.report().is_none());
    }

    #[test]
    fn an_unknown_backend_fails_closed() {
        let mut config = config();
        config.backend = "missing-backend".into();
        let (routes, error) = resolve_task_routes(&[task("anything")], &config, None);
        assert!(routes.is_empty());
        let error = error.expect("the whole call fails");
        assert!(
            error.contains("Delegation backend 'missing-backend' is not installed"),
            "{error}"
        );
        assert!(error.contains("No subagent was started."), "{error}");
    }

    #[test]
    fn a_pinned_backend_wins_over_the_configured_one() {
        // Pin the default while the config names a broken backend: the session keeps
        // routing on the backend its tools were built from.
        let mut config = config();
        config.backend = "missing-backend".into();
        let (routes, error) = resolve_task_routes(&[task("x")], &config, Some(DEFAULT_BACKEND));
        assert!(error.is_none());
        assert_eq!(routes[0].route.backend, DEFAULT_BACKEND);
    }

    struct RefusingBackend;

    struct PluginLifecycleBackend;

    impl DelegationProvider for PluginLifecycleBackend {
        fn name(&self) -> &str {
            "plugin_lifecycle_test"
        }

        fn route_task(
            &self,
            _task: &DelegationTaskInput,
            _config: &DelegationConfig,
        ) -> Result<DelegationRoute, DelegationRouteError> {
            Ok(DelegationRoute {
                backend: "plugin_lifecycle_test".into(),
                ..Default::default()
            })
        }
