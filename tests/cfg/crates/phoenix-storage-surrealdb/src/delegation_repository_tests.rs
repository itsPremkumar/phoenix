// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-storage-surrealdb\src\delegation_repository.rs
// original inline module name: tests

    use super::*;
    use phoenix_storage::DelegationRecord;

    fn record(run: &str, thread: &str, backend: &str) -> DelegationRecord {
        DelegationRecord {
            id: None,
            run_id: run.into(),
            thread_id: thread.into(),
            child_run_id: Some("run-child".into()),
            backend: backend.into(),
            label: Some("deep run".into()),
            provider: Some("openai-compatible".into()),
            model: Some("gpt-4o-mini".into()),
            reasoning_effort: Some("high".into()),
            service_tier: Some("fast".into()),
            fallback_providers: vec!["anthropic".into()],
            task: "summarise the diff".into(),
            status: DelegationStatus::Dispatched,
            error: None,
            duration_ms: 0,
            created_at: None,
        }
    }

    #[tokio::test]
    async fn delegation_routes_round_trip_and_settle() {
        // The engine's schema uses record links with ON DELETE CASCADE, so the run
        // and thread rows must exist first.
        let engine = crate::SurrealEngine::open_in_memory().await.expect("engine");
        engine
            .execute(
                "CREATE thread SET record_id = 'thread-1', owner_id = 'owner-a', title = 't', \
                 created_at = time::now(), updated_at = time::now();",
            )
            .await
            .expect("thread row");
        engine
            .execute(
                "CREATE run SET record_id = 'run-1', owner_id = 'owner-a', state = 'running', \
                 started_at = time::now(), steps = 0, created_at = time::now();",
            )
            .await
            .expect("run row");
        engine
            .execute(
                "CREATE run SET record_id = 'run-child', owner_id = 'owner-a', state = 'running', \
                 started_at = time::now(), steps = 0, created_at = time::now();",
            )
            .await
            .expect("child run row");

        let repository = SurrealDelegationRepository::new(engine, "owner-a");
        let id = repository
            .record_delegation(&record("run-1", "thread-1", "advanced"))
            .await
            .expect("route recorded");

        let listed = repository.list_delegations("run-1").await.expect("listed");
        assert_eq!(listed.len(), 1);
        let row = &listed[0];
        assert_eq!(row.backend, "advanced");
        assert_eq!(row.model.as_deref(), Some("gpt-4o-mini"));
        assert_eq!(row.service_tier.as_deref(), Some("fast"));
        assert_eq!(row.status, DelegationStatus::Dispatched);
        assert_eq!(row.child_run_id.as_deref(), Some("run-child"));

        repository
            .update_delegation(&id, DelegationStatus::Completed, None, 12_345)
            .await
            .expect("settled");
        let listed = repository.list_delegations("run-1").await.expect("listed");
        assert_eq!(listed[0].status, DelegationStatus::Completed);
        assert_eq!(listed[0].duration_ms, 12_345);

        // Another owner sees nothing.
        let other = SurrealDelegationRepository::new(
            crate::SurrealEngine::open_in_memory().await.expect("engine"),
            "owner-b",
        );
        assert!(other.list_delegations("run-1").await.unwrap().is_empty());

        // A scoped copy binds to the other owner's view.
        let scoped = repository.scoped_to("owner-a");
        assert_eq!(
            scoped.list_delegations("run-1").await.unwrap().len(),
            1
        );
    }
