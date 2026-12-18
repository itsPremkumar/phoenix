//! RED integration tests pinning the swarm/subagent supervisor defects
//! (SWM-3, SWM-4, SWM-7, SWM-11) against the real host router.
//!
//! Every test runs on its own isolated database of the configured external
//! SurrealDB test service - never a local or in-memory datastore - and removes
//! that database at the end. Each test states the contract the host should
//! honour; the host violates it today, so these tests are expected to fail
//! until the corresponding fix lands.

use axum::http::StatusCode;
use axum::Router;
use phoenix_storage_surrealdb::{SurrealRepositories, LOCAL_OWNER_SCOPE};
use serde_json::{json, Value};

mod support {
    include!("support/request_simple.rs");
    include!("support/json.rs");
}

use support::{json, request_simple as request};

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
    let response = request(
        app,
        "POST",
        "/api/swarms",
        Some(json!({
            "goal": objective,
            "items": items,
            "members": [{"bot_id": bot_id}],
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
    assert_eq!(started.status(), StatusCode::OK, "starting the seeded swarm");

    let tasks = request(&app, "GET", &format!("/api/swarms/{swarm_id}/tasks"), None).await;
    assert_eq!(tasks.status(), StatusCode::OK, "listing the swarm tasks");
    let tasks = json(tasks).await;
    let task_rows = tasks["data"]
        .as_array()
        .expect("the task list carries a data array");
    assert_eq!(
        task_rows.len(),
        1,
        "the seeded swarm has exactly one task"
    );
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
