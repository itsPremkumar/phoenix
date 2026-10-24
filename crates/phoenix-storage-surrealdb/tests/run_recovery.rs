use phoenix_core::{RunId, RunState, ThreadId};
use phoenix_storage::{ConversationRepository, MessageRow, RunRepository};
use phoenix_storage_surrealdb::{
    ApprovalRecord, SurrealConversationRepository, SurrealCoreStore, SurrealEngine,
    SurrealRunRepository,
};

#[tokio::test]
async fn startup_recovery_pauses_only_resumable_owner_chats_and_fails_closed() {
    let engine = SurrealEngine::open_in_memory().await.unwrap();
    let core = SurrealCoreStore::new(engine);
    let threads = SurrealConversationRepository::new(core.clone(), "owner-a");
    let runs = SurrealRunRepository::new(core.clone(), "owner-a");

    let thread = ThreadId::new();
    threads
        .create_thread(thread, Some("recovery"), None)
        .await
        .unwrap();
    let resumable = RunId::new();
    runs.create_run_with_parent(resumable, thread, "resume me", None)
        .await
        .unwrap();
    runs.transition_state(resumable, RunState::Ready, None)
        .await
        .unwrap();
    runs.transition_state(resumable, RunState::Running, None)
        .await
        .unwrap();
    threads
        .insert_message(&MessageRow {
            id: format!("message-{}", uuid::Uuid::new_v4()),
            thread_id: thread.to_string(),
            role: "user".into(),
            parts: "resume me".into(),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            run_id: Some(resumable.to_string()),
        })
        .await
        .unwrap();

    let ambiguous = RunId::new();
    runs.create_run_with_parent(ambiguous, thread, "fail closed", None)
        .await
        .unwrap();
    runs.transition_state(ambiguous, RunState::Ready, None)
        .await
        .unwrap();
    core.begin_tool_invocation_for_owner(
        &ambiguous.to_string(),
        "owner-a",
        "interrupted-call",
        "write_file",
        "sha256:test",
        false,
    )
    .await
    .unwrap();

    let parked = RunId::new();
    runs.create_run_with_parent(parked, thread, "approval is pending", None)
        .await
        .unwrap();
    runs.transition_state(parked, RunState::Ready, None)
        .await
        .unwrap();
    runs.transition_state(parked, RunState::Running, None)
        .await
        .unwrap();
    let approval_id = format!("approval-{}", uuid::Uuid::new_v4());
    core.create_tool_approval_for_owner(&ApprovalRecord {
        id: surrealdb::types::RecordId::new("approval", approval_id.clone()),
        record_id: approval_id,
        owner_id: "owner-a".into(),
        run_id: Some(surrealdb::types::RecordId::new("run", parked.to_string())),
        thread_id: Some(surrealdb::types::RecordId::new(
            "thread",
            thread.to_string(),
        )),
        call_id: format!("call-{}", uuid::Uuid::new_v4()),
        tool_name: "write_file".into(),
        arguments: Some("{}".into()),
        args_redacted: Some("{}".into()),
        argument_digest: Some("sha256:test".into()),
        risk: Some("high".into()),
        state: "pending".into(),
        decided_by: None,
        decided_at: None,
        expires_at: None,
        consumed_at: None,
        decision_scope: None,
        note: None,
        reason: Some("test approval".into()),
        created_at: surrealdb::types::Datetime::now(),
    })
    .await
    .unwrap();

    let report = runs.recover_in_flight_runs().await.unwrap();
    assert_eq!(report.resumable, 1);
    assert_eq!(report.failed, 1);
    assert_eq!(report.cancelled, 0);
    assert_eq!(
        runs.get_run(resumable).await.unwrap().unwrap().state,
        "paused"
    );
    assert_eq!(
        runs.get_run(ambiguous).await.unwrap().unwrap().state,
        "failed"
    );
    assert_eq!(
        core.indeterminate_tool_invocation_for_owner(
            &ambiguous.to_string(),
            "owner-a",
            "write_file",
            "sha256:test",
        )
        .await
        .unwrap()
        .unwrap()
        .status,
        "indeterminate"
    );
    assert_eq!(
        runs.get_run(parked).await.unwrap().unwrap().state,
        "running"
    );
    assert!(
        runs.list_events_after(resumable, 0, 20)
            .await
            .unwrap()
            .iter()
            .any(|event| event.kind == "run.recovered")
    );

    let other_owner = runs.scoped_to("owner-b");
    let foreign = RunId::new();
    let foreign_thread = ThreadId::new();
    let foreign_threads = SurrealConversationRepository::new(core, "owner-b");
    foreign_threads
        .create_thread(foreign_thread, Some("foreign"), None)
        .await
        .unwrap();
    other_owner
        .create_run_with_parent(foreign, foreign_thread, "foreign work", None)
        .await
        .unwrap();
    let owner_a_report = runs.recover_in_flight_runs().await.unwrap();
    assert_eq!(owner_a_report.failed, 1);
    assert_eq!(
        other_owner.get_run(foreign).await.unwrap().unwrap().state,
        "failed"
    );
}
