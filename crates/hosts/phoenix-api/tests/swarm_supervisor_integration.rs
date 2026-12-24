//! RED integration tests pinning the swarm/subagent supervisor defects
//! (SWM-3, SWM-4, SWM-6, SWM-7, SWM-8, SWM-9, SWM-10, SWM-11, SWM-12) against
//! the real host router.
//!
//! Every test runs on its own isolated database of the configured external
//! SurrealDB test service - never a local or in-memory datastore - and removes
//! that database at the end. Each test states the contract the host should
//! honour; the host violates it today, so these tests are expected to fail
//! until the corresponding fix lands.

use axum::http::StatusCode;
use axum::Router;
use phoenix_core::TaskId;
use phoenix_storage_surrealdb::{value, SurrealRepositories, TaskRow, LOCAL_OWNER_SCOPE};
use serde_json::{json, Value};

mod support {
    include!("support/request_simple_with_principal.rs");
    include!("support/json.rs");
}

use support::{json, request_simple_with_principal};

fn test_principal() -> phoenix_security::identity::Principal {
    phoenix_security::identity::Principal::local_operator()
}

async fn request(
    app: &axum::Router,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> axum::response::Response {
    request_simple_with_principal(app, method, path, body, Some(test_principal())).await
}

/// Opens the composed host router on a fresh isolated database of the
/// external test store. Fails closed: there is no embedded fallback.
async fn external_app() -> (Router, SurrealRepositories, String) {
    let surreal = phoenix_storage_surrealdb::SurrealConfig::isolated_for_tests()
        .expect("the isolated external SurrealDB test store is configured");
    assert!(
        matches!(
            surreal.endpoint,
            phoenix_storage_surrealdb::config::SurrealEndpoint::Remote { .. }
        ),
        "the supervisor tests run only against the external SurrealDB service"
    );
    let database = surreal.database.clone();
    let repositories = SurrealRepositories::open(&surreal, LOCAL_OWNER_SCOPE)
        .await
        .expect("open the isolated external database");
    let store = repositories.store_for_owner(LOCAL_OWNER_SCOPE);
    let config = phoenix_config::Config::default();
    let models = phoenix_models::build_router(&config, None, None).expect("build the model router");
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).expect("empty tool registry");
    // The supervisor tick hard-requires the durable task repository
    // (`swarm_task_repo` answers 503 without it), so this harness wires the
    // isolated SurrealDB one into the host instead of accepting a 503 that
    // would hide the defect under test.
    let extras = phoenix_api::Extras {
        task_repository: Some(repositories.tasks.clone()),
        ..phoenix_api::Extras::default()
    };
    let app = phoenix_api::router_with_extras(store, config, models, tools, Vec::new(), extras);
    (app, repositories, database)
}

async fn cleanup(repositories: SurrealRepositories, database: String) {
    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove the isolated test database");
}

/// Creates one bot through the real route and returns its id.
async fn create_bot(app: &Router, name: &str) -> String {
    let response = request(
        app,
        "POST",
        "/api/bots",
        Some(json!({"name": name, "role": "general"})),
    )
    .await;
    assert_eq!(
        response.status(),
        StatusCode::CREATED,
        "creating bot `{name}`"
    );
    let body = json(response).await;
    body["data"]["id"]
        .as_str()
        .expect("the bot response carries data.id")
        .to_owned()
}

/// Creates one Alpha-contract swarm over `items` with a single member bot.
async fn create_swarm(app: &Router, bot_id: &str, objective: &str, items: &[&str]) -> Value {
    create_swarm_with_members(app, &[bot_id], objective, items).await
}

/// Creates one Alpha-contract swarm over `items` with explicit members.
async fn create_swarm_with_members(
    app: &Router,
    members: &[&str],
    objective: &str,
    items: &[&str],
) -> Value {
    let members = members
        .iter()
        .map(|bot_id| json!({"bot_id": bot_id}))
        .collect::<Vec<_>>();
    let response = request(
        app,
        "POST",
        "/api/swarms",
        Some(json!({
            "goal": objective,
            "items": items,
            "members": members,
        })),
    )
    .await;
    assert_eq!(
        response.status(),
        StatusCode::CREATED,
        "creating the swarm for `{objective}`"
    );
    json(response).await
}

/// SWM-3: every `{subagent_id}` control route must resolve the id the server
/// itself returned from the create route.
#[tokio::test]
async fn a_subagent_id_returned_by_the_server_resolves_on_every_control_route() {
    let (app, repositories, database) = external_app().await;

    let created = request(
        &app,
        "POST",
        "/api/subagents",
        Some(json!({"name": "worker-a", "role": "coder"})),
    )
    .await;
    assert_eq!(
        created.status(),
        StatusCode::CREATED,
        "creating the managed subagent"
    );
    let created = json(created).await;
    // This route answers the row directly (no `data` envelope); its id is the
    // one every control route must accept.
    let id = created["id"]
        .as_str()
        .expect("the subagent response carries its id")
        .to_owned();

    let fetched = request(&app, "GET", &format!("/api/subagents/control/{id}"), None).await;
    assert_eq!(
        fetched.status(),
        StatusCode::OK,
        "control/{{id}} resolves the id the server returned"
    );

    let result = request(
        &app,
        "GET",
        &format!("/api/subagents/control/{id}/result"),
        None,
    )
    .await;
    assert_eq!(
        result.status(),
        StatusCode::OK,
        "control/{{id}}/result resolves the same id, got {}",
        result.status()
    );

    let cancel = request(
        &app,
        "POST",
        &format!("/api/subagents/control/{id}/cancel"),
        None,
    )
    .await;
    assert!(
        cancel.status() != StatusCode::NOT_FOUND
            && cancel.status() != StatusCode::METHOD_NOT_ALLOWED,
        "control/{{id}}/cancel resolves the same id, got {}",
        cancel.status()
    );

    cleanup(repositories, database).await;
}

/// SWM-4: a managed subagent's result must be recordable through the API and
/// readable back - today `/result` is GET-only and always answers `{}`.
#[tokio::test]
async fn a_managed_subagents_result_can_be_recorded_and_read() {
    let (app, repositories, database) = external_app().await;

    let created = request(
        &app,
        "POST",
        "/api/subagents",
        Some(json!({"name": "worker-b", "role": "coder"})),
    )
    .await;
    assert_eq!(
        created.status(),
        StatusCode::CREATED,
        "creating the managed subagent"
    );
    let created = json(created).await;
    let id = created["id"]
        .as_str()
        .expect("the subagent response carries its id")
        .to_owned();

    let recorded = request(
        &app,
        "POST",
        &format!("/api/subagents/control/{id}/result"),
        Some(json!({"result": "{\"done\":true}"})),
    )
    .await;
    assert_eq!(
        recorded.status(),
        StatusCode::OK,
        "recording a managed subagent result is a real write route, got {}",
        recorded.status()
    );

    let read = request(
        &app,
        "GET",
        &format!("/api/subagents/control/{id}/result"),
        None,
    )
    .await;
    assert_eq!(read.status(), StatusCode::OK, "reading the recorded result");
    let read = json(read).await;
    assert_eq!(
        read["result"],
        json!({"done": true}),
        "the read returns the recorded payload, got {}",
        read["result"]
    );

    cleanup(repositories, database).await;
}

/// SWM-7: the member limit the swarm list advertises must be the one the
/// swarm repository actually enforces (32), not a larger aspirational value.
#[tokio::test]
async fn the_advertised_member_limit_is_the_enforced_one() {
    let (app, repositories, database) = external_app().await;

    let bot_id = create_bot(&app, "limit-worker").await;
    create_swarm(&app, &bot_id, "Member limit projection", &["one item"]).await;

    let listed = request(&app, "GET", "/api/swarms", None).await;
    assert_eq!(listed.status(), StatusCode::OK, "listing swarms");
    let listed = json(listed).await;
    let rows = listed["data"]
        .as_array()
        .expect("the swarm list carries a data array");
    assert!(!rows.is_empty(), "the seeded swarm is listed");
    for row in rows {
        assert_eq!(
            row["member_limit"],
            json!(32),
            "swarm {} advertises the limit the repository enforces (32), got {}",
            row["id"],
            row["member_limit"]
        );
    }

    cleanup(repositories, database).await;
}

/// SWM-11: `blocked` is a terminal task state with no outgoing transitions, so
/// one supervisor tick over a swarm whose only task is blocked must settle the
/// swarm instead of reporting it as still running.
#[tokio::test]
async fn a_blocked_task_settles_its_swarm() {
    let (app, repositories, database) = external_app().await;

    let bot_id = create_bot(&app, "blocked-worker").await;
    let created = create_swarm(
        &app,
        &bot_id,
        "Settle a blocked swarm",
        &["the only work item"],
    )
    .await;
    let swarm_id = created["id"]
        .as_str()
        .expect("the swarm response carries its id")
        .to_owned();
    let goal_id = created["goal_id"]
        .as_str()
        .expect("the swarm response carries its goal id")
        .to_owned();

    let started = request(&app, "POST", &format!("/api/swarms/{swarm_id}/start"), None).await;
    assert_eq!(
        started.status(),
        StatusCode::OK,
        "starting the seeded swarm"
    );

    let tasks = request(&app, "GET", &format!("/api/swarms/{swarm_id}/tasks"), None).await;
    assert_eq!(tasks.status(), StatusCode::OK, "listing the swarm tasks");
    let tasks = json(tasks).await;
    let task_rows = tasks["data"]
        .as_array()
        .expect("the task list carries a data array");
    assert_eq!(task_rows.len(), 1, "the seeded swarm has exactly one task");
    let task_id = task_rows[0]["id"]
        .as_str()
        .expect("the task row carries its id")
        .to_owned();

    // Blocked is a terminal kernel state with no outgoing transitions; mark
    // the swarm's only task blocked through the ordinary task route.
    let blocked = request(
        &app,
        "PATCH",
        &format!("/api/goals/{goal_id}/tasks/{task_id}/state"),
        Some(json!({"state": "blocked"})),
    )
    .await;
    assert_eq!(
        blocked.status(),
        StatusCode::OK,
        "marking the task blocked, got {}",
        blocked.status()
    );

    let running = request(&app, "GET", &format!("/api/swarms/{swarm_id}"), None).await;
    assert_eq!(
        running.status(),
        StatusCode::OK,
        "reading the swarm before the tick"
    );
    assert_eq!(
        json(running).await["data"]["state"],
        json!("running"),
        "the swarm is running before the tick"
    );

    let tick = request(&app, "POST", &format!("/api/swarms/{swarm_id}/step"), None).await;
    assert_eq!(
        tick.status(),
        StatusCode::OK,
        "the supervisor tick answers, got {}",
        tick.status()
    );
    let tick = json(tick).await;
    assert_ne!(
        tick["status"],
        json!("running"),
        "a blocked task is terminal, so the tick must settle the swarm instead of reporting it running: {tick}"
    );
    assert_ne!(
        tick["status"],
        json!("completed"),
        "a blocked task is not a success: {tick}"
    );
    if tick["task_total"].is_number() {
        assert_eq!(
            tick["task_total"],
            json!(1),
            "the aggregate counts the one task: {tick}"
        );
        assert_eq!(
            tick["task_completed"],
            json!(0),
            "a blocked task is not a completed one: {tick}"
        );
    }

    let settled = request(&app, "GET", &format!("/api/swarms/{swarm_id}"), None).await;
    assert_eq!(
        settled.status(),
        StatusCode::OK,
        "reading the swarm after the tick"
    );
    let settled = json(settled).await;
    assert_ne!(
        settled["data"]["state"],
        json!("running"),
        "the persisted swarm state is settled, not left running: {}",
        settled["data"]["state"]
    );

    cleanup(repositories, database).await;
}

/// SWM-6: the swarm leader is the first member that is live and
/// dispatchable. A member whose bot row is archived or paused was still named
/// because the route only looked at the membership state.
#[tokio::test]
async fn an_archived_or_paused_member_is_never_the_swarm_leader() {
    let (app, repositories, database) = external_app().await;

    let first = create_bot(&app, "leader-first").await;
    let second = create_bot(&app, "leader-second").await;
    let third = create_bot(&app, "leader-third").await;
    let created = create_swarm_with_members(
        &app,
        &[&first, &second, &third],
        "Leader liveness",
        &["one item"],
    )
    .await;
    let swarm_id = created["id"]
        .as_str()
        .expect("the swarm response carries its id")
        .to_owned();

    let archived = request(
        &app,
        "POST",
        &format!("/api/bots/{first}/archive"),
        Some(json!({"reason": "leader liveness test"})),
    )
    .await;
    assert_eq!(
        archived.status(),
        StatusCode::OK,
        "archiving the first member"
    );
    let paused = request(
        &app,
        "POST",
        &format!("/api/bots/{second}/pause"),
        Some(json!({"reason": "leader liveness test"})),
    )
    .await;
    assert_eq!(paused.status(), StatusCode::OK, "pausing the second member");

    let leader = request(&app, "GET", &format!("/api/swarms/{swarm_id}/leader"), None).await;
    assert_eq!(leader.status(), StatusCode::OK, "reading the swarm leader");
    let leader = json(leader).await;
    assert_eq!(
        leader["leader"],
        json!(third),
        "the archived and paused members are not the leader: {leader}"
    );

    cleanup(repositories, database).await;
}

/// SWM-8: budget exhaustion must cancel the remaining tasks through the
/// worker-owned cancellation path. A direct state write to `cancelled` is
/// refused by the storage layer, so every task was left stranded while the
/// response claimed the budget branch had handled them.
#[tokio::test]
async fn budget_exhaustion_cancels_remaining_tasks_through_the_worker_path() {
    let (app, repositories, database) = external_app().await;

    let bot_id = create_bot(&app, "budget-worker").await;
    let created = request(
        &app,
        "POST",
        "/api/swarms",
        Some(json!({
            "goal": "Budget exhaustion cancels remaining work",
            "items": ["first work item", "second work item"],
            "members": [{"bot_id": bot_id}],
            "budget": {"max_consecutive_failures": 1},
        })),
    )
    .await;
    assert_eq!(
        created.status(),
        StatusCode::CREATED,
        "creating the budgeted swarm"
    );
    let created = json(created).await;
    let swarm_id = created["id"]
        .as_str()
        .expect("the swarm response carries its id")
        .to_owned();
    let goal_id = created["goal_id"]
        .as_str()
        .expect("the swarm response carries its goal id")
        .parse::<phoenix_core::GoalId>()
        .expect("the goal id is canonical")
        .to_string();

    let started = request(&app, "POST", &format!("/api/swarms/{swarm_id}/start"), None).await;
    assert_eq!(
        started.status(),
        StatusCode::OK,
        "starting the budgeted swarm"
    );

    let listed = request(&app, "GET", &format!("/api/swarms/{swarm_id}/tasks"), None).await;
    assert_eq!(listed.status(), StatusCode::OK, "listing the swarm tasks");
    let listed = json(listed).await;
    let task_ids = listed["data"]
        .as_array()
        .expect("the task list carries a data array")
        .iter()
        .filter_map(|row| row["id"].as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    assert_eq!(
        task_ids.len(),
        2,
        "the seeded swarm has two tasks: {listed}"
    );

    // One failed task already exhausts the configured budget. It is seeded
    // through the store because a worker-owned `failed` state is refused on
    // the ordinary state route.
    let seeded = TaskRow {
        id: TaskId::new().to_string(),
        goal_id,
        title: "seeded failure".into(),
        state: "failed".into(),
        max_attempts: 2,
        created_at: "2026-01-01T00:00:00Z".into(),
        board_id: "default".into(),
        column_id: "todo".into(),
        ..TaskRow::default()
    };
    repositories
        .tasks
        .insert_task(&seeded)
        .await
        .expect("seeding a failed task");

    let tick = request(&app, "POST", &format!("/api/swarms/{swarm_id}/step"), None).await;
    assert_eq!(tick.status(), StatusCode::OK, "the supervisor tick answers");
    let tick = json(tick).await;
    assert_eq!(
        tick["status"],
        json!("budget_exhausted"),
        "the failure budget is exhausted: {tick}"
    );
    let cancelled = tick["cancelled"]
        .as_array()
        .expect("the response reports the settled cancellations");
    for task_id in &task_ids {
        assert!(
            cancelled.iter().any(|row| row == task_id),
            "task {task_id} was cancelled through the worker path: {tick}"
        );
    }
    assert!(
        tick["cancel_failed"]
            .as_array()
            .is_some_and(|rows| rows.is_empty()),
        "no cancellation failed: {tick}"
    );

    let after = request(&app, "GET", &format!("/api/swarms/{swarm_id}/tasks"), None).await;
    assert_eq!(
        after.status(),
        StatusCode::OK,
        "listing the tasks after the tick"
    );
    let after = json(after).await;
    for row in after["data"]
        .as_array()
        .expect("the task list carries a data array")
    {
        let id = row["id"].as_str().unwrap_or_default();
        if task_ids.iter().any(|task_id| task_id == id) {
            assert_eq!(
                row["state"],
                json!("cancelled"),
                "task {id} is settled cancelled, not stranded: {row}"
            );
        }
    }

    cleanup(repositories, database).await;
}

/// SWM-9: a straggling task is requeued through the lease-fenced worker path
/// (Running -> Retrying), never by writing an illegal Running -> Pending
/// state whose refusal was only logged at debug.
#[tokio::test]
async fn a_straggler_is_requeued_through_the_lease_fenced_worker_path() {
    let (app, repositories, database) = external_app().await;

    let bot_id = create_bot(&app, "straggler-worker").await;
    let created = request(
        &app,
        "POST",
        "/api/swarms",
        Some(json!({
            "goal": "Requeue a straggling task",
            "items": ["a task that will straggle"],
            "members": [{"bot_id": bot_id}],
            "auto_replan": true,
        })),
    )
    .await;
    assert_eq!(created.status(), StatusCode::CREATED, "creating the swarm");
    let created = json(created).await;
    let swarm_id = created["id"]
        .as_str()
        .expect("the swarm response carries its id")
        .to_owned();

    let started = request(&app, "POST", &format!("/api/swarms/{swarm_id}/start"), None).await;
    assert_eq!(started.status(), StatusCode::OK, "starting the swarm");

    let worker = "swm-straggler-test-worker";
    let claim = repositories
        .tasks
        .claim_next_task(worker, 1, 600)
        .await
        .expect("claiming the swarm task")
        .expect("the started swarm has a claimable task");
    let task_id = claim.task.id.to_string();

    // Age the claim so the straggler check fires while the lease stays live:
    // no public route moves a task's start time, so the row is adjusted in
    // the isolated test database directly.
    repositories
        .engine
        .execute_with(
            "UPDATE task SET started_at = d\"2020-01-01T00:00:00Z\", lease_expires = d\"2999-01-01T00:00:00Z\" WHERE record_id = $id AND owner_id = $owner;",
            vec![
                ("id", value(task_id.clone())),
                ("owner", value(LOCAL_OWNER_SCOPE.to_string())),
            ],
        )
        .await
        .expect("aging the claimed task");

    let tick = request(&app, "POST", &format!("/api/swarms/{swarm_id}/step"), None).await;
    assert_eq!(tick.status(), StatusCode::OK, "the supervisor tick answers");
    let tick = json(tick).await;
    let requeued = tick["speculatively_requeued"]
        .as_array()
        .expect("the response reports the requeue outcome");
    assert_eq!(
        requeued.len(),
        1,
        "the straggler is requeued and the outcome is reported: {tick}"
    );
    assert_eq!(requeued[0]["task_id"], json!(task_id));
    assert_eq!(
        requeued[0]["state"],
        json!("retrying"),
        "the requeue lands on the legal Running -> Retrying transition: {tick}"
    );
    assert!(
        tick["requeue_refused"]
            .as_array()
            .is_some_and(|rows| rows.is_empty()),
        "the requeue was not refused: {tick}"
    );

    let tasks = request(&app, "GET", &format!("/api/swarms/{swarm_id}/tasks"), None).await;
    assert_eq!(
        tasks.status(),
        StatusCode::OK,
        "listing the tasks after the tick"
    );
    let tasks = json(tasks).await;
    let row = tasks["data"]
        .as_array()
        .expect("the task list carries a data array")
        .iter()
        .find(|row| row["id"] == json!(task_id))
        .expect("the straggler row is listed");
    assert_eq!(
        row["state"],
        json!("retrying"),
        "the stored task is retrying, not pending: {row}"
    );

    cleanup(repositories, database).await;
}

/// SWM-10: a finished swarm records its checkpoint against a real task id.
/// The swarm id is not a task, so the checkpoint write always threw and the
/// `let _ =` discarded it.
#[tokio::test]
async fn a_finished_swarm_records_a_checkpoint_against_a_real_task() {
    let (app, repositories, database) = external_app().await;

    let bot_id = create_bot(&app, "checkpoint-worker").await;
    let created = create_swarm(
        &app,
        &bot_id,
        "Finish with a recorded checkpoint",
        &["only item"],
    )
    .await;
    let swarm_id = created["id"]
        .as_str()
        .expect("the swarm response carries its id")
        .to_owned();

    let started = request(&app, "POST", &format!("/api/swarms/{swarm_id}/start"), None).await;
    assert_eq!(started.status(), StatusCode::OK, "starting the swarm");

    let worker = "swm-checkpoint-test-worker";
    let claim = repositories
        .tasks
        .claim_next_task(worker, 1, 600)
        .await
        .expect("claiming the swarm task")
        .expect("the started swarm has a claimable task");
    let task_id = claim
        .task
        .id
        .parse::<TaskId>()
        .expect("the claimed task id is canonical");
    repositories
        .tasks
        .complete_task_claim(
            task_id,
            worker,
            "the finished result",
            &json!({"check": "ok"}),
        )
        .await
        .expect("completing the claimed task");

    let tick = request(&app, "POST", &format!("/api/swarms/{swarm_id}/step"), None).await;
    assert_eq!(tick.status(), StatusCode::OK, "the supervisor tick answers");
    let tick = json(tick).await;
    assert_eq!(
        tick["status"],
        json!("completed"),
        "the finished swarm aggregates: {tick}"
    );
    assert_eq!(
        tick["checkpoint_recorded"],
        json!(true),
        "the finished checkpoint was recorded: {tick}"
    );

    let events = request(
        &app,
        "GET",
        &format!("/api/swarms/{swarm_id}/events?limit=100"),
        None,
    )
    .await;
    assert_eq!(events.status(), StatusCode::OK, "reading the event journal");
    let events = json(events).await;
    let events = events.as_array().expect("the event journal is an array");
    assert!(
        events
            .iter()
            .any(|event| event["kind"] == json!("task.checkpoint")
                && event["task_id"] == json!(task_id)),
        "the finished checkpoint is journalled against the real task {task_id}: {events:?}"
    );

    cleanup(repositories, database).await;
}

/// SWM-12: the supervision sweep must disclose its page cap. It supervises at
/// most one page of running swarms, and reporting that page as a complete
/// sweep hid every older swarm.
#[tokio::test]
async fn the_supervision_sweep_discloses_its_page_cap() {
    let (app, repositories, database) = external_app().await;

    let bot_id = create_bot(&app, "sweep-worker").await;
    let created = create_swarm(&app, &bot_id, "Sweep disclosure", &["one item"]).await;
    let swarm_id = created["id"]
        .as_str()
        .expect("the swarm response carries its id")
        .to_owned();
    let started = request(&app, "POST", &format!("/api/swarms/{swarm_id}/start"), None).await;
    assert_eq!(started.status(), StatusCode::OK, "starting the swarm");

    let sweep = request(&app, "POST", "/api/swarms/supervise", None).await;
    assert_eq!(
        sweep.status(),
        StatusCode::OK,
        "the supervision sweep answers"
    );
    let sweep = json(sweep).await;
    assert_eq!(sweep["swept"], json!(1), "one running swarm was swept");
    assert_eq!(
        sweep["cap"],
        json!(32),
        "the sweep discloses the page cap it applies: {sweep}"
    );
    assert_eq!(
        sweep["truncated"],
        json!(false),
        "one running swarm is a complete sweep: {sweep}"
    );

    cleanup(repositories, database).await;
}

/// SWM-1: a duplicate managed-subagent create is a conflict, not a
/// resurrection. The repository is an upsert keyed by owner and name, so a
/// second create used to rewrite the stored row: a fresh id, an `active` state
/// bringing a cancelled worker back, and empty checkpoint/result - while
/// `created_at` stayed the old one and the 201 reported values that were never
/// kept. The fix is in place; this pins it.
#[tokio::test]
async fn a_duplicate_subagent_create_is_a_conflict_not_a_resurrection() {
    let (app, repositories, database) = external_app().await;

    let created = request(
        &app,
        "POST",
        "/api/subagents",
        Some(json!({"name": "resurrect-check", "role": "coder"})),
    )
    .await;
    let created_status = created.status();
    let created = json(created).await;
    assert_eq!(
        created_status,
        StatusCode::CREATED,
        "creating the managed subagent: {created}"
    );
    // This route answers the row directly (no `data` envelope); its id is the
    // one every control route must accept.
    let id = created["id"]
        .as_str()
        .expect("the subagent response carries its id")
        .to_owned();
    let created_at = created["created_at"].clone();
    assert_eq!(
        created["state"],
        json!("active"),
        "a freshly created subagent is active"
    );

    // Give the row the history a re-create used to wipe.
    let checkpoint = request(
        &app,
        "POST",
        &format!("/api/subagents/control/{id}/checkpoint"),
        Some(json!({"step": 3})),
    )
    .await;
    assert_eq!(
        checkpoint.status(),
        StatusCode::OK,
        "recording a checkpoint, got {}",
        checkpoint.status()
    );
    let result = request(
        &app,
        "POST",
        &format!("/api/subagents/control/{id}/result"),
        Some(json!({"result": {"done": false}})),
    )
    .await;
    assert_eq!(
        result.status(),
        StatusCode::OK,
        "recording a result, got {}",
        result.status()
    );

    let cancelled = request(
        &app,
        "POST",
        &format!("/api/subagents/control/{id}/cancel"),
        None,
    )
    .await;
    assert_eq!(
        cancelled.status(),
        StatusCode::OK,
        "cancelling the subagent by its canonical id, got {}",
        cancelled.status()
    );
    let cancelled = json(cancelled).await;
    assert_eq!(cancelled["id"], json!(id), "the cancel answers the same id");
    assert_eq!(
        cancelled["state"],
        json!("cancelled"),
        "the cancel settles the stored row"
    );

    let again = request(
        &app,
        "POST",
        "/api/subagents",
        Some(json!({"name": "resurrect-check", "role": "reviewer"})),
    )
    .await;
    assert_eq!(
        again.status(),
        StatusCode::CONFLICT,
        "a duplicate name is a conflict, not a 201 that resurrects the row"
    );

    let stored = request(&app, "GET", &format!("/api/subagents/control/{id}"), None).await;
    assert_eq!(
        stored.status(),
        StatusCode::OK,
        "the canonical id still resolves after the duplicate create"
    );
    let stored = json(stored).await;
    assert_eq!(
        stored["id"],
        json!(id),
        "the stored id survives the re-create"
    );
    assert_eq!(
        stored["state"],
        json!("cancelled"),
        "the re-create did not resurrect the cancelled row: {stored}"
    );
    assert_eq!(
        stored["checkpoint"],
        json!({"step": 3}),
        "the re-create did not wipe the checkpoint: {stored}"
    );
    assert_eq!(
        stored["result"],
        json!({"done": false}),
        "the re-create did not wipe the result: {stored}"
    );
    assert_eq!(
        stored["created_at"], created_at,
        "the row still reports the timestamp it was stored with"
    );

    cleanup(repositories, database).await;
}
