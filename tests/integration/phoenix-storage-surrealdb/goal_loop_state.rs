use phoenix_storage_surrealdb::{GoalState, Judgement, SurrealRepositories, Verdict};

async fn repositories() -> SurrealRepositories {
    SurrealRepositories::open_isolated("alice").await.unwrap()
}

fn continue_judgement() -> Judgement {
    Judgement {
        verdict: Verdict::Continue,
        reason: "work remains".into(),
        raw: "continue".into(),
    }
}

#[tokio::test]
async fn a_paused_loop_leaves_the_active_rotation_and_resume_restores_it() {
    let repositories = repositories().await;
    let goal_id = repositories
        .goals
        .create_goal_loop("thread-1", "ship the port", &[], 8, None)
        .await
        .unwrap();
    assert!(repositories
        .goals
        .active_goal_loop("thread-1")
        .await
        .unwrap()
        .is_some());

    let state = repositories
        .goals
        .set_goal_state(&goal_id, GoalState::Paused)
        .await
        .unwrap();
    assert_eq!(state, GoalState::Paused);

    assert!(repositories
        .goals
        .active_goal_loop("thread-1")
        .await
        .unwrap()
        .is_none());
    let stored = repositories
        .goals
        .get_goal_loop(&goal_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.state, GoalState::Paused);

    let state = repositories
        .goals
        .set_goal_state(&goal_id, GoalState::Active)
        .await
        .unwrap();
    assert_eq!(state, GoalState::Active);
    assert!(repositories
        .goals
        .active_goal_loop("thread-1")
        .await
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn a_judged_turn_does_not_resurrect_a_paused_loop() {
    let repositories = repositories().await;
    let goal_id = repositories
        .goals
        .create_goal_loop("thread-1", "ship the port", &[], 8, None)
        .await
        .unwrap();
    repositories
        .goals
        .set_goal_state(&goal_id, GoalState::Paused)
        .await
        .unwrap();

    let state = repositories
        .goals
        .record_goal_turn(&goal_id, 1, None, &continue_judgement(), false)
        .await
        .unwrap();
    assert_eq!(state, GoalState::Paused);
    assert!(repositories
        .goals
        .active_goal_loop("thread-1")
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        repositories
            .goals
            .list_goal_turns(&goal_id)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn a_cancelled_loop_is_durable_and_out_of_rotation() {
    let repositories = repositories().await;
    let goal_id = repositories
        .goals
        .create_goal_loop("thread-1", "ship the port", &[], 8, None)
        .await
        .unwrap();
    repositories
        .goals
        .set_goal_state(&goal_id, GoalState::Cancelled)
        .await
        .unwrap();

    let state = repositories
        .goals
        .record_goal_turn(&goal_id, 1, None, &continue_judgement(), false)
        .await
        .unwrap();
    assert_eq!(state, GoalState::Cancelled);
    assert!(
        repositories
            .goals
            .get_goal_loop(&goal_id)
            .await
            .unwrap()
            .unwrap()
            .state
            == GoalState::Cancelled
    );
}

#[tokio::test]
async fn setting_state_on_an_unknown_loop_is_an_error_not_a_noop() {
    let repositories = repositories().await;
    let result = repositories
        .goals
        .set_goal_state("goal-does-not-exist", GoalState::Paused)
        .await;
    assert!(result.is_err());
}

#[tokio::test]
async fn one_owners_pause_does_not_touch_another_owners_loop() {
    let repositories = repositories().await;
    let goal_id = repositories
        .goals
        .create_goal_loop("thread-1", "ship the port", &[], 8, None)
        .await
        .unwrap();

    let other = repositories.goals.scoped_to("mallory");
    assert!(other.get_goal_loop(&goal_id).await.unwrap().is_none());
    assert!(other
        .set_goal_state(&goal_id, GoalState::Paused)
        .await
        .is_err());
    assert_eq!(
        repositories
            .goals
            .get_goal_loop(&goal_id)
            .await
            .unwrap()
            .unwrap()
            .state,
        GoalState::Active
    );
}

#[test]
fn goal_state_parse_keeps_preexisting_rows_readable() {
    assert_eq!(GoalState::parse("active"), GoalState::Active);
    assert_eq!(GoalState::parse("satisfied"), GoalState::Satisfied);
    assert_eq!(GoalState::parse("failed"), GoalState::Failed);
    assert_eq!(GoalState::parse("exhausted"), GoalState::Exhausted);
    assert_eq!(GoalState::parse("paused"), GoalState::Paused);
    assert_eq!(GoalState::parse("cancelled"), GoalState::Cancelled);
    assert_eq!(GoalState::parse("mystery"), GoalState::Active);
    assert_eq!(GoalState::Paused.as_str(), "paused");
    assert_eq!(GoalState::Cancelled.as_str(), "cancelled");
    assert!(!GoalState::Paused.is_active());
    assert!(!GoalState::Cancelled.is_active());
}
