use chrono::Utc;
use phoenix_storage_surrealdb::{
    ContextWindowMessageRow, ContextWindowRepository, ContextWindowRow,
};
use phoenix_storage_surrealdb::{
    SurrealContextWindowRepository, SurrealCoreStore, SurrealEngine, ThreadRecord,
};

#[tokio::test]
async fn context_windows_round_trip_search_and_prune() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("open SurrealDB");
    let core = SurrealCoreStore::new(engine.clone());
    core.create_thread(&ThreadRecord {
        id: surrealdb::types::RecordId::new("thread", "thread-1"),
        record_id: "thread-1".into(),
        owner_id: "owner-1".into(),
        title: Some("thread".into()),
        workspace: None,
        mode: "chat".into(),
        session_name: None,
        forked_from: None,
        forked_at_message_id: None,
        created_at: surrealdb::types::Datetime::now(),
        updated_at: surrealdb::types::Datetime::now(),
        history_seq: 0,
    })
    .await
    .expect("create thread");
    let repo = SurrealContextWindowRepository::new(engine);
    assert_eq!(repo.next_context_window_seq("thread-1").await.unwrap(), 1);
    let now = Utc::now().to_rfc3339();
    let window = ContextWindowRow {
        id: "window-1".into(),
        thread_id: "thread-1".into(),
        run_id: None,
        seq: 1,
        reason: "compaction".into(),
        message_count: 1,
        truncated: false,
        original_message_count: 1,
        thread_message_count: 1,
        bytes: 27,
        tokens: 7,
        prompt: "continue".into(),
        summary: "Kept the plan".into(),
        first_message_id: "msg-1".into(),
        last_message_id: "msg-1".into(),
        created_at: now.clone(),
    };
    let message = ContextWindowMessageRow {
        id: "window-message-1".into(),
        window_id: "window-1".into(),
        window_seq: 1,
        thread_id: "thread-1".into(),
        position: 0,
        message_id: "msg-1".into(),
        role: "assistant".into(),
        name: None,
        content: "the durable context window marker".into(),
        bytes: 34,
        created_at: now,
    };
    repo.insert_context_window(&window, &[message])
        .await
        .expect("archive window atomically");
    assert_eq!(
        repo.list_context_windows("thread-1", 10).await.unwrap(),
        vec![window.clone()]
    );
    assert_eq!(
        repo.get_context_window_at("thread-1", 1).await.unwrap(),
        Some(window)
    );
    let (hits, strategy) = repo
        .search_context_window_messages(Some("thread-1"), "durable context", 10)
        .await
        .unwrap();
    assert_eq!(strategy, "fulltext");
    assert_eq!(hits.len(), 1);
    assert_eq!(
        repo.list_context_window_messages("window-1", 0, 10)
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        repo.count_context_window_messages("window-1")
            .await
            .unwrap(),
        1
    );
    assert_eq!(repo.prune_context_windows("thread-1", 0).await.unwrap(), 1);
    assert!(repo.get_context_window("window-1").await.unwrap().is_none());
}
