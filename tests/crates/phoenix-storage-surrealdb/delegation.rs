//! DB-backed tests for the delegation route repository.
//!
//! Runs against an isolated database on the external SurrealDB test service
//! (see `powershell/tests/Run-IsolatedDbTests.ps1`); it never opens an embedded
//! datastore.

use phoenix_core::PhoenixError;
use phoenix_storage_surrealdb::{
    DelegationRecord, DelegationRepository, DelegationStatus, SurrealDelegationRepository,
    SurrealEngine,
};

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
async fn delegation_routes_round_trip_and_stay_owner_scoped() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("isolated engine opens");
    let repository = SurrealDelegationRepository::new(engine, "owner-a");

    let id = repository
        .record_delegation(&record("run-1", "thread-1", "advanced"))
        .await
        .expect("delegation recorded");
    let listed = repository
        .list_delegations("run-1")
        .await
        .expect("delegations listed");
    assert_eq!(listed.len(), 1);
    let row = &listed[0];
    assert_eq!(row.id.as_deref(), Some(id.as_str()));
    assert_eq!(row.backend, "advanced");
    assert_eq!(row.model.as_deref(), Some("gpt-4o-mini"));
    assert_eq!(row.service_tier.as_deref(), Some("fast"));
    assert_eq!(row.status, DelegationStatus::Dispatched);
    assert_eq!(row.child_run_id.as_deref(), Some("run-child"));
    assert_eq!(
        repository
            .list_thread_delegations("thread-1", 10)
            .await
            .expect("thread delegations listed")
            .len(),
        1
    );

    repository
        .update_delegation(&id, DelegationStatus::Completed, None, 12_345)
        .await
        .expect("delegation settled");
    let listed = repository
        .list_delegations("run-1")
        .await
        .expect("settled delegations listed");
    assert_eq!(listed[0].status, DelegationStatus::Completed);
    assert_eq!(listed[0].duration_ms, 12_345);

    // Another owner sees nothing and cannot settle this route.
    let other = repository.scoped_to("owner-b");
    assert!(other
        .list_delegations("run-1")
        .await
        .expect("foreign run list")
        .is_empty());
    assert!(other
        .list_thread_delegations("thread-1", 10)
        .await
        .expect("foreign thread list")
        .is_empty());
    assert!(matches!(
        other
            .update_delegation(&id, DelegationStatus::Failed, Some("foreign"), 1)
            .await,
        Err(PhoenixError::NotFound { .. })
    ));
    assert_eq!(
        repository
            .list_delegations("run-1")
            .await
            .expect("owner re-read")
            .len(),
        1,
        "the refused foreign update must not delete the row"
    );

    let scoped = repository.scoped_to("owner-a");
    assert_eq!(
        scoped
            .list_delegations("run-1")
            .await
            .expect("scoped owner list")
            .len(),
        1
    );
}

#[tokio::test]
async fn delegation_routes_reject_invalid_links_duplicate_ids_and_unknown_ids() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("isolated engine opens");
    let repository = SurrealDelegationRepository::new(engine, "owner-a");

    assert!(matches!(
        repository
            .record_delegation(&record("  ", "thread-1", "advanced"))
            .await,
        Err(PhoenixError::Storage(_))
    ));
    assert!(matches!(
        repository
            .record_delegation(&record("run-1", "", "advanced"))
            .await,
        Err(PhoenixError::Storage(_))
    ));

    let id = repository
        .record_delegation(&record("run-1", "thread-1", "advanced"))
        .await
        .expect("delegation recorded");
    let mut duplicate = record("run-1", "thread-1", "advanced");
    duplicate.id = Some(id);
    assert!(
        matches!(
            repository.record_delegation(&duplicate).await,
            Err(PhoenixError::Storage(_))
        ),
        "the same record id cannot be created twice"
    );

    assert!(matches!(
        repository
            .update_delegation("missing-route", DelegationStatus::Completed, None, 0)
            .await,
        Err(PhoenixError::NotFound { .. })
    ));
    assert!(matches!(
        repository
            .update_delegation("  ", DelegationStatus::Completed, None, 0)
            .await,
        Err(PhoenixError::Storage(_))
    ));

    // Unknown ids are empty results, not errors.
    assert!(repository
        .list_delegations("run-unknown")
        .await
        .expect("unknown run list")
        .is_empty());
    assert!(repository
        .list_thread_delegations("thread-unknown", 10)
        .await
        .expect("unknown thread list")
        .is_empty());
}
