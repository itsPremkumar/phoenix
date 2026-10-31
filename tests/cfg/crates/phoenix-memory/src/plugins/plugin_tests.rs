// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-memory\src\plugins\plugin.rs
// original inline module name: tests

    use std::sync::Arc;

    use phoenix_plugins::{PhoenixPlugin, PluginActivation, PluginHost, PluginSet};

    use super::*;

    #[tokio::test]
    async fn mounts_all_memory_facets_from_one_shared_service() {
        let directory = tempfile::tempdir().unwrap();
        let store = Arc::new(
            phoenix_storage::Store::new(&directory.path().join("memory-plugin.db")).unwrap(),
        );
        let service = MemoryService::new(store);
        let plugin = Arc::new(MemoryPlugin::new(service));
        let mut plugins = PluginSet::new();
        plugins.register(plugin).unwrap();

        let mut activation = PluginActivation::default();
        activation.grants.insert("services.register".into());
        plugins.configure(MemoryPlugin::ID, activation).unwrap();
        let mut host = PluginHost::new();
        plugins.mount(&mut host).await.unwrap();

        assert!(host
            .service::<MemoryService>(MemoryPlugin::SERVICE)
            .is_ok());
        assert!(host
            .service::<HybridRetriever>(MemoryPlugin::RETRIEVER_SERVICE)
            .is_ok());
        assert!(host
            .service::<ContextAssembler>(MemoryPlugin::CONTEXT_SERVICE)
            .is_ok());
        assert!(host
            .service::<ConsolidationService>(MemoryPlugin::CONSOLIDATION_SERVICE)
            .is_ok());
        assert!(host
            .service::<PreferenceService>(MemoryPlugin::PREFERENCE_SERVICE)
            .is_ok());

        host.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn built_in_memory_plugins_mount_specialist_systems_over_the_same_host() {
        let directory = tempfile::tempdir().unwrap();
        let store = Arc::new(
            phoenix_storage::Store::new(&directory.path().join("memory-family.db")).unwrap(),
        );
        let service = MemoryService::new(store);
        let plugins = MemoryPlugin::builtin_plugins(service).unwrap();
        let mut plugin_set = PluginSet::new();
        for plugin in plugins {
            let mut activation = PluginActivation::default();
            activation.grants.insert("services.register".into());
            let plugin_id = plugin.manifest().id;
            plugin_set.register(plugin).unwrap();
            plugin_set
                .configure(&plugin_id, activation)
                .unwrap();
        }

        let mut host = PluginHost::new();
        plugin_set.mount(&mut host).await.unwrap();
        assert!(host
            .service::<crate::EpistemicService>("phoenix.memory.epistemic")
            .is_ok());
        assert!(host
            .service::<crate::ConsensusService>("phoenix.memory.consensus")
            .is_ok());
        assert!(host
            .service::<crate::ConsequenceSimulator>("phoenix.memory.consequence")
            .is_ok());
        assert!(host
            .service::<crate::ClaimGrounder>("phoenix.memory.grounding")
            .is_ok());
        assert!(host
            .service::<crate::Sentinel>("phoenix.memory.repair")
            .is_ok());
        assert!(host
            .service::<crate::SummaryService>("phoenix.memory.summarization")
            .is_ok());
        assert!(host
            .service::<MemoryHealthService>("phoenix.memory.health")
            .is_ok());
        assert!(host
            .service::<MemoryBackupService>("phoenix.memory.backup")
            .is_ok());
        assert!(host
            .service::<MemoryBenchmarkService>("phoenix.memory.benchmark")
            .is_ok());
        assert!(host
            .service::<MemoryDecayService>("phoenix.memory.decay")
            .is_ok());
        assert!(host
            .service::<FailureRecoveryService>(FAILURE_RECOVERY_SERVICE)
            .is_ok());
        assert!(host
            .service::<HybridRetriever>(MemoryPlugin::RETRIEVAL_SERVICE)
            .is_ok());
        assert!(host
            .service::<ContextAssembler>(MemoryPlugin::CONTEXT_ASSEMBLER_SERVICE)
            .is_ok());
        assert!(host
            .service::<ConsolidationService>(MemoryPlugin::CONSOLIDATION_ENGINE_SERVICE)
            .is_ok());
        assert!(host
            .service::<PreferenceService>(MemoryPlugin::PREFERENCES_SERVICE)
            .is_ok());
        let retrieval = host
            .service::<HybridRetriever>(MemoryPlugin::RETRIEVAL_SERVICE)
            .unwrap();
        assert_eq!(retrieval.reranker_id(), None);
        let registry = host
            .service::<MemoryRerankerRegistry>(MEMORY_RERANKER_REGISTRY_SERVICE)
            .unwrap();
        assert!(registry.active_ids().contains(&TRUST_RERANKER_PLUGIN.to_string()));
        host.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn retrieval_plugin_selects_a_named_reranker_from_settings() {
        let directory = tempfile::tempdir().unwrap();
        let store = Arc::new(
            phoenix_storage::Store::new(&directory.path().join("memory-reranker.db")).unwrap(),
        );
        let plugins = MemoryPlugin::builtin_plugins(MemoryService::new(store)).unwrap();
        let mut plugin_set = PluginSet::new();
        for plugin in plugins {
            let id = plugin.manifest().id;
            let mut activation = PluginActivation::default();
            activation.grants.insert("services.register".into());
            if id == MemoryPlugin::RETRIEVAL_PLUGIN {
                activation.settings = serde_json::json!({"reranker": TRUST_RERANKER_PLUGIN});
            }
            plugin_set.register(plugin).unwrap();
            plugin_set.configure(&id, activation).unwrap();
