//! Phase-0 harness for the subagents/swarms consolidation.
//!
//! Seeds two bots, one swarm and one batch through the real host router on an
//! isolated database of the configured external SurrealDB service - never a
//! local or in-memory datastore - and proves every count equals its rows and
//! every read is owner-scoped. Later workstreams (W1-W7) build their RED tests
//! on this harness.

use axum::http::StatusCode;
use axum::Router;
use phoenix_storage_surrealdb::{
    BatchRepository, BotRepository, SurrealRepositories, SwarmRepository, LOCAL_OWNER_SCOPE,
};
use serde_json::json;

mod support {
    include!("support/request_simple.rs");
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
        "the harness runs only against the external SurrealDB service"
    );
    let database = surreal.database.clone();
    let repositories = SurrealRepositories::open(&surreal, LOCAL_OWNER_SCOPE)
        .await
        .expect("open the isolated external database");
    let store = repositories.store_for_owner(LOCAL_OWNER_SCOPE);
    let config = phoenix_config::Config::default();
    let models = phoenix_models::build_router(&config, None, None).expect("build the model router");
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).expect("empty tool registry");
    let app = phoenix_api::router_with_extras(
        store,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras::default(),
    );
    (app, repositories, database)
}

async fn cleanup(repositories: SurrealRepositories, database: String) {
    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove the isolated test database");
}

#[tokio::test]
async fn two_bots_one_swarm_one_batch_round_trip_against_the_isolated_store() {
    let (app, repositories, database) = external_app().await;

    // -- two bots through the real route --------------------------------
    let mut bot_ids = Vec::new();
    for name in ["harness-alpha", "harness-beta"] {
        let response = request(
            &app,
            "POST",
            "/api/bots",
            Some(json!({"name": name, "role": "general"})),
        )
        .await;
        assert_eq!(
            response.status(),
            StatusCode::CREATED,
            "creating bot {name}"
        );
        let body = json(response).await;
        let id = body["data"]["id"]
            .as_str()
            .expect("the bot response carries data.id")
            .to_owned();
        bot_ids.push(id);
    }

    // -- one swarm over both bots ---------------------------------------
    let created_swarm = request(
        &app,
        "POST",
        "/api/swarms",
        Some(json!({
            "goal": "Harness goal: prove the subagent/swarm loop",
            "items": ["first harness item", "second harness item"],
            "members": [{"bot_id": bot_ids[0]}, {"bot_id": bot_ids[1]}],
            "max_concurrency": 2,
        })),
    )
    .await;
    assert_eq!(created_swarm.status(), StatusCode::CREATED);
    let created_swarm = json(created_swarm).await;
    let swarm_id = created_swarm["id"]
        .as_str()
        .expect("the swarm response carries its id")
        .to_owned();
    let swarm_goal = created_swarm["goal_id"]
        .as_str()
        .expect("the swarm response carries its goal id")
        .to_owned();
    assert_eq!(created_swarm["status"], json!("planning"));

    // -- one batch under the same goal -----------------------------------
    let created_batch = request(
        &app,
        "POST",
        "/api/subagents/batches",
        Some(json!({
            "prompts": ["read the sources", "write the fix"],
            "goal_id": swarm_goal,
        })),
    )
    .await;
    let created_batch_status = created_batch.status();
    let created_batch = json(created_batch).await;
    assert_eq!(
        created_batch_status,
        StatusCode::CREATED,
        "creating the batch: {created_batch}"
    );
    let batch_id = created_batch["data"]["id"]
        .as_str()
        .expect("the batch response carries data.id")
        .to_owned();
    assert_eq!(created_batch["data"]["task_count"], json!(2));
    assert_eq!(created_batch["data"]["state"], json!("planning"));

    // -- API read-back: each list shows exactly its one row ---------------
    let swarms = request(&app, "GET", "/api/swarms", None).await;
    assert_eq!(swarms.status(), StatusCode::OK);
    let swarms = json(swarms).await;
    assert_eq!(swarms["data"].as_array().map(Vec::len), Some(1));
    assert_eq!(swarms["data"][0]["id"], json!(swarm_id));

    let batches = request(&app, "GET", "/api/subagents/batches", None).await;
    assert_eq!(batches.status(), StatusCode::OK);
    let batches = json(batches).await;
    assert_eq!(batches["data"].as_array().map(Vec::len), Some(1));

    let tasks = request(
        &app,
        "GET",
        &format!("/api/subagents/batches/{batch_id}/tasks"),
        None,
    )
    .await;
    assert_eq!(tasks.status(), StatusCode::OK);
    assert_eq!(json(tasks).await["data"].as_array().map(Vec::len), Some(2));

    // -- counts equal rows at the repository level -------------------------
    assert_eq!(repositories.bots.count_bots().await.expect("count bots"), 2);
    assert_eq!(
        repositories
            .bots
            .list_bots(None, None, 10)
            .await
            .expect("list bots")
            .len(),
        2
    );

    let swarm_rows = repositories
        .swarms
        .list_swarms(None, None, 10)
        .await
        .expect("list swarms");
    assert_eq!(swarm_rows.len(), 1);
    let swarm = repositories
        .swarms
        .get_swarm(&swarm_id)
        .await
        .expect("read swarm")
        .expect("the created swarm exists");
    assert_eq!(swarm.state, "planning");
    let members = repositories
        .swarms
        .list_swarm_members(&swarm_id)
        .await
        .expect("list swarm members");
    assert_eq!(members.len(), 2);
    let member_ids: std::collections::HashSet<&str> =
        members.iter().map(|member| member.bot_id.as_str()).collect();
    let created_ids: std::collections::HashSet<&str> =
        bot_ids.iter().map(String::as_str).collect();
    assert_eq!(member_ids, created_ids);

    let batch_rows = repositories
        .batches
        .list(None, 10)
        .await
        .expect("list batches");
    assert_eq!(batch_rows.len(), 1);
    let batch = repositories
        .batches
        .get(&batch_id)
        .await
        .expect("read batch")
        .expect("the created batch exists");
    assert_eq!(batch.task_count, 2);
    assert_eq!(
        repositories
            .batches
            .tasks(&batch_id, 10)
            .await
            .expect("list batch tasks")
            .len(),
        2
    );
    let counts = repositories
        .batches
        .state_counts()
        .await
        .expect("batch state counts");
    assert_eq!(
        counts.total(),
        1,
        "every batch is counted in exactly one state"
    );
    assert_eq!(counts.planning, 1);

    // -- owner scope: another owner sees nothing ---------------------------
    let other = repositories.scoped_to("other-owner");
    assert_eq!(
        other.bots.count_bots().await.expect("count other bots"),
        0
    );
    assert!(other
        .swarms
        .list_swarms(None, None, 10)
        .await
        .expect("list other swarms")
        .is_empty());
    assert!(other
        .batches
        .list(None, 10)
        .await
        .expect("list other batches")
        .is_empty());
    assert!(other
        .batches
        .get(&batch_id)
        .await
        .expect("read other batch")
        .is_none());

    cleanup(repositories, database).await;
}
