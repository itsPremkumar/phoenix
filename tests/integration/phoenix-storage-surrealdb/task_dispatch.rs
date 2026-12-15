use phoenix_core::{Budget, EventId, GoalId, RunId, TaskId, ThreadId};
use phoenix_storage_surrealdb::engine::value;
use phoenix_storage_surrealdb::{
    EventRow, GoalRow, SurrealRepositories, SwarmBudget, SwarmStrategy, TaskRow, UsageRecord,
};
use serde_json::json;
use surrealdb::types::RecordId;

async fn goal(repositories: &SurrealRepositories, budget: Option<Budget>) -> GoalId {
    let id = GoalId::new();
    repositories
        .tasks
        .insert_goal(&GoalRow {
            id: id.to_string(),
            title: "dispatch fixture".into(),
            description: None,
            state: "active".into(),
            plan: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            completed_at: None,
            budget: budget.map(|budget| serde_json::to_string(&budget).unwrap()),
            result: None,
        })
        .await
        .unwrap();
    id
}

async fn task(repositories: &SurrealRepositories, goal: GoalId) -> TaskId {
    let id = TaskId::new();
    repositories
        .tasks
        .insert_task(&TaskRow {
            id: id.to_string(),
            goal_id: goal.to_string(),
            parent_id: None,
            title: "work".into(),
            description: None,
            role: None,
            state: "pending".into(),
            priority: 0,
            acceptance: None,
            result: None,
            error: None,
            attempts: 0,
            max_attempts: 3,
            model: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            started_at: None,
            ended_at: None,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            owner_agent: None,
            ..Default::default()
        })
        .await
        .unwrap();
    id
}

async fn bot(repositories: &SurrealRepositories) -> String {
    repositories
        .bots
        .create_bot(phoenix_storage_surrealdb::BotSpec {
            name: "fixture-bot",
            display_name: None,
            role: "general",
            soul: None,
            model: None,
            department: None,
            capabilities: &[],
            toolsets: &[],
            skills: &[],
            budget: None,
            max_concurrency: 1,
            metadata: None,
            actor: "fixture",
        })
        .await
        .unwrap()
        .id
}

async fn assign_bot(repositories: &SurrealRepositories, task: TaskId, bot: &str) {
    repositories
        .engine
        .execute_with(
            "UPDATE $task SET assigned_bot = $bot;",
            vec![
                ("task", value(RecordId::new("task", task.to_string()))),
                ("bot", value(RecordId::new("bot", bot))),
            ],
        )
        .await
        .unwrap();
}

async fn swarm(
    repositories: &SurrealRepositories,
    goal: GoalId,
    task: TaskId,
    bot: &str,
    budget: Option<SwarmBudget>,
) -> String {
    let swarm = repositories
        .swarms
        .create_swarm(phoenix_storage_surrealdb::SwarmSpec {
            goal_id: goal,
            strategy: SwarmStrategy::GoalDag,
            name: None,
            max_concurrency: 1,
            budget,
            plan_summary: None,
            members: &[(bot.to_string(), None)],
            actor: "fixture",
        })
        .await
        .unwrap();
    assign_bot(repositories, task, bot).await;
    repositories.engine.execute_with(
        "RELATE $swarm->task_swarm->$task SET owner_id = 'alice', assigned_bot = $bot, assigned_at = time::now();",
        vec![("swarm", value(RecordId::new("swarm", swarm.id.clone()))),
            ("task", value(RecordId::new("task", task.to_string()))), ("bot", value(RecordId::new("bot", bot)))],
    ).await.unwrap();
    swarm.id
}

#[tokio::test]
async fn paused_bot_and_global_stop_are_reported_before_execution() {
    let repositories = SurrealRepositories::open_isolated("alice").await.unwrap();
    let goal = goal(&repositories, None).await;
    let task = task(&repositories, goal).await;
    let bot = bot(&repositories).await;
    assign_bot(&repositories, task, &bot).await;
    repositories
        .bots
        .pause_bot(&bot, "operator freeze", "fixture")
        .await
        .unwrap();
    let blockers = repositories
        .tasks
        .task_dispatch_blockers(task)
        .await
        .unwrap();
    assert!(blockers
        .iter()
        .any(|reason| reason.contains("operator freeze")));
    assert!(repositories
        .tasks
        .claim_next_task("worker", 1, 30)
        .await
        .unwrap()
        .is_none());
    repositories.bots.resume_bot(&bot, "fixture").await.unwrap();
    assert!(repositories
        .tasks
        .claim_next_task("worker", 1, 30)
        .await
        .unwrap()
        .is_some());
    assert!(repositories
        .tasks
        .task_dispatch_blockers(task)
        .await
        .unwrap()
        .is_empty());
    repositories
        .bots
        .set_kill_switch(true, Some("stop after claim"), "fixture")
        .await
        .unwrap();
    assert!(repositories
        .tasks
        .task_dispatch_blockers(task)
        .await
        .unwrap()
        .iter()
        .any(|reason| reason.contains("kill switch")));
}

#[tokio::test]
async fn unassigned_work_is_not_exempt_from_execution_stop_or_owner_checks() {
    let repositories = SurrealRepositories::open_isolated("alice").await.unwrap();
    let goal = goal(&repositories, None).await;
    let task = task(&repositories, goal).await;
    assert!(repositories
        .tasks
        .claim_next_task("worker", 1, 30)
        .await
        .unwrap()
        .is_some());
    repositories
        .bots
        .set_kill_switch(true, Some("fixture stop"), "fixture")
        .await
        .unwrap();
    assert!(repositories
        .tasks
        .task_dispatch_blockers(task)
        .await
        .unwrap()
        .iter()
        .any(|reason| reason.contains("kill switch")));
    assert!(repositories
        .scoped_to("bob")
        .tasks
        .task_dispatch_blockers(task)
        .await
        .is_err());
    assert!(repositories
        .scoped_to("bob")
        .tasks
        .task_goal_budget(task)
        .await
        .is_err());
}

#[tokio::test]
async fn planning_swarm_and_removed_members_cannot_be_claimed() {
    let repositories = SurrealRepositories::open_isolated("alice").await.unwrap();
    let goal = goal(&repositories, None).await;
    let task = task(&repositories, goal).await;
    let bot = bot(&repositories).await;
    let swarm = swarm(&repositories, goal, task, &bot, None).await;
    assert!(repositories
        .tasks
        .task_dispatch_blockers(task)
        .await
        .unwrap()
        .iter()
        .any(|reason| reason.contains("has not started")));
    assert!(repositories
        .tasks
        .claim_next_task("worker", 1, 30)
        .await
        .unwrap()
        .is_none());
    repositories
        .engine
        .execute_with(
            "UPDATE $swarm SET state = 'running', started_at = time::now();",
            vec![("swarm", value(RecordId::new("swarm", swarm.clone())))],
        )
        .await
        .unwrap();
    repositories
        .engine
        .execute_with(
            "DELETE swarm_member WHERE in = $swarm AND out = $bot;",
            vec![
                ("swarm", value(RecordId::new("swarm", swarm))),
                ("bot", value(RecordId::new("bot", bot))),
            ],
        )
        .await
        .unwrap();
    assert!(repositories
        .tasks
        .task_dispatch_blockers(task)
        .await
        .unwrap()
        .iter()
        .any(|reason| reason.contains("no longer a member")));
    assert!(repositories
        .tasks
        .claim_next_task("worker", 1, 30)
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn first_claim_is_not_rejected_by_its_own_swarm_concurrency_or_task_charge() {
    let repositories = SurrealRepositories::open_isolated("alice").await.unwrap();
    let goal = goal(&repositories, None).await;
    let task = task(&repositories, goal).await;
    let bot = bot(&repositories).await;
    let swarm = swarm(
        &repositories,
        goal,
        task,
        &bot,
        Some(SwarmBudget {
            max_tasks: Some(1),
            ..Default::default()
        }),
    )
    .await;
    repositories
        .engine
        .execute_with(
            "UPDATE $swarm SET state = 'running', started_at = time::now();",
            vec![("swarm", value(RecordId::new("swarm", swarm)))],
        )
        .await
        .unwrap();
    assert!(repositories
        .tasks
        .claim_next_task("worker", 1, 30)
        .await
        .unwrap()
        .is_some());
    assert!(repositories
        .tasks
        .task_dispatch_blockers(task)
        .await
        .unwrap()
        .is_empty());
}

async fn usage(
    repositories: &SurrealRepositories,
    run: RunId,
    input: i64,
    output: i64,
    cost: i64,
    steps: u64,
) {
    repositories
        .usage
        .apply_provider_usage(
            &UsageRecord {
                id: format!("usage-{run}"),
                ts: chrono::Utc::now().to_rfc3339(),
                provider: "fixture".into(),
                model: "fixture".into(),
                run_id: Some(run.to_string()),
                input_tokens: input,
                output_tokens: output,
                cached: None,
                reasoning: None,
                cost_micros: Some(cost),
                cost_unknown: false,
                latency_ms: 0,
                ok: true,
                error_kind: None,
            },
            steps,
        )
        .await
        .unwrap();
    repositories
        .runs
        .append_event(&EventRow {
            id: EventId::new().to_string(),
            run_id: run.to_string(),
            seq: 0,
            kind: "tool.requested".into(),
            severity: "info".into(),
            message: "fixture".into(),
            payload: "{}".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn goal_budget_counts_descendant_work_and_blocks_exhausted_new_claims() {
    let repositories = SurrealRepositories::open_isolated("alice").await.unwrap();
    let goal = goal(
        &repositories,
        Some(Budget {
            max_total_tokens: Some(150),
            ..Default::default()
        }),
    )
    .await;
    let first = task(&repositories, goal).await;
    repositories
        .tasks
        .claim_next_task("worker", 2, 30)
        .await
        .unwrap()
        .unwrap();
    let thread = ThreadId::new();
    repositories
        .conversations
        .create_thread(thread, Some("budget fixture"), None)
        .await
        .unwrap();
    let run = RunId::new();
    repositories
        .runs
        .create_run_with_parent(run, thread, "root", None)
        .await
        .unwrap();
    repositories
        .tasks
        .link_task_run_claim(first, "worker", run)
        .await
        .unwrap();
    let child = RunId::new();
    repositories
        .runs
        .create_run_with_parent(child, thread, "child", Some(run))
        .await
        .unwrap();
    usage(&repositories, run, 100, 20, 30, 1).await;
    usage(&repositories, child, 50, 5, 70, 2).await;
    let state = repositories
        .tasks
        .task_goal_budget(first)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(state.goal_id, goal.to_string());
    assert_eq!(
        (
            state.snapshot.input_tokens,
            state.snapshot.output_tokens,
            state.snapshot.cost_micros,
            state.snapshot.steps,
            state.snapshot.tool_calls
        ),
        (150, 25, 100, 3, 2)
    );
    assert!(repositories
        .tasks
        .task_dispatch_blockers(first)
        .await
        .unwrap()
        .iter()
        .any(|reason| reason.contains("token budget exhausted")));
    repositories
        .engine
        .execute_with(
            "UPDATE $task SET lease_expires = time::now() - 1s;",
            vec![("task", value(RecordId::new("task", first.to_string())))],
        )
        .await
        .unwrap();
    let second = task(&repositories, goal).await;
    assert!(repositories
        .tasks
        .claim_next_task("new-worker", 2, 30)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        repositories
            .tasks
            .get_task(second)
            .await
            .unwrap()
            .unwrap()
            .attempts,
        0
    );
}

#[tokio::test]
async fn malformed_stored_budget_does_not_silently_become_unlimited() {
    let repositories = SurrealRepositories::open_isolated("alice").await.unwrap();
    let goal = goal(&repositories, None).await;
    let task = task(&repositories, goal).await;
    repositories
        .engine
        .execute_with(
            "UPDATE $goal SET budget = $budget;",
            vec![
                ("goal", value(RecordId::new("goal", goal.to_string()))),
                ("budget", value(json!({"max_toltal_tokens": 1}).to_string())),
            ],
        )
        .await
        .unwrap();
    assert!(repositories.tasks.task_goal_budget(task).await.is_err());
    assert!(repositories
        .tasks
        .claim_next_task("worker", 1, 30)
        .await
        .is_err());
}

#[tokio::test]
async fn swarm_budget_restores_steps_tools_and_child_usage_without_double_charging() {
    let repositories = SurrealRepositories::open_isolated("alice").await.unwrap();
    let goal = goal(&repositories, None).await;
    let task = task(&repositories, goal).await;
    let bot = bot(&repositories).await;
    let swarm = swarm(
        &repositories,
        goal,
        task,
        &bot,
        Some(SwarmBudget {
            run: Budget {
                max_steps: Some(10),
                max_tool_calls: Some(10),
                ..Default::default()
            },
            ..Default::default()
        }),
    )
    .await;
    repositories
        .engine
        .execute_with(
            "UPDATE $swarm SET state = 'running', started_at = time::now();",
            vec![("swarm", value(RecordId::new("swarm", swarm.clone())))],
        )
        .await
        .unwrap();
    repositories
        .tasks
        .claim_next_task("worker", 1, 30)
        .await
        .unwrap()
        .unwrap();
    let thread = ThreadId::new();
    repositories
        .conversations
        .create_thread(thread, Some("swarm budget"), None)
        .await
        .unwrap();
    let root = RunId::new();
    repositories
        .runs
        .create_run_with_parent(root, thread, "root", None)
        .await
        .unwrap();
    repositories
        .tasks
        .link_task_run_claim(task, "worker", root)
        .await
        .unwrap();
    let child = RunId::new();
    repositories
        .runs
        .create_run_with_parent(child, thread, "child", Some(root))
        .await
        .unwrap();
    usage(&repositories, root, 10, 5, 30, 1).await;
    usage(&repositories, child, 20, 3, 70, 2).await;
    let state = repositories
        .tasks
        .task_swarm_budget(task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(state.swarm_id, swarm);
    assert_eq!(
        (
            state.snapshot.input_tokens,
            state.snapshot.output_tokens,
            state.snapshot.cost_micros,
            state.snapshot.steps,
            state.snapshot.tool_calls
        ),
        (30, 8, 100, 3, 2)
    );
}
