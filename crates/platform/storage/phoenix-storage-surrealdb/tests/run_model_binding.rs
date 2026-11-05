//! Admitted model identity must survive every entry point and stay owner-scoped.
use phoenix_core::{RunId, RunState, ThreadId};
use phoenix_storage_surrealdb::SurrealRepositories;

async fn run(repositories: &SurrealRepositories) -> RunId {
    let thread = ThreadId::new();
    repositories
        .conversations
        .create_thread(thread, None, None)
        .await
        .unwrap();
    let run = RunId::new();
    repositories
        .runs
        .create_run_with_parent(run, thread, "model binding fixture", None)
        .await
        .unwrap();
    run
}

#[tokio::test]
async fn admission_persists_the_model_and_does_not_replace_an_existing_selection() {
    let repositories = SurrealRepositories::open_in_memory("alice").await.unwrap();
    let id = run(&repositories).await;
    repositories
        .runs
        .set_run_model(id, "selected-model")
        .await
        .unwrap();
    repositories
        .runs
        .set_run_model(id, "selected-model")
        .await
        .unwrap();
    assert_eq!(
        repositories
            .runs
            .get_run(id)
            .await
            .unwrap()
            .unwrap()
            .model
            .as_deref(),
        Some("selected-model")
    );
    assert!(repositories
        .runs
        .set_run_model(id, "changed-default")
        .await
        .is_err());
    repositories
        .runs
        .transition_state(id, RunState::Ready, None)
        .await
        .unwrap();
    repositories
        .runs
        .transition_state(id, RunState::Running, None)
        .await
        .unwrap();
    repositories
        .runs
        .set_run_model(id, "selected-model")
        .await
        .unwrap();
    assert!(repositories
        .runs
        .set_run_model(id, "another-model")
        .await
        .is_err());
    assert_eq!(
        repositories
            .store_for_owner("alice")
            .get_run(id)
            .await
            .unwrap()
            .unwrap()
            .model
            .as_deref(),
        Some("selected-model")
    );
}

#[tokio::test]
async fn a_foreign_owner_cannot_bind_the_model_through_either_repository_or_facade() {
    let alice = SurrealRepositories::open_in_memory("alice").await.unwrap();
    let id = run(&alice).await;
    let bob = alice.scoped_to("bob");
    assert!(bob
        .runs
        .set_run_model(id, "foreign-selection")
        .await
        .is_err());
    assert!(bob
        .store_for_owner("bob")
        .set_run_model(id, "foreign-selection")
        .await
        .is_err());
    assert_eq!(alice.runs.get_run(id).await.unwrap().unwrap().model, None);
    alice
        .store_for_owner("alice")
        .set_run_model(id, "selected-model")
        .await
        .unwrap();
    assert_eq!(
        alice
            .runs
            .get_run(id)
            .await
            .unwrap()
            .unwrap()
            .model
            .as_deref(),
        Some("selected-model")
    );
}

#[tokio::test]
async fn invalid_or_late_selections_do_not_create_or_mutate_a_run() {
    let repositories = SurrealRepositories::open_in_memory("alice").await.unwrap();
    let id = run(&repositories).await;
    for model in ["", " ", "unconfigured"] {
        assert!(repositories.runs.set_run_model(id, model).await.is_err());
    }
    assert!(repositories
        .runs
        .set_run_model(id, &"x".repeat(513))
        .await
        .is_err());
    let absent = RunId::new();
    assert!(repositories
        .runs
        .set_run_model(absent, "selected-model")
        .await
        .is_err());
    assert!(repositories.runs.get_run(absent).await.unwrap().is_none());
    repositories
        .runs
        .transition_state(id, RunState::Ready, None)
        .await
        .unwrap();
    repositories
        .runs
        .transition_state(id, RunState::Running, None)
        .await
        .unwrap();
    assert!(repositories
        .runs
        .set_run_model(id, "late-selection")
        .await
        .is_err());
    assert_eq!(
        repositories.runs.get_run(id).await.unwrap().unwrap().model,
        None
    );
}
