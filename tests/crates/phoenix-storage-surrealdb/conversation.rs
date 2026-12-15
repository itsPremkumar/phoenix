use phoenix_core::ThreadId;
use phoenix_storage_surrealdb::{
    ConversationRepository, MessageRow, ThreadAgentMessageRow, ThreadArtifactRow,
    ThreadFeedbackRow, ThreadScheduledTaskRow, ThreadUploadRow,
};
use phoenix_storage_surrealdb::{SurrealConversationRepository, SurrealCoreStore, SurrealEngine};

#[tokio::test]
async fn conversation_repository_round_trips_and_scopes_transcripts() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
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
        created_at: "2026-10-24T00:00:00Z".to_string(),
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
    assert!(other_owner
        .list_messages(thread_id, 10)
        .await
        .unwrap()
        .is_empty());
    assert!(!other_owner.delete_thread(thread_id).await.unwrap());
}

#[tokio::test]
async fn queued_messages_are_owner_scoped_ordered_and_consumed_atomically() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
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
    assert!(repository
        .take_queued_messages(thread_id)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn thread_mode_and_session_names_are_persisted_and_unique() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let repository = SurrealConversationRepository::new(SurrealCoreStore::new(engine), "owner-a");
    let first = ThreadId::new();
    let second = ThreadId::new();
    repository
        .create_thread(first, Some("first"), None)
        .await
        .unwrap();
    repository
        .create_thread(second, Some("second"), None)
        .await
        .unwrap();

    assert_eq!(repository.thread_mode(first).await.unwrap(), "default");
    assert!(repository.set_thread_mode(first, "plan").await.unwrap());
    assert_eq!(repository.thread_mode(first).await.unwrap(), "plan");

    assert!(repository
        .set_thread_session_name(first, " research ")
        .await
        .unwrap());
    assert_eq!(
        repository
            .thread_session_name(first)
            .await
            .unwrap()
            .as_deref(),
        Some("research")
    );
    let duplicate = repository
        .set_thread_session_name(second, "research")
        .await
        .unwrap_err();
    assert!(duplicate.to_string().contains("already taken"));

    let other_owner = repository.scoped_to("owner-b");
    assert!(!other_owner
        .set_thread_mode(first, "bypassPermissions")
        .await
        .unwrap());
    assert!(!other_owner
        .set_thread_session_name(first, "foreign")
        .await
        .unwrap());
}

#[tokio::test]
async fn thread_attachments_feedback_and_agent_messages_are_owner_scoped() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let repository = SurrealConversationRepository::new(SurrealCoreStore::new(engine), "owner-a");
    let thread_id = ThreadId::new();
    repository
        .create_thread(thread_id, Some("conversation extras"), None)
        .await
        .unwrap();

    let artifact = ThreadArtifactRow {
        id: "artifact_a1".into(),
        thread_id: thread_id.to_string(),
        run_id: Some("run_a1".into()),
        path: "output/report.md".into(),
        kind: Some("markdown".into()),
        bytes: 42,
        created_at: "2026-10-24T00:00:00Z".to_string(),
    };
    repository.insert_thread_artifact(&artifact).await.unwrap();
    assert_eq!(
        repository
            .list_thread_artifacts(&thread_id.to_string(), Some("run_a1"))
            .await
            .unwrap(),
        vec![artifact]
    );

    let feedback = ThreadFeedbackRow {
        id: "feedback_a1".into(),
        thread_id: thread_id.to_string(),
        run_id: Some("external-run-1".into()),
        category: "useful".into(),
        rating: 1,
        comment: Some("clear result".into()),
        created_at: "2026-10-24T00:00:00Z".to_string(),
    };
    repository.insert_thread_feedback(&feedback).await.unwrap();
    assert_eq!(
        repository
            .list_thread_feedback(&thread_id.to_string(), Some("external-run-1"))
            .await
            .unwrap(),
        vec![feedback]
    );

    let upload = ThreadUploadRow {
        id: "upload_a1".into(),
        thread_id: thread_id.to_string(),
        filename: "notes.txt".into(),
        path: "uploads/notes.txt".into(),
        bytes: 5,
        content_type: Some("text/plain".into()),
        created_at: "2026-10-24T00:00:00Z".to_string(),
    };
    repository.insert_thread_upload(&upload).await.unwrap();
    assert_eq!(
        repository
            .list_thread_uploads(&thread_id.to_string())
            .await
            .unwrap(),
        vec![upload]
    );

    let message = ThreadAgentMessageRow {
        id: "agent_message_a1".into(),
        thread_id: thread_id.to_string(),
        from_agent: "planner".into(),
        to_agent: Some("builder".into()),
        kind: "handoff".into(),
        content: "implement the report".into(),
        status: "unread".into(),
        read_at: None,
        acked_at: None,
        created_at: "2026-10-24T00:00:00Z".to_string(),
    };
    repository
        .insert_thread_agent_message(&message)
        .await
        .unwrap();
    assert_eq!(
        repository
            .list_thread_agent_messages(&thread_id.to_string(), Some("builder"))
            .await
            .unwrap(),
        vec![message]
    );
    repository
        .upsert_thread_agent_roster(&thread_id.to_string(), "builder", Some("worker"), "idle")
        .await
        .unwrap();
    assert_eq!(
        repository
            .list_thread_agent_roster(&thread_id.to_string())
            .await
            .unwrap()[0]
            .agent_name,
        "builder"
    );
    repository
        .upsert_thread_agent_roster(&thread_id.to_string(), "builder", None, "working")
        .await
        .unwrap();
    assert_eq!(
        repository
            .list_thread_agent_roster(&thread_id.to_string())
            .await
            .unwrap()[0]
            .status,
        "working"
    );

    let scheduled = ThreadScheduledTaskRow {
        id: "scheduled_a1".into(),
        thread_id: thread_id.to_string(),
        kind: "reminder".into(),
        spec: r#"{"text":"check report"}"#.into(),
        state: "armed".into(),
        due_at: Some("2030-01-01T00:00:00Z".into()),
        last_run_at: None,
        created_at: "2026-10-24T00:00:00Z".to_string(),
    };
    repository
        .insert_thread_scheduled_task(&scheduled)
        .await
        .unwrap();
    assert_eq!(
        repository
            .list_thread_scheduled_tasks(&thread_id.to_string())
            .await
            .unwrap(),
        vec![scheduled]
    );

    let other_owner = repository.scoped_to("owner-b");
    assert!(other_owner
        .list_thread_artifacts(&thread_id.to_string(), None)
        .await
        .is_err());
    assert!(other_owner
        .list_thread_feedback(&thread_id.to_string(), None)
        .await
        .is_err());
    assert!(other_owner
        .list_thread_uploads(&thread_id.to_string())
        .await
        .is_err());
    assert!(other_owner
        .delete_thread_upload(&thread_id.to_string(), "notes.txt")
        .await
        .is_err());
    assert!(other_owner
        .list_thread_agent_messages(&thread_id.to_string(), None)
        .await
        .is_err());
    assert!(other_owner
        .list_thread_scheduled_tasks(&thread_id.to_string())
        .await
        .is_err());
    assert!(other_owner
        .list_thread_agent_roster(&thread_id.to_string())
        .await
        .is_err());
    assert!(!other_owner
        .delete_thread_feedback(&thread_id.to_string(), "feedback_a1")
        .await
        .unwrap_or(false));
    assert_eq!(
        repository
            .list_thread_feedback(&thread_id.to_string(), None)
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(repository
        .delete_thread_upload(&thread_id.to_string(), "notes.txt")
        .await
        .unwrap());
    assert!(repository
        .list_thread_uploads(&thread_id.to_string())
        .await
        .unwrap()
        .is_empty());
}
