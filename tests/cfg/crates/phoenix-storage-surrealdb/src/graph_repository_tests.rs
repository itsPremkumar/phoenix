// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-storage-surrealdb\src\graph_repository.rs
// original inline module name: tests

    use super::*;

    #[tokio::test]
    async fn entities_and_relations_round_trip() {
        let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
        let repository = SurrealGraphRepository::from_engine(engine);
        let scope = GraphScope {
            owner_id: "tester".into(),
            workspace: "default".into(),
        };
        let now = Datetime::now();

        let entity = GraphEntityRow {
            id: RecordId::new(GRAPH_ENTITY_TABLE, "e1"),
            entity_id: "e1".into(),
            owner_id: scope.owner_id.clone(),
            workspace: scope.workspace.clone(),
            name: "Phoenix".into(),
            normalized_name: "phoenix".into(),
            entity_type: "project".into(),
            description: "The Rust rebuild".into(),
            source_chunk_ids: vec!["c1".into()],
            source_count: 1,
            degree: 0,
            pagerank: 0.0,
            community_id: None,
            valid_from: None,
            valid_to: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        repository
            .upsert_entity(entity.clone(), None, None)
            .await
            .expect("entity upserts");

        let found = repository
            .find_entity(&scope, "phoenix")
            .await
            .expect("find runs");
        assert_eq!(found.expect("entity exists").entity_id, "e1");

        let stats = repository.stats(&scope).await.expect("stats run");
        assert_eq!(stats.entities, 1);
    }
