use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use phoenix_core::{GoalId, Result, TaskId};
use phoenix_orchestrator::{TaskExecutionOutcome, TaskExecutor, TaskScheduler, VerifiedTaskResult};
use phoenix_storage_surrealdb::{GoalRow, TaskRepository, TaskRow};
use phoenix_storage_surrealdb::{SurrealCoreStore, SurrealEngine, SurrealTaskRepository};
use tokio_util::sync::CancellationToken;

struct VerifiedExecutor;

#[async_trait]
impl TaskExecutor for VerifiedExecutor {
    async fn execute_and_verify(
        &self,
        _claim: &phoenix_storage_surrealdb::TaskClaim,
        _cancellation: CancellationToken,
    ) -> Result<TaskExecutionOutcome> {
        Ok(TaskExecutionOutcome::Verified(VerifiedTaskResult {
            result: "verified by embedded SurrealDB worker".into(),
            evidence: serde_json::json!({"check": "passed"}),
        }))
    }
}

#[tokio::test]
async fn worker_claims_executes_and_completes_a_surreal_task_without_sqlite() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("open embedded SurrealDB");
    let repository = Arc::new(SurrealTaskRepository::new(
        SurrealCoreStore::new(engine),
        "local-user",
    ));
    let goal_id = GoalId::new();
    let task_id = TaskId::new();
    repository
        .insert_goal(&GoalRow {
            id: goal_id.to_string(),
            title: "Surreal worker acceptance".into(),
            description: None,
            state: "active".into(),
            plan: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            completed_at: None,
            budget: None,
            result: None,
        })
        .await
        .expect("create goal");
    repository
        .insert_task(&TaskRow {
            id: task_id.to_string(),
            goal_id: goal_id.to_string(),
            parent_id: None,
            title: "complete through injected repository".into(),
            description: None,
            role: None,
            state: "pending".into(),
            priority: 10,
            acceptance: Some("verified output is stored".into()),
            result: None,
            error: None,
            attempts: 0,
            max_attempts: 1,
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
        })
        .await
        .expect("create task");

    let scheduler = TaskScheduler::with_repository(repository.clone(), 1, Duration::from_secs(30))
        .expect("build repository-backed scheduler");
    let shutdown = CancellationToken::new();
    let worker_shutdown = shutdown.clone();
    let worker = tokio::spawn(async move {
        scheduler
            .run_worker(
                "surreal-worker",
                Duration::from_millis(10),
                worker_shutdown,
                Arc::new(VerifiedExecutor),
            )
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let task = repository
                .get_task(task_id)
                .await
                .expect("read task")
                .expect("task remains present");
            if task.state == "completed" {
                assert_eq!(
                    task.result.as_deref(),
                    Some("verified by embedded SurrealDB worker")
                );
                break;
            }
            if task.state == "failed" {
                panic!("worker failed the task: {:?}", task.error);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("worker completes the task");

    shutdown.cancel();
    let summary = worker
        .await
        .expect("worker task joins")
        .expect("worker exits cleanly");
    assert_eq!(summary.tasks_completed, 1);
    assert!(summary.claims_started >= 1);
}
