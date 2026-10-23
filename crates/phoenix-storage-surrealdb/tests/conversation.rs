use phoenix_core::ThreadId;
use phoenix_storage::{ConversationRepository, MessageRow};
use phoenix_storage_surrealdb::{SurrealConversationRepository, SurrealCoreStore, SurrealEngine};

#[tokio::test]
async fn conversation_repository_round_trips_and_scopes_transcripts() {
    let engine = SurrealEngine::open_in_memory().await.unwrap();
    let repository = SurrealConversationRepository::new(SurrealCoreStore::new(engine), "owner-a");
    let thread_id = ThreadId::new();

    repository
        .create_thread(thread_id, Some("Surreal chat"), Some("workspace"))
        .await
        .unwrap();
    let row = MessageRow {
        id: "message_test_1".into(),
        thread_id: thread_id.to_string(),
        role: "user".into(),
        parts: "[{\"type\":\"text\",\"text\":\"hello\"}]".into(),
        tool_calls: None,
        tool_call_id: None,
        name: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        run_id: None,
    };
    repository.insert_message(&row).await.unwrap();

    let thread = repository.get_thread(thread_id).await.unwrap().unwrap();
    assert_eq!(thread.title.as_deref(), Some("Surreal chat"));
    assert_eq!(repository.list_threads(10).await.unwrap().len(), 1);
    let messages = repository.list_messages(thread_id, 10).await.unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].id, row.id);
    assert_eq!(messages[0].thread_id, row.thread_id);

    let other_owner = repository.scoped_to("owner-b");
    assert!(other_owner.get_thread(thread_id).await.unwrap().is_none());
    assert!(
        other_owner
            .list_messages(thread_id, 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(!other_owner.delete_thread(thread_id).await.unwrap());
}

#[tokio::test]
async fn queued_messages_are_owner_scoped_ordered_and_consumed_atomically() {
    let engine = SurrealEngine::open_in_memory().await.unwrap();
    let repository = SurrealConversationRepository::new(SurrealCoreStore::new(engine), "owner-a");
    let thread_id = ThreadId::new();
    repository
        .create_thread(thread_id, Some("queued work"), None)
        .await
        .unwrap();

    repository
        .queue_message(thread_id, " first ")
        .await
        .unwrap();
    repository.queue_message(thread_id, "second").await.unwrap();
    let other_owner = repository.scoped_to("owner-b");
    assert!(other_owner.take_queued_messages(thread_id).await.is_err());

    let queued = repository.take_queued_messages(thread_id).await.unwrap();
    assert_eq!(
        queued
            .iter()
            .map(|row| row.content.as_str())
            .collect::<Vec<_>>(),
        vec!["first", "second"]
    );
    assert!(
        repository
            .take_queued_messages(thread_id)
            .await
            .unwrap()
            .is_empty()
    );
}
