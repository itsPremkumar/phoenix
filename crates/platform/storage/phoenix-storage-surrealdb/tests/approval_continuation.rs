//! Exact-call review/continuation inventory over a real isolated SurrealDB engine.

use phoenix_core::{ApprovalId, Budget, BudgetTracker, RunId, ThreadId};
use phoenix_storage_surrealdb::engine::value;
use phoenix_storage_surrealdb::{ApprovalRow, SurrealRepositories};
use sha2::{Digest, Sha256};
use surrealdb::types::RecordId;

async fn approval(repositories: &SurrealRepositories) -> (String, RunId) {
    let thread = ThreadId::new();
    repositories
        .conversations
        .create_thread(thread, Some("approval fixture"), None)
        .await
        .unwrap();
    let run = RunId::new();
    repositories
        .runs
        .create_run_with_parent(run, thread, "review fixture", None)
        .await
        .unwrap();
    repositories
        .engine
        .execute_with(
            "UPDATE $run SET state = 'running', model = 'fixture-model';",
            vec![("run", value(RecordId::new("run", run.to_string())))],
        )
        .await
        .unwrap();
    let id = ApprovalId::new().to_string();
    let args = r#"{"path":"proof.txt","content":"fixture proof"}"#.to_string();
    let row = ApprovalRow {
        id: id.clone(),
        run_id: run.to_string(),
        thread_id: Some(thread.to_string()),
        call_id: Some("fixture-write".into()),
        tool: "fs_write".into(),
        argument_digest: Some(format!("{:x}", Sha256::digest(args.as_bytes()))),
        args_json: Some(args),
        risk: "mutating".into(),
        reason: Some("Review this exact call".into()),
        state: "pending".into(),
        decision_scope: None,
        created_at: Some(chrono::Utc::now().to_rfc3339()),
        expires_at: Some((chrono::Utc::now() + chrono::Duration::minutes(10)).to_rfc3339()),
        decided_at: None,
        actor: None,
        consumed_at: None,
        note: None,
    };
    repositories
        .approvals
        .create_tool_approval(
            &row,
            &serde_json::to_string(&BudgetTracker::new(Budget::default()).snapshot()).unwrap(),
        )
        .await
        .unwrap();
    (id, run)
}

#[tokio::test]
async fn decided_calls_remain_reviewable_until_consumed_without_changing_pending_semantics() {
    let repositories = SurrealRepositories::open_in_memory("alice").await.unwrap();
    let (id, _) = approval(&repositories).await;
    assert_eq!(
        repositories
            .approvals
            .list_pending_approvals(10)
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        repositories
            .approvals
            .list_resumable_approvals(10)
            .await
            .unwrap()[0]
            .state,
        "pending"
    );
    repositories
        .approvals
        .decide_tool_approval(&id, true, "alice", Some("checked"), None)
        .await
        .unwrap();
    assert!(repositories
        .approvals
        .list_pending_approvals(10)
        .await
        .unwrap()
        .is_empty());
    let ready = repositories
        .approvals
        .list_resumable_approvals(10)
        .await
        .unwrap();
    assert_eq!(ready.len(), 1);
    assert_eq!(ready[0].id, id);
    assert_eq!(ready[0].state, "approved");
    assert!(
        ready[0].args_json.is_some(),
        "approved arguments remain bound until consumption"
    );
    let consumed = repositories
        .approvals
        .consume_tool_approval(&id)
        .await
        .unwrap();
    assert_eq!(consumed.state, "consumed");
    assert!(repositories
        .approvals
        .list_resumable_approvals(10)
        .await
        .unwrap()
        .is_empty());
    assert!(repositories
        .approvals
        .get_approval(&id)
        .await
        .unwrap()
        .unwrap()
        .args_json
        .is_none());
}

#[tokio::test]
async fn denied_calls_keep_a_refusal_continuation_but_never_retain_arguments() {
    let repositories = SurrealRepositories::open_in_memory("alice").await.unwrap();
    let (id, _) = approval(&repositories).await;
    repositories
        .approvals
        .decide_tool_approval(&id, false, "alice", None, None)
        .await
        .unwrap();
    let rows = repositories
        .approvals
        .list_resumable_approvals(10)
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, "denied");
    assert!(rows[0].args_json.is_none());
    repositories
        .approvals
        .consume_tool_approval(&id)
        .await
        .unwrap();
    assert!(repositories
        .approvals
        .list_resumable_approvals(10)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn review_and_facade_reads_obey_owner_fences_and_zero_limits() {
    let repositories = SurrealRepositories::open_in_memory("alice").await.unwrap();
    let (id, _) = approval(&repositories).await;
    let bob = repositories.scoped_to("bob");
    assert!(bob
        .approvals
        .list_resumable_approvals(10)
        .await
        .unwrap()
        .is_empty());
    assert!(bob
        .approvals
        .decide_tool_approval(&id, true, "bob", None, None)
        .await
        .is_err());
    assert!(repositories
        .approvals
        .list_resumable_approvals(0)
        .await
        .unwrap()
        .is_empty());
    let facade = repositories.store_for_owner("alice");
    assert_eq!(facade.list_resumable_approvals(10).await.unwrap().len(), 1);
    assert!(facade
        .scoped_to("bob")
        .list_resumable_approvals(10)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn cancellation_and_foreign_run_links_do_not_enter_the_continuation_queue() {
    let repositories = SurrealRepositories::open_in_memory("alice").await.unwrap();
    let (_, run) = approval(&repositories).await;
    repositories
        .engine
        .execute_with(
            "UPDATE $run SET cancel_requested = true;",
            vec![("run", value(RecordId::new("run", run.to_string())))],
        )
        .await
        .unwrap();
    assert!(repositories
        .approvals
        .list_resumable_approvals(10)
        .await
        .unwrap()
        .is_empty());
    repositories
        .engine
        .execute_with(
            "UPDATE $run SET cancel_requested = false, owner_id = 'bob';",
            vec![("run", value(RecordId::new("run", run.to_string())))],
        )
        .await
        .unwrap();
    assert!(repositories
        .approvals
        .list_resumable_approvals(10)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn racing_continuations_consume_only_once() {
    let repositories = SurrealRepositories::open_in_memory("alice").await.unwrap();
    let (id, _) = approval(&repositories).await;
    repositories
        .approvals
        .decide_tool_approval(&id, true, "alice", None, None)
        .await
        .unwrap();
    let (first, second) = tokio::join!(
        repositories.approvals.consume_tool_approval(&id),
        repositories.approvals.consume_tool_approval(&id)
    );
    assert_eq!(usize::from(first.is_ok()) + usize::from(second.is_ok()), 1);
}
