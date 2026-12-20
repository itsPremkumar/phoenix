use phoenix_core::{AuditActor, AuditEvent, AuditKind, AuditOutcome};
use phoenix_storage_surrealdb::AuditReadRepository;
use phoenix_storage_surrealdb::{SurrealAuditRepository, SurrealCoreStore, SurrealEngine};

fn event(id: &str, source: &str, sequence: i64) -> AuditEvent {
    AuditEvent {
        id: id.to_string(),
        at: chrono::Utc::now().to_rfc3339(),
        kind: AuditKind::ToolAction,
        outcome: AuditOutcome::Succeeded,
        action: "tool.invoke".into(),
        actor: AuditActor::User,
        actor_id: "user-1".into(),
        agent_id: Some("agent-1".into()),
        session_id: Some("session-1".into()),
        run_id: Some("run-1".into()),
        tool_name: Some("search".into()),
        tool_call_id: Some("call-1".into()),
        summary: "searched the local index".into(),
        source_id: source.to_string(),
        source_sequence: sequence,
        detail: None,
    }
}

#[tokio::test]
async fn append_is_complete_idempotent_owner_checked_and_cursor_ordered() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let core = SurrealCoreStore::new(engine);
    let repository = SurrealAuditRepository::new(core);
    let first = event("audit-full-1", "source-1", 1);

    assert_eq!(repository.append("owner-1", &first).await.unwrap(), 1);
    assert_eq!(repository.append("owner-1", &first).await.unwrap(), 1);
    assert!(repository.append("owner-2", &first).await.is_err());

    let second = event("audit-full-2", "source-1", 2);
    assert_eq!(repository.append("owner-1", &second).await.unwrap(), 2);
    assert_eq!(repository.latest_cursor().await.unwrap(), 2);

    let rows = repository
        .list_after(0, 10, Some(AuditKind::ToolAction))
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].seq, 1);
    assert_eq!(rows[0].id, "audit-full-1");
    assert_eq!(rows[0].actor, "user");
    assert_eq!(rows[0].actor_id, "user-1");
    assert_eq!(rows[0].tool_name.as_deref(), Some("search"));
    assert_eq!(rows[0].source_sequence, 1);

    let recent = repository.list_recent(2).await.unwrap();
    assert_eq!(recent[0].seq, 2);
    assert_eq!(recent[1].seq, 1);
    assert_eq!(
        repository.get("audit-full-2").await.unwrap().unwrap().seq,
        2
    );
}

#[tokio::test]
async fn source_replay_key_cannot_be_reclaimed_by_another_event_id() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let core = SurrealCoreStore::new(engine);
    let repository = SurrealAuditRepository::new(core);
    let first = event("audit-first", "source-duplicate", 3);
    repository.append("owner-1", &first).await.unwrap();

    let replay = event("audit-second", "source-duplicate", 3);
    assert_eq!(repository.append("owner-1", &replay).await.unwrap(), 1);
    assert_eq!(repository.latest_cursor().await.unwrap(), 1);
    assert_eq!(repository.get("audit-second").await.unwrap(), None);
}
