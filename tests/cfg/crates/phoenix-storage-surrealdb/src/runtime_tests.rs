// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-storage-surrealdb\src\runtime.rs
// original inline module name: tests

    use super::*;
    use phoenix_storage::{
        ExpertCatalogRow, ExpertRepository, MemoryRecordFilter, MemoryRow, NotificationRepository,
        OperationsRepository,
    };

    #[tokio::test]
    async fn surreal_expert_catalog_round_trips_ordered_configuration() {
        let repositories = SurrealRepositories::open_in_memory("local")
            .await
            .expect("repositories open over one in-memory database");
        let expert = ExpertCatalogRow {
            id: "security".into(),
            name: "Security Reviewer".into(),
            domain: "security".into(),
            strengths: vec!["audit".into(), "threat modeling".into()],
            priority: 100,
            enabled: true,
            ordinal: 3,
        };
        repositories.experts.upsert_expert(&expert).await.unwrap();
        assert_eq!(
            repositories.experts.list_experts().await.unwrap(),
            vec![expert]
        );
        assert!(repositories
            .experts
            .remove_expert("security")
            .await
            .unwrap());
        assert!(repositories
            .experts
            .list_experts()
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn surreal_expert_catalog_initializes_only_once_even_when_emptied() {
        let repositories = SurrealRepositories::open_in_memory("local")
            .await
            .expect("repositories open over one in-memory database");
        let default = ExpertCatalogRow {
            id: "compiler".into(),
            name: "Compiler Engineer".into(),
            domain: "compiler".into(),
            strengths: vec!["rust".into()],
            priority: 0,
            enabled: true,
            ordinal: 0,
        };
        repositories
            .experts
            .initialize_experts(&[default.clone()])
            .await
            .unwrap();
        assert_eq!(
            repositories.experts.list_experts().await.unwrap(),
            vec![default]
        );
        repositories
            .experts
            .remove_expert("compiler")
            .await
            .unwrap();
        repositories
            .experts
            .initialize_experts(&[default])
            .await
            .unwrap();
        assert!(repositories
            .experts
            .list_experts()
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn in_memory_composition_opens_one_schema_and_binds_memory_owner() {
        let repositories = SurrealRepositories::open_in_memory("owner-a")
            .await
            .expect("repositories open over one in-memory database");

        let records = repositories
            .memory
            .list_memory_records(&MemoryRecordFilter::default(), 10)
            .await
            .expect("owner-bound memory repository can query its schema");
        assert!(records.is_empty());

        // The native and generic memory interfaces intentionally share the same engine.
        let native = repositories
            .memory_store
            .list("owner-a", "default", 10)
            .await
            .expect("native memory interface can query the same schema");
        assert!(native.is_empty());

        // Assert the adapters remain usable through their backend-neutral contracts.
        let _runs: Arc<dyn RunRepository> = repositories.runs.clone();
        let _bots: Arc<dyn BotRepository> = repositories.bots.clone();
        let _tasks: Arc<dyn TaskRepository> = repositories.tasks.clone();
        let _usage: Arc<dyn UsageRepository> = repositories.usage.clone();
        let _notifications: Arc<dyn NotificationRepository> = repositories.notifications.clone();
        let _operations: Arc<dyn OperationsRepository> = repositories.operations.clone();
        let _peers: Arc<dyn PeerRepository> = repositories.peers.clone();
        let _identity: Arc<dyn IdentityRepository> = repositories.identity.clone();
    }

    #[tokio::test]
    async fn scoped_compositions_share_engine_but_isolate_owner_data() {
        let installation = SurrealRepositories::open_in_memory("bootstrap-owner")
            .await
            .expect("one installation database opens");
        let owner_a = installation.scoped_to("owner-a");
        let owner_b = installation.scoped_to("owner-b");

        let mut memory = MemoryRow::new(
            "owner-a-memory",
            "semantic",
            "default",
            "private owner a record",
        );
        memory.importance = 0.9;
        memory.salience = 0.8;
        owner_a
            .memory
            .insert_memory_record(&memory, "private owner a record")
            .await
            .expect("owner a can persist a memory record");

        assert_eq!(owner_a.engine.namespace(), owner_b.engine.namespace());
        assert_eq!(owner_a.engine.database(), owner_b.engine.database());
        assert!(Arc::ptr_eq(&installation.peers, &owner_a.peers));
        assert!(Arc::ptr_eq(&installation.peers, &owner_b.peers));
        assert_eq!(
            owner_a
                .memory
                .list_memory_records(&MemoryRecordFilter::default(), 10)
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(owner_b
            .memory
            .list_memory_records(&MemoryRecordFilter::default(), 10)
            .await
            .unwrap()
            .is_empty());
        assert!(Arc::ptr_eq(&installation.identity, &owner_a.identity));
    }

    #[tokio::test]
    async fn delegated_run_heartbeats_use_the_owner_scoped_primary_run_repository() {
        let repositories = SurrealRepositories::open_in_memory("heartbeat-owner")
            .await
            .expect("the primary SurrealDB repositories open");
        let thread = phoenix_core::ThreadId::new();
        repositories
            .conversations
            .create_thread(thread, Some("delegated run"), None)
            .await
            .expect("the run thread is owned by this repository");
        let run = phoenix_core::RunId::new();
        repositories
            .runs
            .create_run_with_parent(run, thread, "delegated task", None)
            .await
            .expect("the run is persisted in the primary run table");

        assert!(repositories
            .runs
            .append_agent_heartbeat(run, "delegated agent is still working")
            .await
            .expect("a heartbeat is persisted"));
        assert!(!repositories
            .runs
            .append_agent_heartbeat(run, "duplicate immediate heartbeat")
            .await
            .expect("the heartbeat rate limit is evaluated atomically"));
        let events = repositories
            .runs
            .list_events_after(run, 0, 20)
            .await
            .expect("the heartbeat is readable from the primary event journal");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, "agent.heartbeat");
    }

    #[tokio::test]
    async fn run_repository_counts_subtree_tool_calls_on_surreal() {
        let repositories = SurrealRepositories::open_in_memory("budget-owner")
            .await
            .expect("the primary SurrealDB repositories open");
        let thread = phoenix_core::ThreadId::new();
        repositories
            .conversations
            .create_thread(thread, Some("budget tree"), None)
            .await
            .unwrap();
        let root = phoenix_core::RunId::new();
        repositories
            .runs
            .create_run_with_parent(root, thread, "parent", None)
            .await
            .unwrap();
        let child = phoenix_core::RunId::new();
        repositories
            .runs
            .create_run_with_parent(child, thread, "child", Some(root))
            .await
            .unwrap();
        let mut children = vec![child];
        for index in 0..130 {
            let child = phoenix_core::RunId::new();
            repositories
                .runs
                .create_run_with_parent(child, thread, &format!("child {index}"), Some(root))
                .await
                .unwrap();
            children.push(child);
        }

        for run_id in [root, child, *children.last().unwrap()] {
            repositories
                .runs
                .append_event(&phoenix_storage::EventRow {
                    id: phoenix_core::EventId::new().to_string(),
                    run_id: run_id.to_string(),
                    seq: 0,
                    kind: "tool.requested".into(),
                    severity: "info".into(),
                    message: "tool request".into(),
                    payload: "{}".into(),
                    created_at: chrono::Utc::now().to_rfc3339(),
                })
                .await
                .unwrap();
