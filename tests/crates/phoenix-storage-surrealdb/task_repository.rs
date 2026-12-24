use phoenix_core::{GoalId, PhoenixError, RunId, TaskId};
use phoenix_storage_surrealdb::{
    GoalRecord, RunRecord, SurrealCoreStore, SurrealEngine, SurrealTaskRepository,
};
use phoenix_storage_surrealdb::{GoalRow, TaskCancellationStatus, TaskRepository, TaskRow};

#[tokio::test]
async fn repository_runs_owner_scoped_task_lifecycle_on_surrealdb() {
    let engine = SurrealEngine::open_isolated()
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
            phoenix_storage_surrealdb::TaskReviewDecision::Accept,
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

#[tokio::test]
async fn repository_links_runs_only_to_the_live_task_lease() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("open SurrealDB");
    let core = SurrealCoreStore::new(engine);
    let owner = "lease-owner";
    let goal_id = GoalId::new();
    let now = surrealdb::types::Datetime::now();
    core.create_goal(&GoalRecord {
        id: surrealdb::types::RecordId::new("goal", goal_id.to_string()),
        record_id: goal_id.to_string(),
        owner_id: owner.into(),
        title: "task run link".into(),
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

    let repo = SurrealTaskRepository::new(core.clone(), owner);
    let task_id = TaskId::new();
    repo.insert_task(&planned_task(task_id, goal_id, "link a run"))
        .await
        .expect("insert task");
    repo.claim_next_task("worker-a", 1, 60)
        .await
        .expect("claim task")
        .expect("task available");

    let run_id = RunId::new();
    core.start_run(&RunRecord {
        id: core.run_record_id(&run_id.to_string()),
        record_id: run_id.to_string(),
        owner_id: owner.into(),
        thread_id: None,
        goal_id: None,
        parent_run_id: None,
        agent_id: None,
        state: "running".into(),
        input: Some("task attempt".into()),
        output: None,
        error: None,
        failure_class: None,
        model: None,
        created_at: now.clone(),
        updated_at: Some(now.clone()),
        started_at: now.clone(),
        ended_at: None,
        finished_at: None,
        steps: 0,
        tokens_in: 0,
        tokens_out: 0,
        cost_micros: 0,
        cancel_requested: false,
        checkpoint: None,
    })
    .await
    .expect("create run");

    repo.link_task_run_claim(task_id, "worker-b", run_id)
        .await
        .expect_err("a different worker cannot link a run");
    repo.link_task_run_claim(task_id, "worker-a", run_id)
        .await
        .expect("link the claimed attempt");
    assert_eq!(
        repo.list_task_run_ids(task_id).await.expect("list runs"),
        vec![run_id]
    );
    assert_eq!(
        repo.task_for_run(run_id)
            .await
            .expect("find task for run")
            .unwrap()
            .id,
        task_id.to_string()
    );
    assert!(repo
        .scoped_to("other-owner")
        .task_for_run(run_id)
        .await
        .expect("owner-scoped task lookup")
        .is_none());
    assert!(repo
        .scoped_to("other-owner")
        .list_task_run_ids(task_id)
        .await
        .expect("scoped list")
        .is_empty());

    let events = repo
        .list_task_events(task_id, 50)
        .await
        .expect("list task events");
    let link_event = events
        .iter()
        .find(|event| event.kind == "task.run_linked")
        .expect("link event journaled");
    assert!(link_event.detail.contains(&run_id.to_string()));
    assert!(matches!(
        repo.link_task_run_claim(task_id, "worker-b", run_id)
            .await
            .expect_err("worker fence remains"),
        PhoenixError::PermissionDenied(_)
    ));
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
async fn repository_applies_task_graph_atomically_and_rejects_cycles() {
    let engine = SurrealEngine::open_isolated()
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
        // No route: route admission stays blocked until a caller resolves the
        // route (`task_route.resolved`), and nothing in the repository does
        // that yet - this test covers dependency promotion.
        vec![],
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

#[tokio::test]
async fn repository_fences_running_task_cancellation_and_journals_finalization() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("open SurrealDB");
    let core = SurrealCoreStore::new(engine);
    let owner = "owner-cancel";
    let repo = SurrealTaskRepository::new(core.clone(), owner);
    let goal_id = GoalId::new();
    repo.insert_goal(&GoalRow {
        id: goal_id.to_string(),
        title: "cancellation".into(),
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
    let task_id = TaskId::new();
    repo.insert_task(&planned_task(task_id, goal_id, "cancel me"))
        .await
        .expect("insert task");

    let claim = repo
        .claim_next_task("worker-a", 1, 60)
        .await
        .expect("claim task")
        .expect("task available");
    let attempt = claim.task.attempts;
    assert_eq!(attempt, 1);
    assert!(!repo
        .task_cancellation_requested(task_id, "worker-a", attempt)
        .await
        .expect("read cancellation before request"));

    assert_eq!(
        repo.request_task_cancellation(task_id)
            .await
            .expect("request cancellation"),
        TaskCancellationStatus::Requested
    );
    assert!(repo
        .task_cancellation_requested(task_id, "worker-a", attempt)
        .await
        .expect("matching worker sees request"));
    assert!(!repo
        .task_cancellation_requested(task_id, "worker-b", attempt)
        .await
        .expect("other worker is fenced"));
    assert!(!repo
        .task_cancellation_requested(task_id, "worker-a", attempt + 1)
        .await
        .expect("other attempt is fenced"));

    assert!(repo
        .finish_task_cancellation(task_id, "worker-b", attempt)
        .await
        .is_err());
    assert!(repo
        .finish_task_cancellation(task_id, "worker-a", attempt + 1)
        .await
        .is_err());
    repo.finish_task_cancellation(task_id, "worker-a", attempt)
        .await
        .expect("finalize cancellation under the matching claim");

    let task = repo
        .get_task(task_id)
        .await
        .expect("read cancelled task")
        .expect("task exists");
    assert_eq!(task.state, "cancelled");
    assert!(task.owner_agent.is_none());
    assert_eq!(
        repo.request_task_cancellation(task_id)
            .await
            .expect("repeat cancellation is idempotent"),
        TaskCancellationStatus::AlreadyCancelled
    );

    let events = core
        .list_task_events_for_owner(&task_id.to_string(), owner, 20)
        .await
        .expect("read task journal");
    assert!(events
        .iter()
        .any(|event| event.kind == "task.cancel_requested"));
    let finished = events
        .iter()
        .find(|event| event.kind == "task.cancelled")
        .expect("cancellation finalization is journaled");
    assert_eq!(finished.worker_id.as_deref(), Some("worker-a"));
    assert_eq!(finished.from_state.as_deref(), Some("running"));
    assert_eq!(finished.to_state.as_deref(), Some("cancelled"));

    assert!(repo
        .finish_task_cancellation(task_id, "worker-a", attempt)
        .await
        .is_err());
    assert!(!repo
        .task_cancellation_requested(task_id, "worker-a", attempt)
        .await
        .expect("cancelled task is no longer running"));
}

#[tokio::test]
async fn repository_exposes_scoped_goal_task_read_models() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("open SurrealDB");
    let core = SurrealCoreStore::new(engine);
    let owner = "owner-reads";
    let repo = SurrealTaskRepository::new(core.clone(), owner);
    let goal_id = GoalId::new();
    repo.insert_goal(&GoalRow {
        id: goal_id.to_string(),
        title: "read models".into(),
        description: None,
        state: "planning".into(),
        plan: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        completed_at: None,
        budget: None,
        result: None,
    })
    .await
    .expect("create goal");

    let first = TaskId::new();
    let second = TaskId::new();
    let third = TaskId::new();
    repo.apply_goal_task_plan(
        goal_id,
        r#"{"version":2}"#.into(),
        vec![
            planned_task(first, goal_id, "first"),
            planned_task(second, goal_id, "second"),
            planned_task(third, goal_id, "third"),
        ],
        vec![(first, vec![]), (second, vec![first]), (third, vec![first])],
        vec![
            phoenix_storage_surrealdb::TaskRoute {
                source: first,
                target: second,
                condition: phoenix_storage_surrealdb::TaskRouteCondition::Contains {
                    value: "approved".into(),
                },
            },
            phoenix_storage_surrealdb::TaskRoute {
                source: first,
                target: third,
                condition: phoenix_storage_surrealdb::TaskRouteCondition::Always,
            },
        ],
    )
    .await
    .expect("apply plan");
    repo.update_goal_state(goal_id, phoenix_core::GoalState::Active)
        .await
        .expect("activate goal");

    let graph = repo
        .list_goal_task_graph_rows(goal_id)
        .await
        .expect("read graph rows");
    assert_eq!(graph.len(), 3);
    assert!(graph.iter().all(
        |row| (row.state == "pending" || row.state == "waiting_dependency")
            && row.assigned_bot.is_none()
    ));
    assert_eq!(
        graph
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>()
            .len(),
        3
    );

    let mut expected_edges = vec![
        (second.to_string(), first.to_string()),
        (third.to_string(), first.to_string()),
    ];
    expected_edges.sort();
    assert_eq!(
        repo.list_goal_task_dependency_edges(goal_id)
            .await
            .expect("read dependency edges"),
        expected_edges
    );

    let routes = repo
        .list_goal_task_routes(goal_id)
        .await
        .expect("read routes");
    assert_eq!(routes.len(), 2);
    assert_eq!(routes[0].source, first.to_string());
    assert_eq!(routes[0].target, second.to_string());
    assert_eq!(
        routes[0].condition,
        phoenix_storage_surrealdb::TaskRouteCondition::Contains {
            value: "approved".into()
        }
    );
    assert!(!routes[0].resolved);
    assert_eq!(routes[0].taken, None);
    assert_eq!(routes[1].target, third.to_string());
    assert_eq!(
        routes[1].condition,
        phoenix_storage_surrealdb::TaskRouteCondition::Always
    );

    assert_eq!(
        repo.list_task_dependencies(second)
            .await
            .expect("read task dependencies"),
        vec![first]
    );
    assert!(repo
        .list_task_events(first, 10)
        .await
        .expect("read empty journal")
        .is_empty());
    assert_eq!(
        repo.task_assigned_bot(first)
            .await
            .expect("read assignment"),
        None
    );
    assert!(repo
        .task_dispatch_blockers(first)
        .await
        .expect("read dispatch blockers")
        .is_empty());
    assert!(repo
        .task_swarm_budget(first)
        .await
        .expect("read swarm budget")
        .is_none());

    let claim = repo
        .claim_next_task("worker-reads", 1, 60)
        .await
        .expect("claim prerequisite")
        .expect("prerequisite available");
    assert_eq!(claim.task.id, first.to_string());
    repo.complete_task_claim(
        first,
        "worker-reads",
        "first completed",
        &serde_json::json!({"verified": true}),
    )
    .await
    .expect("complete prerequisite");

    let dependency_results = repo
        .completed_task_dependency_results(second)
        .await
        .expect("read completed prerequisites");
    assert_eq!(dependency_results.len(), 1);
    assert_eq!(dependency_results[0].id, first);
    assert_eq!(dependency_results[0].title, "first");
    assert_eq!(dependency_results[0].result, "first completed");

    let events = repo
        .list_task_events(first, 10)
        .await
        .expect("read task journal");
    assert!(events.len() >= 2);
    assert!(events.windows(2).all(|pair| pair[0].seq < pair[1].seq));
    assert!(events
        .iter()
        .all(|event| event.task_id == first.to_string()));
    assert!(events.iter().any(|event| event.kind == "task.claimed"));
    assert!(events.iter().any(|event| event.kind == "task.completed"));
    assert_eq!(
        repo.list_task_events(first, 1)
            .await
            .expect("read bounded journal")
            .len(),
        1
    );

    let assigned_id = TaskId::new();
    let now = surrealdb::types::Datetime::now();
    core.create_task(&phoenix_storage_surrealdb::TaskRecord {
        id: surrealdb::types::RecordId::new("task", assigned_id.to_string()),
        record_id: assigned_id.to_string(),
        owner_id: owner.into(),
        goal_id: Some(surrealdb::types::RecordId::new("goal", goal_id.to_string())),
        parent_id: None,
        title: "assigned task".into(),
        description: None,
        state: "pending".into(),
        role: Some("general".into()),
        priority: 0,
        acceptance: None,
        lease_owner: None,
        lease_expires: None,
        attempt: 0,
        max_attempts: 2,
        model: None,
        result: None,
        error: None,
        started_at: None,
        ended_at: None,
        tokens_in: 0,
        tokens_out: 0,
        cost_micros: 0,
        assigned_bot: Some(surrealdb::types::RecordId::new("bot", "bot-alpha")),
        cancel_requested: false,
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
        created_at: now,
        updated_at: now,
    })
    .await
    .expect("create assigned task");

    assert_eq!(
        repo.task_assigned_bot(assigned_id)
            .await
            .expect("read assigned bot"),
        Some("bot-alpha".into())
    );
    let blockers = repo
        .task_dispatch_blockers(assigned_id)
        .await
        .expect("read assigned dispatch blockers");
    assert_eq!(blockers.len(), 1);
    assert!(blockers[0].contains("assigned bot is missing or unavailable to this owner"));
    assert!(repo
        .task_swarm_budget(assigned_id)
        .await
        .expect("read assigned swarm budget")
        .is_none());
    let assigned_graph = repo
        .list_goal_task_graph_rows(goal_id)
        .await
        .expect("read assigned graph row");
    assert_eq!(
        assigned_graph
            .iter()
            .find(|row| row.id == assigned_id.to_string())
            .and_then(|row| row.assigned_bot.clone()),
        Some("bot-alpha".into())
    );

    let other = repo.scoped_to("other-owner");
    assert!(other
        .list_goal_task_graph_rows(goal_id)
        .await
        .expect("read other-owner graph")
        .is_empty());
    assert!(other
        .list_goal_task_dependency_edges(goal_id)
        .await
        .expect("read other-owner edges")
        .is_empty());
    assert!(other
        .list_goal_task_routes(goal_id)
        .await
        .expect("read other-owner routes")
        .is_empty());
    assert!(other
        .list_task_events(first, 10)
        .await
        .expect("read other-owner journal")
        .is_empty());
    assert!(other
        .completed_task_dependency_results(second)
        .await
        .expect("read other-owner prerequisites")
        .is_empty());
    assert_eq!(
        other
            .task_assigned_bot(assigned_id)
            .await
            .expect("read other-owner assignment"),
        None
    );
}

#[tokio::test]
async fn repository_applies_bounded_operator_task_transitions() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("open SurrealDB");
    let core = SurrealCoreStore::new(engine);
    let owner = "owner-transitions";
    let repo = SurrealTaskRepository::new(core, owner);
    let goal_id = GoalId::new();
    repo.insert_goal(&GoalRow {
        id: goal_id.to_string(),
        title: "operator transitions".into(),
        description: None,
        state: "planning".into(),
        plan: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        completed_at: None,
        budget: None,
        result: None,
    })
    .await
    .expect("create goal");
    let prerequisite = TaskId::new();
    let dependent = TaskId::new();
    repo.apply_goal_task_plan(
        goal_id,
        r#"{"version":2}"#.into(),
        vec![
            planned_task(prerequisite, goal_id, "prerequisite"),
            planned_task(dependent, goal_id, "dependent"),
        ],
        vec![(prerequisite, vec![]), (dependent, vec![prerequisite])],
        vec![],
    )
    .await
    .expect("apply plan");
    repo.update_goal_state(goal_id, phoenix_core::GoalState::Active)
        .await
        .expect("activate goal");

    assert!(repo
        .update_task_state(prerequisite, phoenix_core::TaskState::Running)
        .await
        .is_err());
    assert!(repo
        .update_task_state(dependent, phoenix_core::TaskState::Ready)
        .await
        .is_err());
    repo.update_task_state(prerequisite, phoenix_core::TaskState::Ready)
        .await
        .expect("mark prerequisite ready");
    assert_eq!(
        repo.get_task(prerequisite)
            .await
            .expect("read prerequisite")
            .expect("prerequisite exists")
            .state,
        "ready"
    );

    let claim = repo
        .claim_next_task("transition-worker", 1, 60)
        .await
        .expect("claim prerequisite")
        .expect("prerequisite available");
    assert_eq!(claim.task.id, prerequisite.to_string());
    repo.complete_task_claim(
        prerequisite,
        "transition-worker",
        "prerequisite done",
        &serde_json::json!({"verified": true}),
    )
    .await
    .expect("complete prerequisite");
    repo.update_task_state(dependent, phoenix_core::TaskState::Ready)
        .await
        .expect("mark dependent ready");

    let events = repo
        .list_task_events(prerequisite, 20)
        .await
        .expect("read transition journal");
    assert!(events.iter().any(|event| event.kind == "task.state_changed"
        && event.from_state.as_deref() == Some("pending")
        && event.to_state.as_deref() == Some("ready")));
    let dependent_events = repo
        .list_task_events(dependent, 20)
        .await
        .expect("read dependent journal");
    assert!(dependent_events
        .iter()
        .any(|event| event.kind == "task.state_changed"
            && event.from_state.as_deref() == Some("waiting_dependency")
            && event.to_state.as_deref() == Some("ready")));

    assert!(repo
        .update_task_state(prerequisite, phoenix_core::TaskState::Cancelled)
        .await
        .is_err());
    assert!(repo
        .scoped_to("other-owner")
        .update_task_state(dependent, phoenix_core::TaskState::Blocked)
        .await
        .is_err());
    assert_eq!(
        repo.get_task(dependent)
            .await
            .expect("read dependent")
            .expect("dependent exists")
            .state,
        "ready"
    );
}
