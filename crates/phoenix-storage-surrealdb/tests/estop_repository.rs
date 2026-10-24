use phoenix_storage::{
    EstopRepository,
    estop::{SCOPE_GLOBAL, STATE_ACTIVE, STATE_CLEARED},
};
use phoenix_storage_surrealdb::SurrealRepositories;

#[tokio::test]
async fn emergency_stop_lifecycle_is_persisted_in_surreal() {
    let repositories = SurrealRepositories::open_in_memory("estop-test")
        .await
        .unwrap();
    let repository = repositories.estops;

    let raised = repository
        .raise_estop(SCOPE_GLOBAL, "incident response", "operator-a")
        .await
        .unwrap();
    assert_eq!(raised.state, STATE_ACTIVE);
    assert!(repository.is_estopped().await.unwrap());
    let duplicate = repository
        .raise_estop(SCOPE_GLOBAL, "second reason", "operator-b")
        .await
        .unwrap();
    assert_eq!(duplicate.id, raised.id);

    let cleared = repository
        .clear_estop(&raised.id, "operator-c", Some("service recovered"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cleared.state, STATE_CLEARED);
    assert_eq!(cleared.note.as_deref(), Some("service recovered"));
    assert!(!repository.is_estopped().await.unwrap());
    assert_eq!(repository.list_estops(10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn concurrent_emergency_stop_raises_converge_on_one_active_record() {
    let repositories = SurrealRepositories::open_in_memory("estop-concurrent-test")
        .await
        .unwrap();
    let repository = repositories.estops;

    let (first, second) = tokio::join!(
        repository.raise_estop(SCOPE_GLOBAL, "incident one", "operator-a"),
        repository.raise_estop(SCOPE_GLOBAL, "incident two", "operator-b"),
    );
    let first = first.unwrap();
    let second = second.unwrap();
    assert_eq!(first.id, second.id);
    assert_eq!(repository.list_estops(10).await.unwrap().len(), 1);
}
