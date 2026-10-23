use phoenix_core::{GoalId, TaskId};
use phoenix_storage::{TaskRepository, TaskRow};
use phoenix_storage_surrealdb::{
    GoalRecord, SurrealCoreStore, SurrealEngine, SurrealTaskRepository,
};

#[tokio::test]
async fn repository_runs_owner_scoped_task_lifecycle_on_surrealdb() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB");
    let core = SurrealCoreStore::new(engine);
    let owner = "local-user";
    let goal_id = GoalId::new();
    let now = surrealdb::types::Datetime::now();
    core.create_goal(&GoalRecord {
        id: surrealdb::types::RecordId::new("goal", goal_id.to_string()),
        record_id: goal_id.to_string(),
        owner_id: owner.into(),
        title: "task repository lifecycle".into(),
        description: None,
        state: "active".into(),
        plan: None,
        completed_at: None,
        budget: None,
        result: None,
        created_at: now,
        updated_at: now,
    })
    .await
    .expect("create goal");

    let repo = SurrealTaskRepository::new(core, owner);
    let task_id = TaskId::new();
    repo.insert_task(&TaskRow {
        id: task_id.to_string(),
        goal_id: goal_id.to_string(),
        parent_id: None,
        title: "complete the local task".into(),
        description: Some("exercise task repository".into()),
        role: Some("general".into()),
        state: "pending".into(),
        priority: 10,
        acceptance: Some("result is persisted".into()),
        result: None,
        error: None,
        attempts: 0,
        max_attempts: 2,
        model: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        started_at: None,
        ended_at: None,
        tokens_in: 0,
        tokens_out: 0,
        cost_micros: 0,
        owner_agent: None,
    })
    .await
    .expect("insert task");

    let claim = repo
        .claim_next_task("worker-a", 1, 60)
        .await
        .expect("claim task")
        .expect("task available");
    assert_eq!(claim.task.id, task_id.to_string());
    assert!(repo
        .renew_task_lease(task_id, "worker-a", 60)
        .await
        .expect("renew lease")
        .is_some());
    repo.park_task_claim_for_verification(
        task_id,
        "worker-a",
        "done",
        &serde_json::json!({"checks": ["passed"]}),
    )
    .await
    .expect("park for verification");
    assert_eq!(
        repo.resolve_task_review(
            task_id,
            phoenix_storage::TaskReviewDecision::Accept,
            "local_operator",
            "",
            &serde_json::json!({"reviewed": true}),
        )
        .await
        .expect("complete reviewed task"),
        phoenix_core::TaskState::Completed
    );

    let task = repo
        .get_task(task_id)
        .await
        .expect("read task")
        .expect("exists");
    assert_eq!(task.state, "completed");
    assert_eq!(task.result.as_deref(), Some("done"));

    let other_owner = repo.scoped_to("other-user");
    assert!(other_owner
        .get_task(task_id)
        .await
        .expect("read under other owner")
        .is_none());
}

fn planned_task(id: TaskId, goal_id: phoenix_core::GoalId, title: &str) -> TaskRow {
    TaskRow {
        id: id.to_string(),
        goal_id: goal_id.to_string(),
        parent_id: None,
        title: title.into(),
        description: None,
        role: Some("general".into()),
        state: "pending".into(),
        priority: 0,
        acceptance: Some("complete".into()),
        result: None,
        error: None,
        attempts: 0,
        max_attempts: 2,
        model: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        started_at: None,
        ended_at: None,
        tokens_in: 0,
        tokens_out: 0,
        cost_micros: 0,
        owner_agent: None,
    }
}

#[tokio::test]
async fn repository_applies_task_graph_atomically_and_rejects_cycles() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB");
    let core = SurrealCoreStore::new(engine);
    let repo = SurrealTaskRepository::new(core.clone(), "owner-plan");
    let goal_id = GoalId::new();
    let now = surrealdb::types::Datetime::now();
    core.create_goal(&GoalRecord {
        id: surrealdb::types::RecordId::new("goal", goal_id.to_string()),
        record_id: goal_id.to_string(),
        owner_id: "owner-plan".into(),
        title: "graph plan".into(),
        description: None,
        state: "planning".into(),
        plan: None,
        completed_at: None,
        budget: None,
        result: None,
        created_at: now,
        updated_at: now,
    })
    .await
    .expect("create goal");

    let first = TaskId::new();
    let second = TaskId::new();
    repo.apply_goal_task_plan(
        goal_id,
        r#"{"version":2}"#.into(),
        vec![
            planned_task(first, goal_id, "first"),
            planned_task(second, goal_id, "second"),
        ],
        vec![(first, vec![]), (second, vec![first])],
        vec![phoenix_storage::TaskRoute {
            source: first,
            target: second,
            condition: phoenix_storage::TaskRouteCondition::Always,
        }],
    )
    .await
    .expect("apply plan");
    core.update_goal_state_for_owner(&goal_id.to_string(), "owner-plan", "active")
        .await
        .expect("activate goal");

    let dependencies = core
        .task_dependencies(&second.to_string())
        .await
        .expect("traverse dependency");
    assert_eq!(dependencies.len(), 1);
    assert_eq!(dependencies[0].record_id, first.to_string());
    let claim = repo
        .claim_next_task("worker", 1, 60)
        .await
        .expect("claim prerequisite")
        .expect("prerequisite available");
    assert_eq!(claim.task.id, first.to_string());
    repo.complete_task_claim(
        first,
        "worker",
        "first done",
        &serde_json::json!({"verified": true}),
    )
    .await
    .expect("complete prerequisite");
    let claim = repo
        .claim_next_task("worker", 1, 60)
        .await
        .expect("claim dependent")
        .expect("dependent unblocked");
    assert_eq!(claim.task.id, second.to_string());

    let cyclic_goal = GoalId::new();
    let now = surrealdb::types::Datetime::now();
    core.create_goal(&GoalRecord {
        id: surrealdb::types::RecordId::new("goal", cyclic_goal.to_string()),
        record_id: cyclic_goal.to_string(),
        owner_id: "owner-plan".into(),
        title: "cycle".into(),
        description: None,
        state: "planning".into(),
        plan: None,
        completed_at: None,
        budget: None,
        result: None,
        created_at: now,
        updated_at: now,
    })
    .await
    .expect("create cycle goal");
    let a = TaskId::new();
    let b = TaskId::new();
    assert!(repo
        .apply_goal_task_plan(
            cyclic_goal,
            "{}".into(),
            vec![
                planned_task(a, cyclic_goal, "a"),
                planned_task(b, cyclic_goal, "b")
            ],
            vec![(a, vec![b]), (b, vec![a])],
            vec![],
        )
        .await
        .is_err());
    assert!(core
        .get_task(&a.to_string())
        .await
        .expect("check rejected plan")
        .is_none());
}
