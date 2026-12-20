//! DB-backed tests for the worktree repository.
//!
//! Runs against an isolated database on the external SurrealDB test service
//! (see `powershell/tests/Run-IsolatedDbTests.ps1`); it never opens an embedded
//! datastore.

use phoenix_storage_surrealdb::{
    ChangedFileInput, SurrealEngine, SurrealWorktreeRepository, WorktreeRepository, WorktreeStatus,
};

fn change(path: &str) -> ChangedFileInput {
    ChangedFileInput {
        path: path.into(),
        change: "modified".into(),
        conflicted: false,
    }
}

#[tokio::test]
async fn a_worktree_change_cannot_be_read_by_another_owner() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("isolated engine opens");
    let owner_a = SurrealWorktreeRepository::new(engine, "owner-a");
    let worktree = owner_a
        .provision("scope-1", "main", "feature-a", "C:/tmp/worktree-a", None)
        .await
        .expect("worktree provisioned");
    owner_a
        .record_changes(&worktree.record_id, &[change("src/lib.rs")])
        .await
        .expect("changes recorded");

    let owner_b = owner_a.scoped_to("owner-b");
    assert!(
        owner_b
            .get_worktree(&worktree.record_id)
            .await
            .expect("foreign get")
            .is_none(),
        "another owner must not read the worktree"
    );
    assert!(
        owner_b
            .list_worktrees("scope-1", 10, 0)
            .await
            .expect("foreign list")
            .is_empty(),
        "another owner must not list the worktree"
    );
    assert!(
        owner_b
            .list_changes(&worktree.record_id, 10, 0)
            .await
            .expect("foreign change list")
            .is_empty(),
        "another owner must not read the worktree changes"
    );
    assert!(
        owner_b
            .set_conflict(&worktree.record_id, "src/lib.rs", true)
            .await
            .expect("foreign conflict write")
            .is_none(),
        "another owner must not mutate the worktree changes"
    );

    let changes = owner_a
        .list_changes(&worktree.record_id, 10, 0)
        .await
        .expect("owner change list");
    assert_eq!(changes.len(), 1);
    assert!(
        !changes[0].conflicted,
        "the refused foreign write must not have changed the row"
    );
}

#[tokio::test]
async fn worktree_lifecycle_round_trips_and_unknown_records_are_rejected() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("isolated engine opens");
    let repository = SurrealWorktreeRepository::new(engine, "owner-a");

    // Happy path: provision, assign, record, conflict, integrate.
    let worktree = repository
        .provision(
            "scope-1",
            "main",
            "feature-a",
            "C:/tmp/worktree-a",
            Some("bot-1"),
        )
        .await
        .expect("worktree provisioned");
    assert_eq!(worktree.assignee.as_deref(), Some("bot-1"));
    assert_eq!(worktree.status, "provisioned");

    let assigned = repository
        .assign(&worktree.record_id, "bot-2")
        .await
        .expect("worktree assigned");
    assert_eq!(assigned.assignee.as_deref(), Some("bot-2"));
    assert_eq!(assigned.status, "active");

    let changes = repository
        .record_changes(
            &worktree.record_id,
            &[change("src/lib.rs"), change("src/main.rs")],
        )
        .await
        .expect("changes recorded");
    assert_eq!(changes.len(), 2);

    let conflicted = repository
        .set_conflict(&worktree.record_id, "src/lib.rs", true)
        .await
        .expect("conflict set")
        .expect("the change exists");
    assert!(conflicted.conflicted);

    let report = repository
        .integrate(&worktree.record_id, "conflicts", "one file conflicts")
        .await
        .expect("integration recorded");
    assert_eq!(report.files_integrated, 2);
    assert_eq!(report.conflicts, 1);
    assert_eq!(
        repository
            .get_worktree(&worktree.record_id)
            .await
            .expect("worktree read")
            .expect("worktree exists")
            .status,
        WorktreeStatus::Conflict.as_str()
    );

    // Missing records are absent, not errors.
    assert!(repository
        .get_worktree("missing-worktree")
        .await
        .expect("missing worktree read")
        .is_none());
    assert!(repository
        .set_conflict(&worktree.record_id, "missing.rs", true)
        .await
        .expect("missing change conflict")
        .is_none());

    // Unknown ids and invalid inputs are typed errors.
    assert!(matches!(
        repository
            .set_status("missing-worktree", WorktreeStatus::Ready)
            .await,
        Err(phoenix_core::PhoenixError::Storage(_))
    ));
    assert!(matches!(
        repository.assign("missing-worktree", "bot-3").await,
        Err(phoenix_core::PhoenixError::Storage(_))
    ));
    assert!(matches!(
        repository
            .record_changes(
                &worktree.record_id,
                &[ChangedFileInput {
                    path: "src/bogus.rs".into(),
                    change: "bogus".into(),
                    conflicted: false,
                }],
            )
            .await,
        Err(phoenix_core::PhoenixError::Invalid(_))
    ));
    assert!(matches!(
        repository
            .integrate(&worktree.record_id, "bogus", "invalid outcome")
            .await,
        Err(phoenix_core::PhoenixError::Invalid(_))
    ));
}
