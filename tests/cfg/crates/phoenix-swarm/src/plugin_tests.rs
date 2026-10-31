// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-swarm\src\plugin.rs
// original inline module name: tests

    use super::*;
    use crate::storage::MemorySwarmStore;

    #[tokio::test]
    async fn health_check_reads_the_configured_store_without_mutating_history() {
        let store = Arc::new(MemorySwarmStore::new());
        let plugin = SwarmPlugin::new(store.clone());

        plugin.health_check().await.unwrap();
        assert_eq!(store.next_event_seq().await.unwrap(), 0);
    }

    #[test]
    fn settings_are_backward_compatible_validated_and_storage_neutral() {
        let defaults = SwarmPluginSettings::from_value(&Value::Object(Default::default())).unwrap();
        assert_eq!(defaults.worker_capacity, SwarmConfig::default().worker_capacity);
        assert!(defaults.runtime_config().enable_surrealdb);
        assert!(defaults.runtime_config().surrealdb_endpoint.is_none());
        assert!(SwarmPluginSettings::from_value(&serde_json::json!({ "replay_batch": 0 })).is_err());
        assert!(SwarmPluginSettings::from_value(&serde_json::json!({ "operator_token": "secret" })).is_err());
    }
