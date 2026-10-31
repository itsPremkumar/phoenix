// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-letta\src\lib.rs
// original inline module name: tests

    use super::*;

    #[tokio::test]
    async fn stateful_agent_can_attach_to_an_already_open_surreal_connection() {
        let primary = SurrealEngine::open_in_memory().await.unwrap();
        let mut config = phoenix_config::Config::default();
        config.letta.enabled = true;

        let service = service_from_shared_db(&config, primary.db().clone())
            .await
            .unwrap()
            .expect("the enabled feature builds over the supplied connection");
        service.health_check().await.unwrap();
        primary.health_check().await.unwrap();

        let block = MemoryBlock {
            label: "shared-handle-check".into(),
            value: "written through the hosted service".into(),
            description: "test shared database identity".into(),
            limit: Some(256),
            read_only: false,
            version: 1,
            owner_id: "owner-a".into(),
            scope: "workspace".into(),
            metadata: None,
            created_at: now(),
            updated_at: now(),
        };
        service.blocks().put(&block).await.unwrap();
        let key = blocks::block_key(&block.owner_id, &block.scope, &block.label);
        let visible_from_primary: Option<serde_json::Value> = primary
            .db()
            .select(("memory_block", key))
            .await
            .unwrap();
        assert!(visible_from_primary.is_some());
    }

    #[test]
    fn the_default_memory_root_is_under_the_phoenix_home() {
        let root = default_memory_root();
        assert!(root.ends_with("memory"), "{root:?}");
    }

    #[test]
    fn there_are_seven_capabilities() {
        assert_eq!(Capability::all().len(), 7);
    }
