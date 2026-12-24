use phoenix_storage_surrealdb::{
    runtime::SurrealRepositories, ManagedSubagentRepository, ManagedSubagentRow,
    SurrealManagedSubagentRepository,
};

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

/// The control routes hand out the canonical `subagent_id`, but the record key
/// is owner+name. A caller holding only the id must still read and update the
/// one row it identifies, and never a row of another owner.
#[tokio::test]
async fn managed_subagents_are_addressable_by_their_canonical_id() {
    let repositories = SurrealRepositories::open_isolated("managed-id-owner-a")
        .await
        .unwrap();
    let repository = repositories.managed_subagents.clone();
    let mut subagent = row();
    subagent.id = "msub_x".into();
    subagent.checkpoint = "{\"step\":0}".into();
    repository.upsert(&subagent).await.unwrap();

    // The id read resolves the same row the name alias returns.
    assert_eq!(
        repository.get_by_id("msub_x").await.unwrap(),
        Some(subagent.clone())
    );

    // Id-addressed mutators reach the row a name-only caller could.
    assert!(repository
        .set_checkpoint_by_id("msub_x", "{\"step\":1}")
        .await
        .unwrap());
    assert!(repository
        .set_state_by_id("msub_x", "running")
        .await
        .unwrap());
    assert!(repository.set_result_by_id("msub_x", "done").await.unwrap());
    let changed = repository.get_by_id("msub_x").await.unwrap().unwrap();
    assert_eq!(changed.state, "completed");
    assert_eq!(changed.checkpoint, "{\"step\":1}");
    assert_eq!(changed.result, "done");
    assert!(changed.last_heartbeat_at.is_some());

    // An unknown id matches nothing and writes nothing.
    assert_eq!(repository.get_by_id("msub_unknown").await.unwrap(), None);
    assert!(!repository
        .set_result_by_id("msub_unknown", "done")
        .await
        .unwrap());

    // Another owner cannot see or change the row through the id either.
    let other =
        SurrealManagedSubagentRepository::new(repositories.core.clone(), "managed-id-owner-b");
    assert_eq!(other.get_by_id("msub_x").await.unwrap(), None);
    assert!(!other.set_result_by_id("msub_x", "stolen").await.unwrap());
    assert_eq!(
        repository
            .get_by_id("msub_x")
            .await
            .unwrap()
            .unwrap()
            .result,
        "done"
    );
}
