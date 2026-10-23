use chrono::Utc;
use phoenix_core::ThreadId;
use phoenix_storage::{ConversationRepository, MessageRow, Store};
use tempfile::tempdir;

#[tokio::test]
async fn scoped_sqlite_conversation_repository_enforces_resource_ownership() {
    let dir = tempdir().unwrap();
    let store = Store::new(&dir.path().join("phoenix.db")).unwrap();
    let owner = store.scoped_to("owner-a");
    let other = store.scoped_to("owner-b");
    let thread_id = ThreadId::new();

    owner
        .create_thread(thread_id, Some("private"), None)
        .await
        .unwrap();
    assert!(owner.get_thread(thread_id).await.unwrap().is_some());
    assert!(other.get_thread(thread_id).await.unwrap().is_none());
    assert!(other.list_threads(10).await.unwrap().is_empty());

    let message = MessageRow {
        id: "message-owner-b".into(),
        thread_id: thread_id.to_string(),
        role: "user".into(),
        parts: "[]".into(),
        tool_calls: None,
        tool_call_id: None,
        name: None,
        created_at: Utc::now().to_rfc3339(),
        run_id: None,
    };
    assert!(other.insert_message(&message).await.is_err());
    assert!(!other.delete_thread(thread_id).await.unwrap());
    assert!(owner.list_messages(thread_id, 10).await.unwrap().is_empty());
}
