use phoenix_core::{RunId, RunState, ThreadId};
use phoenix_storage_surrealdb::{
    ConversationRepository, RunRepository, ToolInvocationStatus, ToolLedgerRepository,
};
use phoenix_storage_surrealdb::{
    SurrealConversationRepository, SurrealCoreStore, SurrealEngine, SurrealRunRepository,
    SurrealToolLedgerRepository,
};

async fn running_run(
    conversations: &SurrealConversationRepository,
    runs: &SurrealRunRepository,
) -> (ThreadId, RunId) {
    let thread_id = ThreadId::new();
    conversations
        .create_thread(thread_id, Some("ledger"), None)
        .await
        .unwrap();
    let run_id = RunId::new();
    runs.create_run_with_parent(run_id, thread_id, "ledger run", None)
        .await
        .unwrap();
    runs.transition_state(run_id, RunState::Ready, None)
        .await
        .unwrap();
    runs.transition_state(run_id, RunState::Running, None)
        .await
        .unwrap();
    (thread_id, run_id)
}

#[tokio::test]
async fn tool_ledger_is_idempotent_recoverable_and_owner_scoped() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let core = SurrealCoreStore::new(engine);
    let conversations = SurrealConversationRepository::new(core.clone(), "ledger-owner");
    let runs = SurrealRunRepository::new(core.clone(), "ledger-owner");
    let ledger = SurrealToolLedgerRepository::new(core.clone(), "ledger-owner");
    let (_, run_id) = running_run(&conversations, &runs).await;

    let first = ledger
        .begin_tool_invocation(run_id, "call-1", "shell", "digest-1", false)
        .await
        .unwrap();
    let again = ledger
        .begin_tool_invocation(run_id, "call-1", "shell", "digest-1", false)
        .await
        .unwrap();
    assert_eq!(first, again);
    assert_eq!(ledger.list_tool_invocations(run_id).await.unwrap().len(), 1);

    ledger
        .finish_tool_invocation(run_id, "call-1", ToolInvocationStatus::Completed)
        .await
        .unwrap();
    let completed = ledger
        .latest_invocation_for_digest(run_id, "shell", "digest-1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(completed.status, ToolInvocationStatus::Completed);
    assert!(completed.finished_at.is_some());
    assert!(ledger
        .find_indeterminate_invocation(run_id, "shell", "digest-1")
        .await
        .unwrap()
        .is_none());

    ledger
        .begin_tool_invocation(run_id, "call-2", "shell", "digest-2", false)
        .await
        .unwrap();
    assert_eq!(
        ledger
            .mark_pending_tool_invocations_indeterminate_for_run(run_id)
            .await
            .unwrap(),
        1
    );
    let interrupted = ledger
        .find_indeterminate_invocation(run_id, "shell", "digest-2")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(interrupted.status, ToolInvocationStatus::Indeterminate);

    // Retry-safe calls are never reported as a blocked replay.
    ledger
        .begin_tool_invocation(run_id, "call-3", "read", "digest-3", true)
        .await
        .unwrap();
    assert!(ledger
        .find_indeterminate_invocation(run_id, "read", "digest-3")
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        ledger
            .mark_pending_tool_invocations_indeterminate()
            .await
            .unwrap(),
        1
    );
    let rows = ledger.list_tool_invocations(run_id).await.unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row.status.is_terminal()));
    assert!(ledger
        .finish_tool_invocation(run_id, "call-3", ToolInvocationStatus::Pending)
        .await
        .is_err());

    // A foreign owner cannot journal against, or read, another owner's run.
    let other = ledger.scoped_to("other-ledger-owner");
    assert!(other
        .list_tool_invocations(run_id)
        .await
        .unwrap()
        .is_empty());
    assert!(other
        .begin_tool_invocation(run_id, "call-4", "shell", "digest-4", false)
        .await
        .is_err());
    assert!(other
        .latest_invocation_for_digest(run_id, "shell", "digest-1")
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        other
            .mark_pending_tool_invocations_indeterminate()
            .await
            .unwrap(),
        0
    );

    // Ledger rows are isolated by run as well as owner.
    let (_, second_run) = running_run(&conversations, &runs).await;
    assert!(ledger
        .list_tool_invocations(second_run)
        .await
        .unwrap()
        .is_empty());
}
