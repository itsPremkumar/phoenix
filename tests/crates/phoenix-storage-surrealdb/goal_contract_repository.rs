use phoenix_core::{GoalId, TaskId};
use phoenix_storage_surrealdb::{GoalContractRepository, TaskRepository, TaskRow};
use phoenix_storage_surrealdb::{
    GoalRecord, SurrealCoreStore, SurrealEngine, SurrealGoalContractRepository,
    SurrealTaskRepository,
};

fn task(id: TaskId, goal_id: GoalId, result: Option<&str>) -> TaskRow {
    TaskRow {
        id: id.to_string(),
        goal_id: goal_id.to_string(),
        parent_id: None,
        title: "verify parser".into(),
        description: None,
        role: Some("general".into()),
        state: "completed".into(),
        priority: 1,
        acceptance: None,
        result: result.map(str::to_string),
        error: None,
        attempts: 1,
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
        board_id: "default".into(),
        column_id: "todo".into(),
        project_id: None,
        project_name: None,
        company_id: None,
        blocked_reason: None,
        evidence: None,
        deadline: None,
        progress: None,
        payload: None,
    }
}

#[tokio::test]
async fn contracts_are_owner_scoped_and_integrity_uses_surreal_task_results() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let core = SurrealCoreStore::new(engine);
    let owner = "contract-owner";
    let goal_id = GoalId::new();
    let now = surrealdb::types::Datetime::now();
    core.create_goal(&GoalRecord {
        id: surrealdb::types::RecordId::new("goal", goal_id.to_string()),
        record_id: goal_id.to_string(),
        owner_id: owner.into(),
        title: "parser contract".into(),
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
    .unwrap();

    let tasks = SurrealTaskRepository::new(core.clone(), owner);
    tasks
        .insert_task(&task(
            TaskId::new(),
            goal_id,
            Some("Parser is fixed and covered"),
        ))
        .await
        .unwrap();
    let contracts = SurrealGoalContractRepository::new(core.clone(), owner);
    contracts
        .set_goal_contract(goal_id, "parser is fixed", Some("covered"))
        .await
        .unwrap();

    let listed = contracts.list_goal_contracts(goal_id).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].criteria, "parser is fixed");
    let integrity = contracts.check_goal_integrity(goal_id).await.unwrap();
    assert!(integrity.complete);
    assert_eq!(integrity.met, vec!["parser is fixed"]);

    assert!(contracts
        .scoped_to("another-owner")
        .list_goal_contracts(goal_id)
        .await
        .is_err());
}

#[tokio::test]
async fn a_task_without_a_result_keeps_goal_integrity_incomplete() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let core = SurrealCoreStore::new(engine);
    let owner = "incomplete-owner";
    let goal_id = GoalId::new();
    let now = surrealdb::types::Datetime::now();
    core.create_goal(&GoalRecord {
        id: surrealdb::types::RecordId::new("goal", goal_id.to_string()),
        record_id: goal_id.to_string(),
        owner_id: owner.into(),
        title: "incomplete goal".into(),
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
    .unwrap();
    SurrealTaskRepository::new(core.clone(), owner)
        .insert_task(&task(TaskId::new(), goal_id, None))
        .await
        .unwrap();

    let integrity = SurrealGoalContractRepository::new(core, owner)
        .check_goal_integrity(goal_id)
        .await
        .unwrap();
    assert!(!integrity.complete);
    assert_eq!(integrity.tasks_without_result, vec!["verify parser"]);
}
