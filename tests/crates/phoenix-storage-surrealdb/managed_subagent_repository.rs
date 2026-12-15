use phoenix_storage_surrealdb::{ManagedSubagentRepository, ManagedSubagentRow};
use phoenix_storage_surrealdb::{runtime::SurrealRepositories, SurrealManagedSubagentRepository};

fn row() -> ManagedSubagentRow {
    ManagedSubagentRow {
        id: "subagent-a".into(),
        name: "worker-a".into(),
        role: "coder".into(),
        objective: None,
        bot_name: Some("bot-a".into()),
        parent_run_id: None,
        state: "active".into(),
        checkpoint: "{}".into(),
        result: "{}".into(),
        last_heartbeat_at: None,
        created_at: "2026-10-24T00:00:00Z".into(),
        updated_at: None,
    }
}

#[tokio::test]
async fn managed_subagents_round_trip_update_and_isolate_by_owner() {
    let repositories = SurrealRepositories::open_isolated("managed-owner-a")
        .await
        .unwrap();
    let repository = repositories.managed_subagents.clone();
    let subagent = row();
    repository.upsert(&subagent).await.unwrap();
    assert_eq!(
        repository.get("worker-a").await.unwrap(),
        Some(subagent.clone())
    );
    assert_eq!(repository.list().await.unwrap(), vec![subagent]);
    assert!(repository
        .set_checkpoint("worker-a", "{\"step\":1}")
        .await
        .unwrap());
    assert!(repository.set_state("worker-a", "cancelled").await.unwrap());
    assert!(repository.set_result("worker-a", "done").await.unwrap());
    let changed = repository.get("worker-a").await.unwrap().unwrap();
    assert_eq!(changed.state, "completed");
    assert_eq!(changed.checkpoint, "{\"step\":1}");
    assert_eq!(changed.result, "done");
    assert!(changed.last_heartbeat_at.is_some());

    let other = SurrealManagedSubagentRepository::new(repositories.core.clone(), "managed-owner-b");
    assert!(other.get("worker-a").await.unwrap().is_none());
    assert!(other.set_state("worker-a", "cancelled").await.unwrap() == false);
}
