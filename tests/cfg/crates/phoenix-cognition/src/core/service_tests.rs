// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\core\service.rs
// original inline module name: memory_type_policy_tests

    use super::*;
    use phoenix_memory::{MemoryService, MemoryType, MemoryWrite, Provenance, ProvenanceSource};
    use phoenix_storage::MemoryRepository;
    use phoenix_storage_surrealdb::SurrealMemoryStore;

    #[tokio::test]
    async fn cognition_search_observes_type_policies_and_live_updates() {
        let engine = phoenix_storage_surrealdb::engine::SurrealEngine::open_in_memory()
            .await
            .unwrap();
        let repository = std::sync::Arc::new(SurrealMemoryStore::new(engine.clone()))
            .scoped_to("memory-policy-owner");
        let memory = MemoryService::with_repository(repository);
        memory
            .write(
                MemoryWrite::new(MemoryType::Semantic, "private semantic memory")
                    .in_scope("workspace")
                    .with_provenance(Provenance::single(ProvenanceSource::new("test"))),
            )
            .await
            .unwrap();
        memory
            .write(
                MemoryWrite::new(MemoryType::Event, "visible execution event")
                    .in_scope("workspace"),
            )
            .await
            .unwrap();

        let cognition = CognitionService::new(
            engine,
            phoenix_config::CognitionConfig::default(),
            OwnerScope {
                owner_id: "memory-policy-owner".into(),
                scope: "workspace".into(),
            },
            "agent-policy-test",
        )
        .with_memory_type_access_policies(
            BTreeMap::new(),
            BTreeMap::from([("semantic".into(), false)]),
        )
        .unwrap();
        let existing_plugin_view = cognition.clone();

        let filtered = existing_plugin_view
            .search_candidates_for_tools("memory", 10)
            .await
            .unwrap();
        assert!(!filtered.contains("private semantic memory"));
        assert!(filtered.contains("visible execution event"));

        cognition
            .update_memory_type_access_policies(BTreeMap::new(), BTreeMap::new())
            .unwrap();
        let refreshed = existing_plugin_view
            .search_candidates_for_tools("memory", 10)
            .await
            .unwrap();
        assert!(refreshed.contains("private semantic memory"));
    }
