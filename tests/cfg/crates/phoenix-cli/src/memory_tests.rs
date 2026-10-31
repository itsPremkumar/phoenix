// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\memory.rs
// original inline module name: tests

    use super::*;

    #[tokio::test]
    async fn standalone_memory_host_resolves_specialists_over_the_shared_repository() {
        let directory = tempfile::tempdir().unwrap();
        let store = std::sync::Arc::new(
            phoenix_storage::Store::new(&directory.path().join("memory-cli-plugin.db")).unwrap(),
        );
        let memory = MemoryService::new(store);
        let config = Config::default();
        let mut host = open_memory_plugin_host(&config, &memory).await.unwrap();
        let hosted_memory = host
            .service::<MemoryService>(phoenix_memory::MemoryPlugin::SERVICE)
            .unwrap();

        assert!(std::sync::Arc::ptr_eq(
            &memory.repository(),
            &hosted_memory.repository()
        ));
        assert!(host
            .service::<phoenix_memory::EpistemicService>("phoenix.memory.epistemic")
            .is_ok());
        assert!(host
            .service::<phoenix_memory::MemoryBackupService>("phoenix.memory.backup")
            .is_ok());
        host.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn disabled_specialist_is_reported_instead_of_reconstructed() {
        let directory = tempfile::tempdir().unwrap();
        let store = std::sync::Arc::new(
            phoenix_storage::Store::new(&directory.path().join("memory-cli-disabled.db")).unwrap(),
        );
        let memory = MemoryService::new(store);
        let mut config = Config::default();
        config.plugins.insert(
            "phoenix.memory.epistemic".into(),
            PluginActivation {
                enabled: false,
                ..PluginActivation::default()
            },
        );
        let mut host = open_memory_plugin_host(&config, &memory).await.unwrap();
        assert!(plugin_service::<phoenix_memory::EpistemicService>(
            &host,
            "phoenix.memory.epistemic"
        )
        .is_err());
        assert!(host
            .service::<phoenix_memory::ConsensusService>("phoenix.memory.consensus")
            .is_ok());
        host.shutdown().await.unwrap();
    }
