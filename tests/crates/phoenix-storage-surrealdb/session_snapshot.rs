//! DB-backed tests for the session snapshot repository.
//!
//! Runs against an isolated database on the external SurrealDB test service
//! (see `powershell/tests/Run-IsolatedDbTests.ps1`); it never opens an embedded
//! datastore.

use phoenix_core::PhoenixError;
use phoenix_storage_surrealdb::{
    SessionSnapshotRepository, SurrealEngine, SurrealSessionSnapshotRepository,
};

#[tokio::test]
async fn an_import_cannot_be_resolved_by_another_owner() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("isolated engine opens");
    let owner_a = SurrealSessionSnapshotRepository::new(engine, "owner-a");
    let import = owner_a
        .record_import(
            "claude-code",
            Some("external-1"),
            r#"{"step": 1}"#,
            &["normalized one step".into()],
        )
        .await
        .expect("import recorded");
    assert_eq!(import.review, "pending");

    let owner_b = owner_a.scoped_to("owner-b");
    assert!(
        matches!(
            owner_b.resolve_import(&import.record_id, "rejected").await,
            Err(PhoenixError::Storage(_))
        ),
        "another owner must not resolve the import"
    );

    let resolved = owner_a
        .resolve_import(&import.record_id, "accepted")
        .await
        .expect("the owner resolves the import");
    assert_eq!(resolved.review, "accepted");
}

#[tokio::test]
async fn snapshots_are_versioned_and_owner_scoped() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("isolated engine opens");
    let owner_a = SurrealSessionSnapshotRepository::new(engine, "owner-a");

    let first = owner_a
        .save_snapshot("session-1", Some("goal-1"), 1, r#"{"step": 1}"#)
        .await
        .expect("first snapshot saved");
    assert!(first.current);
    assert_eq!(first.version, 1);
    assert_eq!(first.goal_id.as_deref(), Some("goal-1"));
    assert!(!first.checksum.is_empty());

    let second = owner_a
        .save_snapshot("session-1", None, 2, r#"{"step": 2}"#)
        .await
        .expect("second snapshot saved");
    assert!(second.current);

    let current = owner_a
        .current_snapshot("session-1")
        .await
        .expect("current snapshot read")
        .expect("a current snapshot exists");
    assert_eq!(current.record_id, second.record_id);
    assert!(
        owner_a
            .current_snapshot("missing-session")
            .await
            .expect("missing snapshot read")
            .is_none(),
        "a missing snapshot is None, not an error"
    );

    let all = owner_a
        .list_snapshots("session-1", 10)
        .await
        .expect("snapshots listed");
    assert_eq!(all.len(), 2);
    assert_eq!(
        all.iter().filter(|snapshot| snapshot.current).count(),
        1,
        "exactly the latest snapshot stays current"
    );
    assert_eq!(all[0].record_id, second.record_id, "newest snapshot first");
    assert!(
        !all.iter()
            .find(|snapshot| snapshot.record_id == first.record_id)
            .expect("the first snapshot is kept")
            .current,
        "saving the second snapshot retires the first"
    );

    let owner_b = owner_a.scoped_to("owner-b");
    assert!(owner_b
        .current_snapshot("session-1")
        .await
        .expect("foreign current read")
        .is_none());
    assert!(owner_b
        .list_snapshots("session-1", 10)
        .await
        .expect("foreign list")
        .is_empty());
}

#[tokio::test]
async fn invalid_snapshot_input_is_rejected() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("isolated engine opens");
    let repository = SurrealSessionSnapshotRepository::new(engine, "owner-a");

    assert!(matches!(
        repository
            .save_snapshot("session-1", None, 1, "not json")
            .await,
        Err(PhoenixError::Invalid(_))
    ));
    assert!(matches!(
        repository.save_snapshot("session-1", None, 1, "   ").await,
        Err(PhoenixError::Invalid(_))
    ));
    assert!(matches!(
        repository
            .record_import("adapter", None, "not json", &[])
            .await,
        Err(PhoenixError::Invalid(_))
    ));

    let import = repository
        .record_import("adapter", None, r#"{"step": 1}"#, &[])
        .await
        .expect("import recorded");
    assert!(matches!(
        repository.resolve_import(&import.record_id, "maybe").await,
        Err(PhoenixError::Invalid(_))
    ));
    assert!(matches!(
        repository
            .resolve_import("missing-import", "accepted")
            .await,
        Err(PhoenixError::Storage(_))
    ));
}
