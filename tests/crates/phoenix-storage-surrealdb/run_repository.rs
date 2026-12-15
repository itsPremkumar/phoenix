use phoenix_core::{RunId, RunState, ThreadId};
use phoenix_storage_surrealdb::{ConversationRepository, EventRow, RunRepository};
use phoenix_storage_surrealdb::{
    SurrealConversationRepository, SurrealCoreStore, SurrealEngine, SurrealRunRepository,
};

#[tokio::test]
async fn run_repository_persists_lifecycle_output_agent_and_cancellation() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let core = SurrealCoreStore::new(engine);
    let threads = SurrealConversationRepository::new(core.clone(), "run-owner");
    let runs = SurrealRunRepository::new(core.clone(), "run-owner");
    let thread_id = ThreadId::new();
    threads
        .create_thread(thread_id, Some("run owner thread"), None)
        .await
        .unwrap();

    let run_id = RunId::new();
    runs.create_run_with_parent(run_id, thread_id, "do the work", None)
        .await
        .unwrap();
    runs.set_run_agent(run_id, "bot-alpha").await.unwrap();
    let created = runs.get_run(run_id).await.unwrap().unwrap();
    assert_eq!(created.state, RunState::Created.as_str());
    assert_eq!(created.agent_id.as_deref(), Some("bot-alpha"));
    let listed = runs.list_runs(1).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, run_id.to_string());
    assert!(runs
        .scoped_to("other-run-owner")
        .list_runs(100)
        .await
        .unwrap()
        .is_empty());

    runs.transition_state(run_id, RunState::Ready, None)
        .await
        .unwrap();
    runs.transition_state(run_id, RunState::Running, None)
        .await
        .unwrap();
    runs.append_event(&EventRow {
        id: "event_run_test_directive".into(),
        run_id: run_id.to_string(),
        seq: 0,
        kind: "lifecycle.directive".into(),
        severity: "info".into(),
        message: "test directive".into(),
        payload: serde_json::json!({"intent": "execute"}).to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
    })
    .await
    .unwrap();
    runs.complete_run_with_output(run_id, "the final answer")
        .await
        .unwrap();

    let completed = runs.get_run(run_id).await.unwrap().unwrap();
    assert_eq!(completed.state, RunState::Completed.as_str());
    assert_eq!(completed.output.as_deref(), Some("the final answer"));
    assert!(completed.ended_at.is_some());
    let events = runs.list_events_after(run_id, 0, 50).await.unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|event| event.kind == "run.state_changed")
            .count(),
        3
    );
    assert!(events
        .iter()
        .any(|event| event.kind == "lifecycle.directive"));
    assert_eq!(
        runs.latest_event_seq(run_id).await.unwrap(),
        events.last().unwrap().seq
    );
    let directive = runs
        .latest_event_kind(run_id, "lifecycle.directive")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(directive.message, "test directive");
    assert!(runs
        .scoped_to("other-run-owner")
        .latest_event_kind(run_id, "lifecycle.directive")
        .await
        .unwrap()
        .is_none());

    let child_id = RunId::new();
    runs.create_run_with_parent(child_id, thread_id, "child work", Some(run_id))
        .await
        .unwrap();
    runs.append_event(&EventRow {
        id: "event_child_progress".into(),
        run_id: child_id.to_string(),
        seq: 0,
        kind: "agent.progress".into(),
        severity: "info".into(),
        message: "progress".into(),
        payload: serde_json::json!({"note":"child is working"}).to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
    })
    .await
    .unwrap();
    let children = runs.list_child_run_activity(run_id, 128).await.unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].run.id, child_id.to_string());
    assert!(children[0]
        .latest_progress_payload
        .as_deref()
        .unwrap()
        .contains("child is working"));
    assert!(runs
        .scoped_to("other-run-owner")
        .list_child_run_activity(run_id, 128)
        .await
        .is_err());

    let parked = RunId::new();
    runs.create_run_with_parent(parked, thread_id, "parked work", None)
        .await
        .unwrap();
    runs.transition_state(parked, RunState::Ready, None)
        .await
        .unwrap();
    runs.request_run_cancellation(parked).await.unwrap();
    let cancelled = runs.get_run(parked).await.unwrap().unwrap();
    assert!(cancelled.cancel_requested);
    assert_eq!(cancelled.state, RunState::Cancelled.as_str());
    runs.request_run_cancellation(parked).await.unwrap();

    let failed = RunId::new();
    runs.create_run_with_parent(failed, thread_id, "failing work", None)
        .await
        .unwrap();
    runs.transition_state(failed, RunState::Ready, None)
        .await
        .unwrap();
    runs.transition_state(failed, RunState::Running, None)
        .await
        .unwrap();
    runs.transition_state(failed, RunState::Failed, Some("provider stopped"))
        .await
        .unwrap();
    assert!(runs.classify_run_failure(failed, "provider").await.unwrap());
    let failed_run = runs.get_run(failed).await.unwrap().unwrap();
    assert_eq!(failed_run.failure_class.as_deref(), Some("provider"));
    assert!(!runs.classify_run_failure(run_id, "provider").await.unwrap());
    assert_eq!(runs.count_run_outcomes().await.unwrap(), (1, 2));
    assert_eq!(
        runs.scoped_to("other-run-owner")
            .count_run_outcomes()
            .await
            .unwrap(),
        (0, 0)
    );

    let other = runs.scoped_to("other-run-owner");
    assert!(other.get_run(run_id).await.unwrap().is_none());
    assert!(other.set_run_agent(run_id, "bot-beta").await.is_err());
    assert!(other.request_run_cancellation(run_id).await.is_err());
    assert!(!other.classify_run_failure(failed, "auth").await.unwrap());
}
