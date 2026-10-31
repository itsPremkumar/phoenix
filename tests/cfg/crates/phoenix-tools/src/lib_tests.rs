// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\lib.rs
// original inline module name: tests

    use super::*;
    use async_trait::async_trait;
    use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
    use phoenix_plugins::{PhoenixPlugin, PluginActivation, PluginHost};
    use std::collections::{BTreeMap, BTreeSet};
    use tokio_util::sync::CancellationToken;

    #[test]
    fn tool_registry_reuses_the_configured_memory_service_instance() {
        let directory = tempfile::tempdir().unwrap();
        let store = phoenix_storage::Store::new(&directory.path().join("memory.db")).unwrap();
        let memory = Arc::new(phoenix_memory::MemoryService::new(Arc::new(store)));
        let config = ToolPolicyConfig {
            memory: Some(memory.clone()),
            ..ToolPolicyConfig::default()
        };

        let registry = ToolRegistry::plugin_host(&config).unwrap();
        let registered = registry.memory_service().expect("configured memory service");
        assert!(Arc::ptr_eq(&memory, &registered));
    }

    #[test]
    fn typed_runtime_services_are_shared_by_registry_clones_and_cannot_be_shadowed() {
        let registry = ToolRegistry::plugin_host(&ToolPolicyConfig::default()).unwrap();
        let service = Arc::new(String::from("host-owned service"));
        let registry = registry.with_runtime_service(service.clone()).unwrap();
        let resolved = registry
            .clone()
            .runtime_service::<String>()
            .expect("cloned registry should share runtime services");

        assert!(Arc::ptr_eq(&service, &resolved));
        assert!(registry
            .clone()
            .with_runtime_service(Arc::new(String::from("shadow")))
            .is_err());
        assert!(registry.runtime_service::<usize>().is_none());
    }

    #[test]
    fn unavailable_plugin_diagnostics_are_shared_with_registry_clones() {
        let registry = ToolRegistry::plugin_host(&ToolPolicyConfig::default())
            .unwrap()
            .with_unavailable_plugin("phoenix.memory.epistemic", "operator disabled it")
            .unwrap();
        assert_eq!(
            registry
                .clone()
                .unavailable_plugin_reason("phoenix.memory.epistemic")
                .as_deref(),
            Some("operator disabled it")
        );
    }

    struct BundleEchoTool;

    #[async_trait]
    impl PhoenixTool for BundleEchoTool {
        fn plugin_id(&self) -> &str {
            "phoenix.tools.test_bundle"
        }

        fn spec(&self) -> ToolSpec {
            ToolSpec::new(
                "bundle_echo",
                "A test bundle tool",
                json!({"type":"object"}),
                RiskLevel::ReadOnly,
            )
        }

        async fn execute(&self, _arguments: &Value) -> ToolOutput {
            ToolOutput::ok("bundle")
        }
