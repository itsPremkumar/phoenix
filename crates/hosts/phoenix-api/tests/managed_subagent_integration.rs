//! Managed subagents are created once and updated in place.
//!
//! The repository is an upsert keyed by owner and name, so a second create for
//! an existing name used to rewrite the row: a fresh id, `active` state
//! resurrecting a cancelled worker, and its checkpoint/result wiped. These
//! tests drive the composed host router against an isolated namespace/database
//! on the configured external SurrealDB service - never a local or in-memory
//! datastore - and remove that database at the end.

use axum::http::StatusCode;
use axum::Router;
use phoenix_storage_surrealdb::SurrealRepositories;
use serde_json::json;

mod support {
    include!("support/external_app.rs");
    include!("support/request_simple.rs");
    include!("support/json.rs");
}

use support::{json, request_simple as request};

async fn external_app() -> (Router, SurrealRepositories, String) {
    support::external_app_with("api_managed_subagents", |_, _, _| {}).await
}

async fn cleanup(repositories: SurrealRepositories, database: String) {
    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove isolated test database");
}

#[tokio::test]
async fn re_creating_a_managed_subagent_conflicts_and_keeps_the_stored_row() {
    let (app, repositories, database) = external_app().await;

    let created = request(
        &app,
        "POST",
        "/api/subagents",
        Some(json!({"name": "worker-a", "role": "coder"})),
    )
    .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let created = json(created).await;
    let id = created["id"].clone();
    let created_at = created["created_at"].clone();

    // Give the row the state a re-create used to overwrite.
    let checkpoint = request(
        &app,
        "POST",
        "/api/subagents/control/worker-a/checkpoint",
        Some(json!({"step": 3})),
    )
    .await;
    assert_eq!(checkpoint.status(), StatusCode::OK);
    let cancelled = request(&app, "POST", "/api/subagents/worker-a/cancel", None).await;
    assert_eq!(cancelled.status(), StatusCode::OK);

    let again = request(
        &app,
        "POST",
        "/api/subagents",
        Some(json!({"name": "worker-a", "role": "reviewer"})),
    )
    .await;
    assert_eq!(
        again.status(),
        StatusCode::CONFLICT,
        "a duplicate name is a conflict, not an overwrite"
    );

    let stored = request(&app, "GET", "/api/subagents/worker-a", None).await;
    assert_eq!(stored.status(), StatusCode::OK);
    let stored = json(stored).await;
    assert_eq!(stored["id"], id, "the stored id survives the re-create");
    assert_eq!(stored["state"], json!("cancelled"));
    assert_eq!(stored["checkpoint"], json!({"step": 3}));
    assert_eq!(
        stored["created_at"], created_at,
        "the row still reports the timestamp it was stored with"
    );

    cleanup(repositories, database).await;
}

#[tokio::test]
async fn a_rejected_subagent_update_writes_no_field() {
    let (app, repositories, database) = external_app().await;

    let created = request(
        &app,
        "POST",
        "/api/subagents",
        Some(json!({"name": "worker-b", "role": "coder", "bot_name": "bot-a"})),
    )
    .await;
    assert_eq!(created.status(), StatusCode::CREATED);

    let rejected = request(
        &app,
        "PUT",
        "/api/subagents/worker-b",
        Some(json!({"role": "reviewer", "bot_name": "bot-b", "state": "not-a-state"})),
    )
    .await;
    assert_eq!(rejected.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let stored = request(&app, "GET", "/api/subagents/worker-b", None).await;
    assert_eq!(stored.status(), StatusCode::OK);
    let stored = json(stored).await;
    assert_eq!(
        stored["role"],
        json!("coder"),
        "the 422 must not leave the role written"
    );
    assert_eq!(stored["bot_name"], json!("bot-a"));
    assert_eq!(stored["state"], json!("active"));

    let accepted = request(
        &app,
        "PUT",
        "/api/subagents/worker-b",
        Some(json!({"role": "reviewer", "state": "paused"})),
    )
    .await;
    assert_eq!(accepted.status(), StatusCode::OK);
    let stored = json(request(&app, "GET", "/api/subagents/worker-b", None).await).await;
    assert_eq!(stored["role"], json!("reviewer"));
    assert_eq!(stored["state"], json!("paused"));

    cleanup(repositories, database).await;
}
