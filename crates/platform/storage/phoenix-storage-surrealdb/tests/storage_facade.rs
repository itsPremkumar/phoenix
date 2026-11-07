//! The compatibility facade must use real SurrealDB adapters, not a second store.

use phoenix_core::{MessageId, PhoenixError, RunId, ThreadId};
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_storage_surrealdb::{MemoryRow, MessageRow, Store, UsageRecord};

#[test]
fn facade_is_send_sync_and_cannot_open_a_legacy_file_database() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Store>();
    let directory = tempfile::tempdir().unwrap();
    // The legacy database must exist as a regular file to be detected: SurrealDB 4
    // has no file-database engine, and `surrealkv` bootstraps its datastore
    // directory on demand, so a path that does not exist yet is a fresh local
    // installation, not a legacy database. (The old stub returned `Unavailable`
    // unconditionally, which is why a bare path used to be refused.)
    let path = directory.path().join("legacy-phoenix.db");
    std::fs::write(&path, b"legacy sqlite bytes").unwrap();
    assert!(matches!(
        Store::new(&path),
        Err(PhoenixError::Unavailable(_))
    ));
    // The refusal must not consume or rewrite the legacy file.
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"legacy sqlite bytes".to_vec()
    );
}

#[tokio::test]
async fn usage_remains_owner_fenced_and_records_the_leaf_model() {
    let repositories = SurrealRepositories::open_in_memory("installation")
        .await
        .unwrap();
    let alice = repositories.store_for_owner("alice");
    let thread = ThreadId::new();
    alice
        .create_thread(thread, Some("usage test"), None)
        .await
        .unwrap();
    let run = RunId::new();
    alice
        .repositories()
        .runs
        .create_run_with_parent(run, thread, "measure", None)
        .await
        .unwrap();
    let record = UsageRecord {
        id: "owner_usage_test".into(),
        ts: chrono::Utc::now().to_rfc3339(),
        provider: "test-provider".into(),
        model: "test-model".into(),
        run_id: Some(run.to_string()),
        input_tokens: 1000,
        output_tokens: 250,
        cached: Some(100),
        reasoning: None,
        cost_micros: 12500,
        latency_ms: 42,
        ok: true,
        error_kind: None,
    };
    assert!(repositories
        .usage
        .apply_provider_usage(&record, 1)
        .await
        .is_err());
    assert_eq!(alice.get_run(run).await.unwrap().unwrap().tokens_in, 0);
    let owner = repositories
        .ownership
        .resource_owner(
            phoenix_storage_surrealdb::OwnedResource::Runs,
            &run.to_string(),
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(owner, "alice");
    repositories
        .usage
        .scoped_to(&owner)
        .apply_provider_usage(&record, 1)
        .await
        .unwrap();
    let persisted = alice.get_run(run).await.unwrap().unwrap();
    assert_eq!(persisted.model.as_deref(), Some("test-model"));
    assert_eq!(persisted.tokens_in, 1000);
    assert_eq!(persisted.tokens_out, 250);
    assert_eq!(persisted.steps, 1);
    assert_eq!(persisted.cost_micros, 12500);
    assert_eq!(
        repositories
            .usage
            .scoped_to("alice")
            .list_usage_records(Some(run.to_string()), 10)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn facade_and_typed_services_share_persistence_and_owner_boundaries() {
    let repositories = SurrealRepositories::open_in_memory("alice").await.unwrap();
    repositories.engine.health_check().await.unwrap();
    let alice = repositories.store_for_owner("alice");
    let bob = repositories.store_for_owner("bob");
    let thread = ThreadId::new();
    alice
        .create_thread(thread, Some("facade test"), None)
        .await
        .unwrap();
    let message = MessageRow {
        id: MessageId::new().to_string(),
        thread_id: thread.to_string(),
        role: "user".into(),
        parts: serde_json::json!([{"type": "text", "text": "shared SurrealDB"}]).to_string(),
        tool_calls: None,
        tool_call_id: None,
        name: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        run_id: None,
    };
    alice.insert_message(&message).await.unwrap();
    let messages = repositories
        .conversations
        .scoped_to("alice")
        .list_messages(thread, 10)
        .await
        .unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].parts, message.parts);
    assert!(bob.get_thread(thread).await.unwrap().is_none());
    assert!(bob.list_messages(thread, 10).await.unwrap().is_empty());
    let foreign_write = MessageRow {
        id: MessageId::new().to_string(),
        ..message.clone()
    };
    assert!(bob.insert_message(&foreign_write).await.is_err());
    assert_eq!(alice.list_messages(thread, 10).await.unwrap().len(), 1);
    assert_eq!(
        alice
            .clone()
            .get_thread(thread)
            .await
            .unwrap()
            .unwrap()
            .title
            .as_deref(),
        Some("facade test")
    );

    let memory = MemoryRow::new(
        "facade_memory",
        "semantic",
        "project",
        "shared memory persistence",
    );
    alice
        .insert_memory_record(&memory, &memory.content)
        .await
        .unwrap();
    assert_eq!(
        alice.get_memory(&memory.id).await.unwrap().unwrap().content,
        memory.content
    );
    assert!(bob.get_memory(&memory.id).await.unwrap().is_none());

    // SurrealDB reserves `$session`; the adapter must bind a non-reserved key.
    assert!(repositories
        .cross_session
        .list_session_messages("empty-inbox", 10)
        .await
        .unwrap()
        .is_empty());
    assert!(repositories
        .cross_session
        .list_unread_session_messages("empty-inbox")
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        repositories
            .cross_session
            .count_held_session_messages("empty-inbox")
            .await
            .unwrap(),
        0
    );

    // An unported optional surface reports unavailable; it cannot fake a write.
    assert!(matches!(
        alice
            .record_affective("test", "calm", 0.5, None, None)
            .await,
        Err(PhoenixError::Unavailable(_)),
    ));
}
