//! Route-level delegation admission for the durable subagent batch create
//! route.
//!
//! Every case runs through the real host router in-process against an isolated
//! database of the configured external SurrealDB service - never a local or
//! in-memory datastore. The negative comes first: a bot at its child cap must
//! be refused with the typed reason and leave no batch row behind, while a bot
//! with a different policy is admitted in the same run.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt as _;

use phoenix_storage_surrealdb::{SurrealRepositories, LOCAL_OWNER_SCOPE};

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
        "the route tests run only against the external SurrealDB service"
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

async fn request(
    app: &Router,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(path);
    let body = match body {
        Some(value) => {
            builder = builder.header("content-type", "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(builder.body(body).expect("a valid request"))
        .await
        .expect("the router answered");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("a readable body");
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("a JSON body")
    };
    (status, value)
}

/// Registers one bot through the real workforce route and returns its id.
async fn create_bot(app: &Router, name: &str, delegation: Option<Value>) -> String {
    let mut body = json!({"name": name, "role": "general"});
    if let Some(policy) = delegation {
        body["metadata"] = json!({"delegation": policy});
    }
    let (status, value) = request(app, "POST", "/api/bots", Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "creating bot {name}: {value}");
    value["data"]["id"]
        .as_str()
        .expect("the bot response carries data.id")
        .to_owned()
}

/// Seeds one active child run attributed to the bot, the usage the child cap
/// is measured from.
async fn seed_active_child(store: &phoenix_storage_surrealdb::Store, bot_id: &str) {
    let parent_thread = phoenix_core::ThreadId::new();
    store
        .create_thread(parent_thread, None, None)
        .await
        .expect("the parent thread exists");
    let parent_run = phoenix_core::RunId::new();
    store
        .create_run(parent_run, parent_thread, "parent request")
        .await
        .expect("the parent run exists");
    let child_thread = phoenix_core::ThreadId::new();
    store
        .create_thread(child_thread, None, None)
        .await
        .expect("the child thread exists");
    let child_run = phoenix_core::RunId::new();
    store
        .create_run_with_parent(child_run, child_thread, "child task", Some(parent_run))
        .await
        .expect("the child run exists");
    store
        .set_run_agent(child_run, bot_id)
        .await
        .expect("the child run records its bot");
}

async fn batch_rows(app: &Router) -> Vec<Value> {
    let (status, listed) = request(app, "GET", "/api/subagents/batches", None).await;
    assert_eq!(status, StatusCode::OK, "listing batches: {listed}");
    listed["data"]
        .as_array()
        .expect("a batch list")
        .clone()
}

#[tokio::test]
async fn a_bot_at_its_cap_is_refused_by_the_route_and_no_batch_row_is_created() {
    let (app, repositories, database) = external_app().await;
    let store = repositories.store_for_owner(LOCAL_OWNER_SCOPE);

    let bot_a = create_bot(
        &app,
        "cap-bot-a",
        Some(json!({"can_delegate": true, "max_children": 1})),
    )
    .await;
    seed_active_child(&store, &bot_a).await;

    let (status, refusal) = request(
        &app,
        "POST",
        "/api/subagents/batches",
        Some(json!({"bot_id": bot_a, "prompts": ["one"]})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "refusal: {refusal}");
    let detail = refusal["detail"].as_str().expect("a refusal message");
    assert!(detail.contains("child cap of 1"), "{detail}");
    assert!(detail.contains("1 active plus 1 requested"), "{detail}");
    assert!(
        batch_rows(&app).await.is_empty(),
        "a refused admission must not create a batch row"
    );

    // Bot B has a different policy and is admitted in the same run, even
    // though bot A is still at its cap.
    let bot_b = create_bot(
        &app,
        "cap-bot-b",
        Some(json!({"can_delegate": true, "max_children": 4})),
    )
    .await;
    let (status, created) = request(
        &app,
        "POST",
        "/api/subagents/batches",
        Some(json!({"bot_id": bot_b, "prompts": ["one", "two"]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "bot B: {created}");
    assert_eq!(created["data"]["task_count"], json!(2));
    assert_eq!(batch_rows(&app).await.len(), 1);

    cleanup(repositories, database).await;
}

#[tokio::test]
async fn a_cancelled_batch_cannot_be_recreated() {
    let (app, repositories, database) = external_app().await;
    let bot = create_bot(
        &app,
        "cancel-bot",
        Some(json!({"can_delegate": true, "max_children": 4})),
    )
    .await;
    let (status, created) = request(
        &app,
        "POST",
        "/api/subagents/batches",
        Some(json!({"bot_id": bot, "prompts": ["one"]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let batch_id = created["data"]["id"]
        .as_str()
        .expect("the batch response carries data.id")
        .to_owned();

    let (status, cancelled) = request(
        &app,
        "PATCH",
        &format!("/api/subagents/batches/{batch_id}/state"),
        Some(json!({"state": "cancelled"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "cancelling: {cancelled}");

    let (status, refusal) = request(
        &app,
        "POST",
        "/api/subagents/batches",
        Some(json!({"bot_id": bot, "retry_of": batch_id, "prompts": ["again"]})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "recreating: {refusal}");
    assert!(
        refusal["detail"]
            .as_str()
            .expect("a refusal message")
            .contains("cancelled"),
        "{refusal}"
    );
    assert_eq!(
        batch_rows(&app).await.len(),
        1,
        "a cancelled batch is never duplicated"
    );

    cleanup(repositories, database).await;
}

#[tokio::test]
async fn a_bot_without_a_declared_policy_cannot_delegate() {
    let (app, repositories, database) = external_app().await;
    let bot = create_bot(&app, "plain-bot", None).await;
    let (status, refusal) = request(
        &app,
        "POST",
        "/api/subagents/batches",
        Some(json!({"bot_id": bot, "prompts": ["one"]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "an undeclared policy must fail closed: {refusal}"
    );
    assert!(
        refusal["detail"]
            .as_str()
            .expect("a refusal message")
            .contains("not allowed to delegate"),
        "{refusal}"
    );
    assert!(batch_rows(&app).await.is_empty());

    cleanup(repositories, database).await;
}

#[tokio::test]
async fn a_request_without_a_bot_keeps_the_legacy_batch_path() {
    let (app, repositories, database) = external_app().await;
    let (status, created) = request(
        &app,
        "POST",
        "/api/subagents/batches",
        Some(json!({"prompts": ["one", "two"]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(batch_rows(&app).await.len(), 1);

    cleanup(repositories, database).await;
}
