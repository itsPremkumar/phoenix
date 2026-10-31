use phoenix_storage::{
    repair::{HANDOFF_OPEN, HANDOFF_RESOLVED, OUTCOME_FAILED},
    RepairRepository,
};
use phoenix_storage_surrealdb::SurrealRepositories;

#[tokio::test]
async fn attempts_and_operator_handoffs_round_trip_in_surreal() {
    let repositories = SurrealRepositories::open_in_memory("repair-owner")
        .await
        .unwrap();
    let repair = repositories.repair.clone();

    let attempt = repair
        .record_attempt(
            "loop-a",
            1,
            "cargo test",
            OUTCOME_FAILED,
            Some("test_failed"),
            "assertion failed",
        )
        .await
        .unwrap();
    let attempts = repair.list_attempts("loop-a", 20).await.unwrap();
    assert_eq!(attempts, vec![attempt]);

    let handoff = repair
        .open_handoff("loop-a", "retry budget exhausted", "test still fails", 3)
        .await
        .unwrap();
    assert_eq!(handoff.state, HANDOFF_OPEN);
    let resolved = repair
        .resolve_handoff(&handoff.id, "operator-a", "fixed dependency")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(resolved.state, HANDOFF_RESOLVED);
    assert_eq!(resolved.owner_id.as_deref(), Some("operator-a"));
    assert!(repair
        .list_handoffs(Some(HANDOFF_OPEN), 20)
        .await
        .unwrap()
        .is_empty());
}
