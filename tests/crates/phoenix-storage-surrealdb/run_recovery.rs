use phoenix_core::{RunId, RunState, ThreadId};
use phoenix_storage_surrealdb::{
    ApprovalRecord, SurrealConversationRepository, SurrealCoreStore, SurrealEngine,
    SurrealRunRepository,
};
use phoenix_storage_surrealdb::{ConversationRepository, MessageRow, RunRepository};

#[tokio::test]
async fn startup_recovery_pauses_only_resumable_owner_chats_and_fails_closed() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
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
    assert!(runs
        .list_events_after(resumable, 0, 20)
        .await
        .unwrap()
        .iter()
        .any(|event| event.kind == "run.recovered"));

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

fn user_message(thread: ThreadId, run: RunId) -> MessageRow {
    MessageRow {
        id: format!("message-{}", uuid::Uuid::new_v4()),
        thread_id: thread.to_string(),
        role: "user".into(),
        parts: "resume this work".into(),
        tool_calls: None,
        tool_call_id: None,
        name: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        run_id: Some(run.to_string()),
    }
}

#[tokio::test]
async fn resume_predicates_require_a_settled_pause_and_a_clean_owner_scoped_chain() {
    use phoenix_storage_surrealdb::{BotSpec, SurrealRepositories};

    let repositories = SurrealRepositories::open_isolated("resume-owner")
        .await
        .unwrap();
    let core = repositories.core.clone();
    let threads = repositories.conversations.clone();
    let runs = repositories.runs.clone();
    let bots = repositories.bots.clone();

    let thread = ThreadId::new();
    threads
        .create_thread(thread, Some("resume predicates"), None)
        .await
        .unwrap();
    let bot = bots
        .create_bot(BotSpec {
            name: "resume-specialist",
            display_name: None,
            role: "researcher",
            soul: None,
            model: None,
            department: None,
            capabilities: &[],
            toolsets: &[],
            skills: &[],
            budget: None,
            max_concurrency: 1,
            metadata: None,
            actor: "test",
        })
        .await
        .unwrap();

    // A root chat and its subagent, both interrupted while running.
    let root = RunId::new();
    runs.create_run_with_parent(root, thread, "root work", None)
        .await
        .unwrap();
    runs.transition_state(root, RunState::Ready, None)
        .await
        .unwrap();
    runs.transition_state(root, RunState::Running, None)
        .await
        .unwrap();
    threads
        .insert_message(&user_message(thread, root))
        .await
        .unwrap();
    let child = RunId::new();
    runs.create_run_with_parent(child, thread, "child work", Some(root))
        .await
        .unwrap();
    runs.set_run_agent(child, &bot.id).await.unwrap();
    runs.transition_state(child, RunState::Ready, None)
        .await
        .unwrap();
    runs.transition_state(child, RunState::Running, None)
        .await
        .unwrap();
    threads
        .insert_message(&user_message(thread, child))
        .await
        .unwrap();

    // A run that is still in flight is never admitted, and another owner
    // cannot even see the chain.
    assert!(!runs.is_resumable_root_chat(root).await.unwrap());
    assert!(!runs.is_resumable_subagent(child).await.unwrap());
    assert!(!runs
        .scoped_to("other-owner")
        .is_resumable_subagent(child)
        .await
        .unwrap());

    let report = runs.recover_in_flight_runs().await.unwrap();
    assert_eq!(report.resumable, 2);
    assert_eq!(runs.get_run(root).await.unwrap().unwrap().state, "paused");
    assert_eq!(runs.get_run(child).await.unwrap().unwrap().state, "paused");
    assert!(runs.is_resumable_root_chat(root).await.unwrap());
    assert!(runs.is_resumable_subagent(child).await.unwrap());

    // A paused bot identity is not dispatchable, so the subagent is refused
    // until it is resumed.
    bots.pause_bot(&bot.id, "test pause", "test").await.unwrap();
    assert!(!runs.is_resumable_subagent(child).await.unwrap());
    bots.resume_bot(&bot.id, "test").await.unwrap();
    assert!(runs.is_resumable_subagent(child).await.unwrap());

    // A run waiting on a tool approval continues through the approval.
    let approval_id = format!("approval-{}", uuid::Uuid::new_v4());
    core.create_tool_approval_for_owner(&ApprovalRecord {
        id: surrealdb::types::RecordId::new("approval", approval_id.clone()),
        record_id: approval_id.clone(),
        owner_id: "resume-owner".into(),
        run_id: Some(surrealdb::types::RecordId::new("run", child.to_string())),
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
        reason: Some("resume fixture".into()),
        created_at: surrealdb::types::Datetime::now(),
    })
    .await
    .unwrap();
    assert!(!runs.is_resumable_subagent(child).await.unwrap());
    core.engine()
        .execute_with(
            "UPDATE $approval SET state = 'expired' WHERE owner_id = $owner;",
            vec![
                (
                    "approval",
                    phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                        "approval",
                        approval_id,
                    )),
                ),
                (
                    "owner",
                    phoenix_storage_surrealdb::engine::value("resume-owner".to_string()),
                ),
            ],
        )
        .await
        .unwrap();
    assert!(runs.is_resumable_subagent(child).await.unwrap());

    // A run already claimed by a durable task must not resume outside its
    // claim. The relation row is the fixture: the real claim path is covered
    // by the task repository tests.
    core.engine()
        .execute_with(
            "RELATE $task->task_run->$run SET owner_id = $owner, attempt = 1, created_at = time::now();",
            vec![
                (
                    "task",
                    phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                        "task",
                        "resume-fixture-task",
                    )),
                ),
                (
                    "run",
                    phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                        "run",
                        child.to_string(),
                    )),
                ),
                (
                    "owner",
                    phoenix_storage_surrealdb::engine::value("resume-owner".to_string()),
                ),
            ],
        )
        .await
        .unwrap();
    assert!(!runs.is_resumable_subagent(child).await.unwrap());
    core.engine()
        .execute_with(
            "DELETE task_run WHERE owner_id = $owner;",
            vec![(
                "owner",
                phoenix_storage_surrealdb::engine::value("resume-owner".to_string()),
            )],
        )
        .await
        .unwrap();
    assert!(runs.is_resumable_subagent(child).await.unwrap());

    // Root-chat disqualifiers, one run each.
    let paused_root = async |label: &str| {
        let run = RunId::new();
        runs.create_run_with_parent(run, thread, label, None)
            .await
            .unwrap();
        runs.transition_state(run, RunState::Ready, None)
            .await
            .unwrap();
        runs.transition_state(run, RunState::Running, None)
            .await
            .unwrap();
        runs.transition_state(run, RunState::Paused, None)
            .await
            .unwrap();
        run
    };
    let bare = paused_root("no transcript").await;
    assert!(!runs.is_resumable_root_chat(bare).await.unwrap());
    let cancellable = paused_root("cancelled").await;
    threads
        .insert_message(&user_message(thread, cancellable))
        .await
        .unwrap();
    assert!(runs.is_resumable_root_chat(cancellable).await.unwrap());
    core.engine()
        .execute_with(
            "UPDATE $run SET cancel_requested = true WHERE owner_id = $owner;",
            vec![
                (
                    "run",
                    phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                        "run",
                        cancellable.to_string(),
                    )),
                ),
                (
                    "owner",
                    phoenix_storage_surrealdb::engine::value("resume-owner".to_string()),
                ),
            ],
        )
        .await
        .unwrap();
    assert!(!runs.is_resumable_root_chat(cancellable).await.unwrap());
}
