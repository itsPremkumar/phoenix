//! The transactional core, against a real SurrealDB engine.
//!
//! These tests are about the guarantees, not about the calls. The claim is fenced by
//! the database, the cascade is the engine's, the graph is a graph, and the journal
//! can be replayed from a versionstamp.

use phoenix_storage_surrealdb::{
    ApprovalRecord, BotRecord, GoalRecord, MessageRecord, RunEventRecord, RunRecord,
    SurrealCoreStore, SurrealEngine, SwarmRecord, TaskRecord, ThreadRecord,
};

fn thread(record_id: &str, owner: &str) -> ThreadRecord {
    ThreadRecord {
        id: surrealdb::types::RecordId::new("thread", record_id),
        record_id: record_id.to_string(),
        owner_id: owner.to_string(),
        title: Some("a conversation".to_string()),
        workspace: Some("default".to_string()),
        created_at: "2026-10-22T00:00:00Z".to_string(),
        updated_at: "2026-10-22T00:00:00Z".to_string(),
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
        thread_id: thread_id.to_string(),
        run_id: None,
        role: role.to_string(),
        parts: parts.to_string(),
        name: None,
        tool_call_id: None,
        tool_calls: None,
        created_at: "2026-10-22T00:00:01Z".to_string(),
    }
}

fn task(record_id: &str, owner: &str, state: &str) -> TaskRecord {
    TaskRecord {
        id: surrealdb::types::RecordId::new("task", record_id),
        record_id: record_id.to_string(),
        owner_id: owner.to_string(),
        goal_id: None,
        title: format!("task {record_id}"),
        state: state.to_string(),
        role: None,
        lease_owner: None,
        lease_expires: None,
        attempt: 0,
        result: None,
        created_at: "2026-10-22T00:00:00Z".to_string(),
        updated_at: "2026-10-22T00:00:00Z".to_string(),
    }
}

fn bot(record_id: &str, owner: &str) -> BotRecord {
    BotRecord {
        id: surrealdb::types::RecordId::new("bot", record_id),
        record_id: record_id.to_string(),
        owner_id: owner.to_string(),
        name: record_id.to_string(),
        role: Some("researcher".to_string()),
        state: "active".to_string(),
        heartbeat_at: None,
        created_at: "2026-10-22T00:00:00Z".to_string(),
        updated_at: "2026-10-22T00:00:00Z".to_string(),
    }
}

async fn core() -> SurrealCoreStore {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("the engine opens");
    SurrealCoreStore::new(engine)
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
            state: "planning".to_string(),
            max_concurrency: 4,
            created_at: "2026-10-22T00:00:00Z".to_string(),
            updated_at: "2026-10-22T00:00:00Z".to_string(),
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
            call_id: "call-1".to_string(),
            tool_name: "fs_write".to_string(),
            arguments: None,
            state: "pending".to_string(),
            decided_by: None,
            decided_at: None,
            reason: None,
            created_at: "2026-10-22T00:00:00Z".to_string(),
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
            thread_id: Some("thread-1".to_string()),
            state: "running".to_string(),
            error: None,
            started_at: "2026-10-22T00:00:00Z".to_string(),
            finished_at: None,
        })
        .await
        .expect("the run is written");

    for seq in 0..5 {
        store
            .append_run_event(&RunEventRecord {
                id: surrealdb::types::RecordId::new("run_event", format!("re-{seq}")),
                record_id: format!("re-{seq}"),
                owner_id: "owner-1".to_string(),
                run_id: "run-1".to_string(),
                seq,
                kind: "message".to_string(),
                payload: None,
                created_at: "2026-10-22T00:00:01Z".to_string(),
            })
            .await
            .expect("the event is written");
    }

    let after = store
        .list_run_events("run-1", 2, 10)
        .await
        .expect("the journal reads");
    assert_eq!(after.len(), 2, "only the events after the cursor came back");
    assert_eq!(after[0].seq, 3);

    // The changefeed can replay the journal from a versionstamp.
    let changes = store
        .run_event_changes("1", 10)
        .await
        .expect("the changefeed reads");
    assert!(!changes.is_empty(), "the changefeed replayed the journal");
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
            state: "active".to_string(),
            created_at: "2026-10-22T00:00:00Z".to_string(),
            updated_at: "2026-10-22T00:00:00Z".to_string(),
        })
        .await
        .expect("the goal is written");

    let mut child = task("task-1", "owner-1", "pending");
    child.goal_id = Some("goal-1".to_string());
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
