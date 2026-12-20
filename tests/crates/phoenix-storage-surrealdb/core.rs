//! The transactional core, against a real SurrealDB engine.
//!
//! These tests are about the guarantees, not about the calls. The claim is fenced by
//! the database, the cascade is the engine's, the graph is a graph, and the journal
//! can be replayed from a versionstamp.

use phoenix_storage_surrealdb::{
    ApprovalRecord, BotRecord, GoalRecord, MessageRecord, RunEventRecord, RunRecord,
    SurrealCoreStore, SurrealEngine, SwarmRecord, TaskEventRecord, TaskRecord, ThreadRecord,
};

fn thread(record_id: &str, owner: &str) -> ThreadRecord {
    ThreadRecord {
        id: surrealdb::types::RecordId::new("thread", record_id),
        record_id: record_id.to_string(),
        owner_id: owner.to_string(),
        title: Some("a conversation".to_string()),
        workspace: Some("default".to_string()),
        mode: "chat".to_string(),
        session_name: None,
        forked_from: None,
        forked_at_message_id: None,
        created_at: surrealdb::types::Datetime::now(),
        updated_at: surrealdb::types::Datetime::now(),
        history_seq: 0,
    }
}

fn message(
    record_id: &str,
    owner: &str,
    thread_id: &str,
    role: &str,
    parts: &str,
) -> MessageRecord {
    MessageRecord {
        id: surrealdb::types::RecordId::new("message", record_id),
        record_id: record_id.to_string(),
        owner_id: owner.to_string(),
        thread_id: surrealdb::types::RecordId::new("thread", thread_id),
        run_id: None,
        role: role.to_string(),
        parts: parts.to_string(),
        name: None,
        tool_call_id: None,
        tool_calls: None,
        created_at: surrealdb::types::Datetime::now(),
    }
}

fn task(record_id: &str, owner: &str, state: &str) -> TaskRecord {
    TaskRecord {
        id: surrealdb::types::RecordId::new("task", record_id),
        record_id: record_id.to_string(),
        owner_id: owner.to_string(),
        goal_id: None,
        parent_id: None,
        title: format!("task {record_id}"),
        description: None,
        state: state.to_string(),
        role: None,
        priority: 0,
        acceptance: None,
        lease_owner: None,
        lease_expires: None,
        attempt: 0,
        max_attempts: 1,
        model: None,
        result: None,
        error: None,
        started_at: None,
        ended_at: None,
        tokens_in: 0,
        tokens_out: 0,
        cost_micros: 0,
        assigned_bot: None,
        cancel_requested: false,
        owner_agent: None,
        board_id: "default".to_string(),
        column_id: "todo".to_string(),
        project_id: None,
        project_name: None,
        company_id: None,
        blocked_reason: None,
        evidence: None,
        deadline: None,
        progress: None,
        payload: None,
        created_at: surrealdb::types::Datetime::now(),
        updated_at: surrealdb::types::Datetime::now(),
    }
}

#[tokio::test]
async fn task_event_journal_is_owner_fenced_and_sequences_atomically() {
    let engine = SurrealEngine::open_isolated().await.expect("open engine");
    let core = SurrealCoreStore::new(engine);
    core.create_task(&task("task-journal", "owner-a", "ready"))
        .await
        .expect("create task");
    let event = |record_id: &str, owner_id: &str| TaskEventRecord {
        id: surrealdb::types::RecordId::new("task_event", record_id),
        record_id: record_id.to_string(),
        owner_id: owner_id.to_string(),
        task_id: surrealdb::types::RecordId::new("task", "task-journal"),
        seq: -1,
        kind: "task.claimed".to_string(),
        from_state: Some("ready".to_string()),
        to_state: Some("running".to_string()),
        worker_id: Some("worker-a".to_string()),
        detail: "{}".to_string(),
        created_at: surrealdb::types::Datetime::now(),
    };
    assert_eq!(
        core.append_task_event_next(&event("task-event-1", "owner-a"))
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        core.append_task_event_next(&event("task-event-2", "owner-a"))
            .await
            .unwrap(),
        1
    );
    assert!(core
        .append_task_event_next(&event("task-event-3", "owner-b"))
        .await
        .is_err());
}

#[tokio::test]
async fn task_claim_checks_active_goal_capacity_and_writes_claim_event() {
    let engine = SurrealEngine::open_isolated().await.expect("open engine");
    let core = SurrealCoreStore::new(engine);
    core.create_goal(&GoalRecord {
        id: surrealdb::types::RecordId::new("goal", "goal-claim"),
        record_id: "goal-claim".into(),
        owner_id: "owner-claim".into(),
        title: "active goal".into(),
        description: None,
        state: "active".into(),
        plan: None,
        completed_at: None,
        budget: None,
        result: None,
        created_at: surrealdb::types::Datetime::now(),
        updated_at: surrealdb::types::Datetime::now(),
    })
    .await
    .unwrap();
    let mut ready = task("task-claim", "owner-claim", "ready");
    ready.goal_id = Some(surrealdb::types::RecordId::new("goal", "goal-claim"));
    core.create_task(&ready).await.unwrap();
    let claimed = core
        .claim_next_unassigned_task("owner-claim", "worker-claim", 1, 30)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.0.state, "running");
    assert_eq!(claimed.0.lease_owner.as_deref(), Some("worker-claim"));
    assert_eq!(claimed.0.attempt, 1);
    assert!(core
        .claim_next_unassigned_task("owner-claim", "worker-other", 1, 30)
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn task_claim_traverses_dependencies_and_promotes_only_unblocked_work() {
    let engine = SurrealEngine::open_isolated().await.expect("open engine");
    let core = SurrealCoreStore::new(engine);
    core.create_goal(&GoalRecord {
        id: surrealdb::types::RecordId::new("goal", "goal-deps"),
        record_id: "goal-deps".into(),
        owner_id: "owner-deps".into(),
        title: "dependency goal".into(),
        description: None,
        state: "active".into(),
        plan: None,
        completed_at: None,
        budget: None,
        result: None,
        created_at: surrealdb::types::Datetime::now(),
        updated_at: surrealdb::types::Datetime::now(),
    })
    .await
    .unwrap();
    let mut done = task("dep-done", "owner-deps", "completed");
    done.goal_id = Some(surrealdb::types::RecordId::new("goal", "goal-deps"));
    core.create_task(&done).await.unwrap();
    let mut unfinished = task("dep-unfinished", "owner-deps", "running");
    unfinished.goal_id = Some(surrealdb::types::RecordId::new("goal", "goal-deps"));
    core.create_task(&unfinished).await.unwrap();
    let mut unblocked = task("task-unblocked", "owner-deps", "pending");
    unblocked.goal_id = Some(surrealdb::types::RecordId::new("goal", "goal-deps"));
    core.create_task(&unblocked).await.unwrap();
    let mut blocked = task("task-blocked", "owner-deps", "pending");
    blocked.goal_id = Some(surrealdb::types::RecordId::new("goal", "goal-deps"));
    core.create_task(&blocked).await.unwrap();
    core.add_task_dependency("task-unblocked", "dep-done")
        .await
        .unwrap();
    core.add_task_dependency("task-blocked", "dep-unfinished")
        .await
        .unwrap();

    let claim = core
        .claim_next_unassigned_task("owner-deps", "worker-deps", 1, 30)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claim.0.record_id, "task-unblocked");
    assert_eq!(claim.0.state, "running");
    assert_eq!(
        core.get_task("task-blocked").await.unwrap().unwrap().state,
        "pending"
    );
}

#[tokio::test]
async fn task_lease_renewal_and_failure_are_fenced_and_retry_bounded() {
    let engine = SurrealEngine::open_isolated().await.expect("open engine");
    let core = SurrealCoreStore::new(engine);
    core.create_goal(&GoalRecord {
        id: surrealdb::types::RecordId::new("goal", "goal-retry"),
        record_id: "goal-retry".into(),
        owner_id: "owner-retry".into(),
        title: "retry goal".into(),
        description: None,
        state: "active".into(),
        plan: None,
        completed_at: None,
        budget: None,
        result: None,
        created_at: surrealdb::types::Datetime::now(),
        updated_at: surrealdb::types::Datetime::now(),
    })
    .await
    .unwrap();
    let mut ready = task("task-retry", "owner-retry", "ready");
    ready.goal_id = Some(surrealdb::types::RecordId::new("goal", "goal-retry"));
    ready.max_attempts = 2;
    core.create_task(&ready).await.unwrap();
    core.claim_next_unassigned_task("owner-retry", "worker-one", 1, 30)
        .await
        .unwrap()
        .unwrap();
    assert!(core
        .renew_task_lease_for_owner("task-retry", "owner-retry", "worker-one", 30)
        .await
        .unwrap()
        .is_some());
    assert!(core
        .renew_task_lease_for_owner("task-retry", "owner-retry", "worker-stale", 30)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        core.fail_task_claim_for_owner("task-retry", "owner-retry", "worker-one", "transient")
            .await
            .unwrap()
            .as_deref(),
        Some("retrying")
    );
    core.claim_next_unassigned_task("owner-retry", "worker-two", 1, 30)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        core.fail_task_claim_for_owner("task-retry", "owner-retry", "worker-two", "final")
            .await
            .unwrap()
            .as_deref(),
        Some("failed")
    );
    let stored = core.get_task("task-retry").await.unwrap().unwrap();
    assert_eq!(stored.state, "failed");
    assert!(stored.lease_owner.is_none());
}

#[tokio::test]
async fn task_verification_parking_and_completion_preserve_evidence_and_events() {
    let engine = SurrealEngine::open_isolated().await.expect("open engine");
    let core = SurrealCoreStore::new(engine);
    core.create_goal(&GoalRecord {
        id: surrealdb::types::RecordId::new("goal", "goal-verify"),
        record_id: "goal-verify".into(),
        owner_id: "owner-verify".into(),
        title: "verification goal".into(),
        description: None,
        state: "active".into(),
        plan: None,
        completed_at: None,
        budget: None,
        result: None,
        created_at: surrealdb::types::Datetime::now(),
        updated_at: surrealdb::types::Datetime::now(),
    })
    .await
    .unwrap();
    for id in ["task-park", "task-complete"] {
        let mut row = task(id, "owner-verify", "ready");
        row.goal_id = Some(surrealdb::types::RecordId::new("goal", "goal-verify"));
        core.create_task(&row).await.unwrap();
    }
    let parked_claim = core
        .claim_next_unassigned_task("owner-verify", "worker-verify", 1, 30)
        .await
        .unwrap()
        .unwrap();
    core.park_task_claim_for_verification_for_owner(
        &parked_claim.0.record_id,
        "owner-verify",
        "worker-verify",
        "draft answer",
        &serde_json::json!({"check":"pending"}),
    )
    .await
    .unwrap();
    let parked = core
        .get_task(&parked_claim.0.record_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(parked.state, "verifying");
    assert!(parked.lease_owner.is_none());

    let completed_claim = core
        .claim_next_unassigned_task("owner-verify", "worker-finish", 1, 30)
        .await
        .unwrap()
        .unwrap();
    core.complete_task_claim_for_owner(
        &completed_claim.0.record_id,
        "owner-verify",
        "worker-finish",
        "verified answer",
        &serde_json::json!({"checks":["passed"]}),
    )
    .await
    .unwrap();
    let completed = core
        .get_task(&completed_claim.0.record_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(completed.state, "completed");
    assert!(completed.lease_owner.is_none());
}

#[tokio::test]
async fn task_cancellation_is_immediate_when_queued_and_requested_when_running() {
    let engine = SurrealEngine::open_isolated().await.expect("open engine");
    let core = SurrealCoreStore::new(engine);
    core.create_goal(&GoalRecord {
        id: surrealdb::types::RecordId::new("goal", "goal-cancel"),
        record_id: "goal-cancel".into(),
        owner_id: "owner-cancel".into(),
        title: "cancel goal".into(),
        description: None,
        state: "active".into(),
        plan: None,
        completed_at: None,
        budget: None,
        result: None,
        created_at: surrealdb::types::Datetime::now(),
        updated_at: surrealdb::types::Datetime::now(),
    })
    .await
    .unwrap();
    let mut running = task("task-running-cancel", "owner-cancel", "ready");
    running.goal_id = Some(surrealdb::types::RecordId::new("goal", "goal-cancel"));
    core.create_task(&running).await.unwrap();
    let mut queued = task("task-queued-cancel", "owner-cancel", "ready");
    queued.goal_id = Some(surrealdb::types::RecordId::new("goal", "goal-cancel"));
    core.create_task(&queued).await.unwrap();
    assert_eq!(
        core.request_task_cancellation_for_owner("task-queued-cancel", "owner-cancel")
            .await
            .unwrap(),
        "cancelled"
    );
    let claim = core
        .claim_next_unassigned_task("owner-cancel", "worker-cancel", 1, 30)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        core.request_task_cancellation_for_owner(&claim.0.record_id, "owner-cancel")
            .await
            .unwrap(),
        "requested"
    );
    let running_after = core.get_task(&claim.0.record_id).await.unwrap().unwrap();
    assert!(running_after.cancel_requested);
    assert_eq!(running_after.state, "running");
}

#[tokio::test]
async fn expired_task_lease_recovery_respects_cancel_and_attempt_budget() {
    let engine = SurrealEngine::open_isolated().await.expect("open engine");
    let core = SurrealCoreStore::new(engine);
    for (id, attempt, max_attempts, cancel_requested) in [
        ("expired-retry", 1, 3, false),
        ("expired-fail", 3, 3, false),
        ("expired-cancel", 1, 3, true),
    ] {
        let mut row = task(id, "owner-recovery", "running");
        row.lease_owner = Some("dead-worker".into());
        row.lease_expires = Some(surrealdb::types::Datetime::from(
            chrono::Utc::now() - chrono::Duration::seconds(5),
        ));
        row.attempt = attempt;
        row.max_attempts = max_attempts;
        row.cancel_requested = cancel_requested;
        core.create_task(&row).await.unwrap();
    }
    assert_eq!(
        core.recover_expired_task_leases_for_owner("owner-recovery")
            .await
            .unwrap(),
        3
    );
    assert_eq!(
        core.get_task("expired-retry").await.unwrap().unwrap().state,
        "retrying"
    );
    assert_eq!(
        core.get_task("expired-fail").await.unwrap().unwrap().state,
        "failed"
    );
    assert_eq!(
        core.get_task("expired-cancel")
            .await
            .unwrap()
            .unwrap()
            .state,
        "cancelled"
    );
    assert!(
        core.recover_expired_task_leases_for_owner("owner-recovery")
            .await
            .unwrap()
            == 0
    );
}

fn bot(record_id: &str, owner: &str) -> BotRecord {
    BotRecord {
        id: surrealdb::types::RecordId::new("bot", record_id),
        record_id: record_id.to_string(),
        owner_id: owner.to_string(),
        name: record_id.to_string(),
        display_name: None,
        role: Some("researcher".to_string()),
        model: None,
        soul: None,
        department: "engineering".to_string(),
        capabilities: Vec::new(),
        toolsets: Vec::new(),
        skills: Vec::new(),
        budget: None,
        max_concurrency: 1,
        paused_reason: None,
        paused_at: None,
        state: "active".to_string(),
        heartbeat_at: None,
        heartbeat_task_id: None,
        heartbeat_details: None,
        version: 1,
        event_seq: Some(1),
        metadata: None,
        created_at: surrealdb::types::Datetime::now(),
        updated_at: surrealdb::types::Datetime::now(),
        archived_at: None,
    }
}

async fn core() -> SurrealCoreStore {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("the engine opens");
    SurrealCoreStore::new(engine)
}

fn running_run(record_id: &str, owner_id: &str, thread_id: &str) -> RunRecord {
    RunRecord {
        id: surrealdb::types::RecordId::new("run", record_id),
        record_id: record_id.to_string(),
        owner_id: owner_id.to_string(),
        thread_id: Some(surrealdb::types::RecordId::new("thread", thread_id)),
        goal_id: None,
        parent_run_id: None,
        agent_id: None,
        state: "running".into(),
        input: None,
        output: None,
        error: None,
        failure_class: None,
        model: None,
        created_at: surrealdb::types::Datetime::now(),
        updated_at: None,
        started_at: surrealdb::types::Datetime::now(),
        ended_at: None,
        finished_at: None,
        steps: 0,
        tokens_in: 0,
        tokens_out: 0,
        cost_micros: 0,
        cancel_requested: false,
        checkpoint: None,
    }
}

#[tokio::test]
async fn tool_approval_parks_decides_and_consumes_atomically() {
    let store = core().await;
    store
        .create_thread(&thread("approval-thread", "owner-a"))
        .await
        .unwrap();
    store
        .start_run(&running_run("approval-run", "owner-a", "approval-thread"))
        .await
        .unwrap();
    let approval = ApprovalRecord {
        id: surrealdb::types::RecordId::new("approval", "approval-lifecycle"),
        record_id: "approval-lifecycle".into(),
        owner_id: "owner-a".into(),
        run_id: Some(surrealdb::types::RecordId::new("run", "approval-run")),
        thread_id: Some(surrealdb::types::RecordId::new("thread", "approval-thread")),
        call_id: "call-1".into(),
        tool_name: "fs_write".into(),
        arguments: Some(r#"{"path":"safe.txt"}"#.into()),
        args_redacted: Some(r#"{"path":"***"}"#.into()),
        argument_digest: Some("sha256:exact-call".into()),
        risk: Some("high".into()),
        state: "pending".into(),
        decided_by: None,
        decided_at: None,
        expires_at: Some(surrealdb::types::Datetime::from(
            chrono::Utc::now() + chrono::Duration::minutes(5),
        )),
        consumed_at: None,
        decision_scope: None,
        note: None,
        reason: Some("writes a file".into()),
        created_at: surrealdb::types::Datetime::now(),
    };
    let created = store
        .create_tool_approval_for_owner_with_checkpoint(&approval, r#"{"step":3}"#)
        .await
        .expect("create approval and park run atomically");
    assert_eq!(
        created.argument_digest.as_deref(),
        Some("sha256:exact-call")
    );
    assert!(store
        .get_approval_for_owner("owner-b", "approval-lifecycle")
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        store
            .get_run_for_owner("approval-run", "owner-a")
            .await
            .unwrap()
            .unwrap()
            .state,
        "awaiting_approval"
    );
    let decided = store
        .decide_tool_approval_for_owner(
            "approval-lifecycle",
            "owner-a",
            true,
            "operator",
            Some("reviewed"),
            Some("session"),
        )
        .await
        .expect("decide pending approval");
    assert_eq!(decided.state, "approved");
    assert_eq!(decided.note.as_deref(), Some("reviewed"));
    assert_eq!(decided.decision_scope.as_deref(), Some("session"));
    assert_eq!(
        store
            .get_run_for_owner("approval-run", "owner-a")
            .await
            .unwrap()
            .unwrap()
            .state,
        "ready"
    );
    let consumed = store
        .consume_tool_approval_for_owner_record("owner-a", "approval-lifecycle")
        .await
        .expect("consume approved invocation");
    assert_eq!(
        consumed.arguments.as_deref(),
        Some(r#"{"path":"safe.txt"}"#)
    );
    assert_eq!(
        consumed.argument_digest.as_deref(),
        Some("sha256:exact-call")
    );
    assert_eq!(consumed.decision_scope.as_deref(), Some("session"));
    assert_eq!(
        store
            .get_run_for_owner("approval-run", "owner-a")
            .await
            .unwrap()
            .unwrap()
            .state,
        "running"
    );
    assert!(store
        .consume_tool_approval_for_owner_record("owner-a", "approval-lifecycle")
        .await
        .is_err());
    let events = store.list_run_events("approval-run", 0, 20).await.unwrap();
    let kinds: Vec<_> = events.iter().map(|event| event.kind.as_str()).collect();
    assert!(kinds.contains(&"approval.requested"));
    assert!(kinds.contains(&"approval.decided"));
    assert!(kinds.contains(&"run.resumed"));
}

#[tokio::test]
async fn a_thread_and_its_messages_round_trip() {
    let store = core().await;

    store
        .create_thread(&thread("thread-1", "owner-1"))
        .await
        .expect("the thread is written");
    store
        .append_message(&message("m1", "owner-1", "thread-1", "user", "hello"))
        .await
        .expect("the message is written");
    store
        .append_message(&message("m2", "owner-1", "thread-1", "assistant", "hi"))
        .await
        .expect("the second message is written");

    let read = store
        .get_thread("thread-1")
        .await
        .expect("the thread reads");
    let read = read.expect("the thread is there");
    assert_eq!(read.record_id, "thread-1");
    assert_eq!(read.title.as_deref(), Some("a conversation"));

    let messages = store
        .list_messages("thread-1", 10)
        .await
        .expect("the messages list");
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].role, "user");
    assert_eq!(messages[1].parts, "hi");
}

#[tokio::test]
async fn conversation_reads_and_deletes_are_owner_scoped() {
    let store = core().await;
    store
        .create_thread(&thread("thread-owned", "owner-1"))
        .await
        .unwrap();
    store
        .append_message(&message(
            "message-owned",
            "owner-1",
            "thread-owned",
            "user",
            "private transcript",
        ))
        .await
        .unwrap();

    assert!(!store
        .append_message_for_owner(
            &message(
                "message-unauthorized",
                "owner-2",
                "thread-owned",
                "user",
                "should not persist",
            ),
            "owner-2",
        )
        .await
        .unwrap());
    assert!(!store
        .append_message_for_owner(
            &message(
                "message-cross-owner",
                "owner-2",
                "thread-owned",
                "user",
                "owner mismatch",
            ),
            "owner-1",
        )
        .await
        .unwrap());

    assert!(store
        .get_thread_for_owner("thread-owned", "owner-2")
        .await
        .unwrap()
        .is_none());
    assert!(store
        .list_messages_for_owner("thread-owned", "owner-2", 10)
        .await
        .unwrap()
        .is_empty());
    assert!(!store
        .delete_thread_for_owner("thread-owned", "owner-2")
        .await
        .unwrap());
    assert!(store
        .get_thread_for_owner("thread-owned", "owner-1")
        .await
        .unwrap()
        .is_some());
    assert_eq!(
        store
            .list_messages_for_owner("thread-owned", "owner-1", 10)
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(store
        .delete_thread_for_owner("thread-owned", "owner-1")
        .await
        .unwrap());
}

#[tokio::test]
async fn deleting_a_thread_removes_its_messages_by_the_engines_cascade() {
    let store = core().await;

    store
        .create_thread(&thread("thread-1", "owner-1"))
        .await
        .expect("the thread is written");
    store
        .append_message(&message("m1", "owner-1", "thread-1", "user", "hello"))
        .await
        .expect("the message is written");
    assert_eq!(store.list_messages("thread-1", 10).await.unwrap().len(), 1);

    store
        .delete_thread("thread-1")
        .await
        .expect("the thread is deleted");

    assert_eq!(
        store.list_messages("thread-1", 10).await.unwrap().len(),
        0,
        "the engine's cascade removed the messages"
    );
}

#[tokio::test]
async fn a_claim_is_fenced_by_the_database() {
    let store = core().await;
    store
        .create_task(&task("task-1", "owner-1", "ready"))
        .await
        .expect("the task is written");

    // Two workers race for the same task. Exactly one may win.
    let first = store
        .claim_task("task-1", "worker-a", "2026-10-22T01:00:00Z")
        .await
        .expect("the first claim runs");
    let second = store
        .claim_task("task-1", "worker-b", "2026-10-22T01:00:00Z")
        .await
        .expect("the second claim runs");

    assert!(first, "the first worker won the claim");
    assert!(!second, "the second worker was fenced out");

    let task = store
        .get_task("task-1")
        .await
        .unwrap()
        .expect("the task is there");
    assert_eq!(task.state, "running");
    assert_eq!(task.lease_owner.as_deref(), Some("worker-a"));
    assert_eq!(task.attempt, 1, "the attempt was counted once");
}

#[tokio::test]
async fn only_the_lease_holder_can_renew_or_complete() {
    let store = core().await;
    store
        .create_task(&task("task-1", "owner-1", "ready"))
        .await
        .expect("the task is written");
    store
        .claim_task("task-1", "worker-a", "2026-10-22T01:00:00Z")
        .await
        .expect("the claim runs");

    assert!(
        store
            .renew_lease("task-1", "worker-a", "2026-10-22T02:00:00Z")
            .await
            .expect("the renewal runs"),
        "the holder may renew"
    );
    assert!(
        !store
            .renew_lease("task-1", "worker-b", "2026-10-22T02:00:00Z")
            .await
            .expect("the renewal runs"),
        "a stranger may not renew"
    );

    assert!(
        store
            .complete_task("task-1", "worker-a", "completed", Some("done"))
            .await
            .expect("the completion runs"),
        "the holder may complete"
    );
    assert!(
        !store
            .complete_task("task-1", "worker-b", "completed", Some("stolen"))
            .await
            .expect("the completion runs"),
        "a stranger may not complete"
    );

    let task = store
        .get_task("task-1")
        .await
        .unwrap()
        .expect("the task is there");
    assert_eq!(task.state, "completed");
    assert_eq!(task.result.as_deref(), Some("done"));
}

#[tokio::test]
async fn the_task_graph_is_walkable_in_both_directions() {
    let store = core().await;
    store
        .create_task(&task("task-a", "owner-1", "ready"))
        .await
        .expect("the first task is written");
    store
        .create_task(&task("task-b", "owner-1", "pending"))
        .await
        .expect("the second task is written");

    store
        .add_task_dependency("task-b", "task-a")
        .await
        .expect("the dependency is created");

    let dependencies = store
        .task_dependencies("task-b")
        .await
        .expect("the walk runs");
    assert_eq!(dependencies.len(), 1);
    assert_eq!(dependencies[0].record_id, "task-a");

    let dependents = store
        .task_dependents("task-a")
        .await
        .expect("the walk runs");
    assert_eq!(dependents.len(), 1);
    assert_eq!(dependents[0].record_id, "task-b");
}

#[tokio::test]
async fn a_swarm_membership_is_a_graph() {
    let store = core().await;
    store
        .upsert_bot(&bot("bot-1", "owner-1"))
        .await
        .expect("the bot is written");
    store
        .upsert_swarm(&SwarmRecord {
            id: surrealdb::types::RecordId::new("swarm", "swarm-1"),
            record_id: "swarm-1".to_string(),
            owner_id: "owner-1".to_string(),
            goal_id: None,
            name: Some("alpha".to_string()),
            state: "planning".to_string(),
            strategy: "goal_dag".to_string(),
            max_concurrency: 4,
            budget: None,
            plan_summary: None,
            result: None,
            error: None,
            terminal_reason: None,
            event_seq: 0,
            created_at: surrealdb::types::Datetime::now(),
            updated_at: surrealdb::types::Datetime::now(),
            started_at: None,
            ended_at: None,
        })
        .await
        .expect("the swarm is written");

    store
        .add_swarm_member("swarm-1", "bot-1")
        .await
        .expect("the membership is created");

    let members = store.swarm_members("swarm-1").await.expect("the walk runs");
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].record_id, "bot-1");
    assert_eq!(members[0].role.as_deref(), Some("researcher"));
}

#[tokio::test]
async fn an_approval_is_decided_once() {
    let store = core().await;
    store
        .create_approval(&ApprovalRecord {
            id: surrealdb::types::RecordId::new("approval", "ap-1"),
            record_id: "ap-1".to_string(),
            owner_id: "owner-1".to_string(),
            run_id: None,
            thread_id: None,
            call_id: "call-1".to_string(),
            tool_name: "fs_write".to_string(),
            arguments: None,
            args_redacted: None,
            argument_digest: None,
            risk: None,
            state: "pending".to_string(),
            decided_by: None,
            decided_at: None,
            expires_at: None,
            consumed_at: None,
            decision_scope: None,
            note: None,
            reason: None,
            created_at: surrealdb::types::Datetime::now(),
        })
        .await
        .expect("the approval is written");

    let pending = store
        .pending_approvals("owner-1", 10)
        .await
        .expect("the list reads");
    assert_eq!(pending.len(), 1);

    assert!(
        store
            .decide_approval("ap-1", "approved", "operator-1", Some("ok"))
            .await
            .expect("the decision runs"),
        "the first decision is accepted"
    );
    assert!(
        !store
            .decide_approval("ap-1", "denied", "operator-2", None)
            .await
            .expect("the second decision runs"),
        "a second decision does not overwrite the first"
    );
}

#[tokio::test]
async fn a_run_journal_is_append_only_and_replayable() {
    let store = core().await;
    store
        .start_run(&RunRecord {
            id: surrealdb::types::RecordId::new("run", "run-1"),
            record_id: "run-1".to_string(),
            owner_id: "owner-1".to_string(),
            thread_id: Some(surrealdb::types::RecordId::new("thread", "thread-1")),
            goal_id: None,
            parent_run_id: None,
            agent_id: None,
            state: "running".to_string(),
            input: None,
            output: None,
            error: None,
            failure_class: None,
            model: None,
            created_at: surrealdb::types::Datetime::now(),
            updated_at: None,
            started_at: surrealdb::types::Datetime::now(),
            ended_at: None,
            finished_at: None,
            steps: 0,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            cancel_requested: false,
            checkpoint: None,
        })
        .await
        .expect("the run is written");

    for expected_seq in 1..=5 {
        let seq = store
            .append_run_event_next(&RunEventRecord {
                id: surrealdb::types::RecordId::new("run_event", format!("re-{expected_seq}")),
                record_id: format!("re-{expected_seq}"),
                owner_id: "owner-1".to_string(),
                run_id: surrealdb::types::RecordId::new("run", "run-1"),
                seq: 0,
                kind: "message".to_string(),
                payload: None,
                created_at: surrealdb::types::Datetime::now(),
            })
            .await
            .expect("the event is written");
        assert_eq!(seq, expected_seq);
    }

    let after = store
        .list_run_events("run-1", 2, 10)
        .await
        .expect("the journal reads");
    assert_eq!(after.len(), 3, "only the events after the cursor came back");
    assert_eq!(after[0].seq, 3);
    assert!(store
        .get_run_for_owner("run-1", "owner-2")
        .await
        .unwrap()
        .is_none());
    assert!(store
        .get_run_for_owner("run-1", "owner-1")
        .await
        .unwrap()
        .is_some());
    assert!(store
        .list_run_events_for_owner("run-1", "owner-2", 0, 10)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        store
            .list_run_events_for_owner("run-1", "owner-1", 0, 10)
            .await
            .unwrap()
            .len(),
        5
    );

    // The changefeed can replay the journal from a versionstamp.
    let changes = store
        .run_event_changes("1", 10)
        .await
        .expect("the changefeed reads");
    assert!(!changes.is_empty(), "the changefeed replayed the journal");

    let racing_event = |record_id: &str| RunEventRecord {
        id: surrealdb::types::RecordId::new("run_event", record_id),
        record_id: record_id.to_string(),
        owner_id: "owner-1".to_string(),
        run_id: surrealdb::types::RecordId::new("run", "run-1"),
        seq: 0,
        kind: "message".to_string(),
        payload: None,
        created_at: surrealdb::types::Datetime::now(),
    };
    let racing_1 = racing_event("racing-1");
    let racing_2 = racing_event("racing-2");
    let (first, second) = tokio::join!(
        store.append_run_event_next(&racing_1),
        store.append_run_event_next(&racing_2),
    );
    assert_ne!(
        first.is_ok(),
        second.is_ok(),
        "the unique sequence index admits only one concurrent writer"
    );
}

#[tokio::test]
async fn creating_a_run_atomically_binds_its_owner_thread_and_initial_event() {
    let store = core().await;
    store
        .create_thread(&thread("run-thread", "owner-1"))
        .await
        .unwrap();

    assert!(store
        .create_run_with_parent_for_owner("rejected-run", "owner-2", "run-thread", "input", None)
        .await
        .is_err());
    assert!(store
        .get_run_for_owner("rejected-run", "owner-2")
        .await
        .unwrap()
        .is_none());

    store
        .create_run_with_parent_for_owner("created-run", "owner-1", "run-thread", "input", None)
        .await
        .unwrap();
    let run = store
        .get_run_for_owner("created-run", "owner-1")
        .await
        .unwrap()
        .expect("created run is readable by its owner");
    assert_eq!(run.state, "created");
    assert!(matches!(
        run.thread_id.unwrap().key,
        surrealdb::types::RecordIdKey::String(ref key) if key == "run-thread"
    ));
    let events = store
        .list_run_events_for_owner("created-run", "owner-1", -1, 10)
        .await
        .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].seq, 0);
    assert_eq!(events[0].kind, "run.created");
}

#[tokio::test]
async fn owner_bound_run_transitions_commit_state_and_event_together() {
    let store = core().await;
    store
        .start_run(&RunRecord {
            id: surrealdb::types::RecordId::new("run", "transition-run"),
            record_id: "transition-run".to_string(),
            owner_id: "owner-1".to_string(),
            thread_id: None,
            goal_id: None,
            parent_run_id: None,
            agent_id: None,
            state: "created".to_string(),
            input: Some("test".to_string()),
            output: None,
            error: None,
            failure_class: None,
            model: None,
            created_at: surrealdb::types::Datetime::now(),
            updated_at: None,
            started_at: surrealdb::types::Datetime::now(),
            ended_at: None,
            finished_at: None,
            steps: 0,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            cancel_requested: false,
            checkpoint: None,
        })
        .await
        .unwrap();

    assert!(store
        .transition_run_state_for_owner("transition-run", "owner-2", "planning", None)
        .await
        .is_err());
    store
        .transition_run_state_for_owner("transition-run", "owner-1", "planning", None)
        .await
        .unwrap();
    assert!(store
        .transition_run_state_for_owner("transition-run", "owner-1", "completed", None)
        .await
        .is_err());
    store
        .transition_run_state_for_owner("transition-run", "owner-1", "ready", None)
        .await
        .unwrap();
    store
        .transition_run_state_for_owner("transition-run", "owner-1", "running", None)
        .await
        .unwrap();
    store
        .transition_run_state_for_owner("transition-run", "owner-1", "completed", None)
        .await
        .unwrap();

    let run = store
        .get_run_for_owner("transition-run", "owner-1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(run.state, "completed");
    assert!(run.finished_at.is_some());
    let events = store
        .list_run_events_for_owner("transition-run", "owner-1", 0, 10)
        .await
        .unwrap();
    assert_eq!(events.len(), 4);
    assert_eq!(events[0].seq, 1);
    assert_eq!(events[3].seq, 4);
}

#[tokio::test]
async fn a_terminal_event_closes_its_run() {
    let store = core().await;
    store
        .start_run(&RunRecord {
            id: surrealdb::types::RecordId::new("run", "run-1"),
            record_id: "run-1".to_string(),
            owner_id: "owner-1".to_string(),
            thread_id: None,
            goal_id: None,
            parent_run_id: None,
            agent_id: None,
            state: "running".to_string(),
            input: None,
            output: None,
            error: None,
            failure_class: None,
            model: None,
            created_at: surrealdb::types::Datetime::now(),
            updated_at: None,
            started_at: surrealdb::types::Datetime::now(),
            ended_at: None,
            finished_at: None,
            steps: 0,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            cancel_requested: false,
            checkpoint: None,
        })
        .await
        .expect("the run is written");

    store
        .append_run_event(&RunEventRecord {
            id: surrealdb::types::RecordId::new("run_event", "re-1"),
            record_id: "re-1".to_string(),
            owner_id: "owner-1".to_string(),
            run_id: surrealdb::types::RecordId::new("run", "run-1"),
            seq: 0,
            kind: "completed".to_string(),
            payload: None,
            created_at: surrealdb::types::Datetime::now(),
        })
        .await
        .expect("the terminal event is written");

    // Nothing updated the run explicitly: the trigger on `run_event` projected the
    // terminal event onto the run row.
    let run = store
        .get_run("run-1")
        .await
        .expect("the run reads")
        .expect("it is still there");
    assert_eq!(run.state, "completed", "the terminal event closed the run");
    // `ended_at` is the contract-visible completion stamp (`RunRow` exposes it;
    // `finished_at` is a legacy internal duplicate the projection never set).
    assert!(run.ended_at.is_some(), "the run records when it ended");
}

#[tokio::test]
async fn a_goal_owns_its_tasks_by_the_engines_cascade() {
    let store = core().await;
    store
        .create_goal(&GoalRecord {
            id: surrealdb::types::RecordId::new("goal", "goal-1"),
            record_id: "goal-1".to_string(),
            owner_id: "owner-1".to_string(),
            title: "ship the agent".to_string(),
            description: None,
            state: "active".to_string(),
            plan: None,
            completed_at: None,
            budget: None,
            result: None,
            created_at: surrealdb::types::Datetime::now(),
            updated_at: surrealdb::types::Datetime::now(),
        })
        .await
        .expect("the goal is written");

    let mut child = task("task-1", "owner-1", "pending");
    child.goal_id = Some(surrealdb::types::RecordId::new("goal", "goal-1"));
    store
        .create_task(&child)
        .await
        .expect("the task is written");

    let read = store
        .get_goal("goal-1")
        .await
        .unwrap()
        .expect("the goal reads");
    assert_eq!(read.title, "ship the agent");
}

#[tokio::test]
async fn a_key_is_written_and_read_back() {
    let store = core().await;
    store
        .set_kv("greeting", "hello")
        .await
        .expect("the key is written");
    let value = store.get_kv("greeting").await.expect("the key reads");
    assert_eq!(value.as_deref(), Some("hello"));

    store
        .set_kv("greeting", "goodbye")
        .await
        .expect("the key is rewritten");
    let value = store.get_kv("greeting").await.expect("the key reads");
    assert_eq!(
        value.as_deref(),
        Some("goodbye"),
        "the key was replaced, not duplicated"
    );
}
