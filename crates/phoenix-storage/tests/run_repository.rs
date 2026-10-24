use phoenix_core::{RunId, RunState, ThreadId};
use phoenix_storage::{ConversationRepository, RunRepository, Store};
use tempfile::tempdir;

#[tokio::test]
async fn scoped_run_outcome_counts_include_only_the_owner_and_legacy_runs() {
    let dir = tempdir().unwrap();
    let store = Store::new(&dir.path().join("phoenix.db")).unwrap();
    let owner_a_threads = ConversationRepository::scoped_to(&store, "owner-a");
    let owner_b_threads = ConversationRepository::scoped_to(&store, "owner-b");
    let owner_a_runs = RunRepository::scoped_to(&store, "owner-a");
    let owner_b_runs = RunRepository::scoped_to(&store, "owner-b");

    let thread_a = ThreadId::new();
    owner_a_threads
        .create_thread(thread_a, Some("owner A"), None)
        .await
        .unwrap();
    let completed = RunId::new();
    owner_a_runs
        .create_run_with_parent(completed, thread_a, "complete", None)
        .await
        .unwrap();
    owner_a_runs
        .transition_state(completed, RunState::Ready, None)
        .await
        .unwrap();
    owner_a_runs
        .transition_state(completed, RunState::Running, None)
        .await
        .unwrap();
    owner_a_runs
        .transition_state(completed, RunState::Completed, None)
        .await
        .unwrap();

    let thread_b = ThreadId::new();
    owner_b_threads
        .create_thread(thread_b, Some("owner B"), None)
        .await
        .unwrap();
    let failed = RunId::new();
    owner_b_runs
        .create_run_with_parent(failed, thread_b, "fail", None)
        .await
        .unwrap();
    owner_b_runs
        .transition_state(failed, RunState::Ready, None)
        .await
        .unwrap();
    owner_b_runs
        .transition_state(failed, RunState::Running, None)
        .await
        .unwrap();
    owner_b_runs
        .transition_state(failed, RunState::Failed, Some("failed"))
        .await
        .unwrap();

    assert_eq!(owner_a_runs.count_run_outcomes().await.unwrap(), (1, 0));
    assert_eq!(owner_b_runs.count_run_outcomes().await.unwrap(), (0, 1));
    assert_eq!(store.count_run_outcomes().await.unwrap(), (1, 1));
}
