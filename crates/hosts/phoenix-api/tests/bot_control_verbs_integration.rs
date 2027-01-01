//! Bot control verbs must report what actually happened.
//!
//! `escalate` and `screen/takeover` are only real once the bot is paused: an
//! answer that claims the bot was stopped while the pause failed would tell an
//! operator a runaway bot is under control when it keeps running. These tests
//! drive the composed host router against an isolated namespace/database on
//! the configured external SurrealDB service - never a local or in-memory
//! datastore - and remove that database at the end.

use axum::http::StatusCode;
use axum::Router;
use phoenix_storage_surrealdb::{BotRepository, SurrealRepositories};
use serde_json::json;

mod support {
    include!("support/external_app.rs");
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

async fn external_app() -> (Router, SurrealRepositories, String) {
    support::external_app_with("api_bot_control", |_, _, _| {}).await
}

async fn create_bot(repositories: &SurrealRepositories) -> phoenix_storage_surrealdb::BotRow {
    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    store
        .create_bot(phoenix_storage_surrealdb::BotSpec {
            name: "control-worker",
            display_name: Some("Control Worker"),
            role: "general",
            soul: Some("You keep the control verbs honest."),
            model: None,
            department: None,
            capabilities: &[],
            toolsets: &[],
            skills: &[],
            budget: None,
            max_concurrency: 1,
            metadata: None,
            actor: "test",
        })
        .await
        .expect("create bot")
}

async fn archive(repositories: &SurrealRepositories, bot_id: &str) {
    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    store
        .archive_bot(bot_id, "test archive", "test")
        .await
        .expect("archive the bot");
}

async fn cleanup(repositories: SurrealRepositories, database: String) {
    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove isolated test database");
}

/// An archived bot cannot be paused, so an escalation must not answer success.
#[tokio::test]
async fn escalating_a_bot_that_cannot_be_paused_is_not_reported_as_escalated() {
    let (app, repositories, database) = external_app().await;
    let bot = create_bot(&repositories).await;
    archive(&repositories, &bot.id).await;

    let response = request(
        &app,
        "POST",
        &format!("/api/bots/{}/escalate", bot.id),
        Some(json!({"reason": "runaway"})),
    )
    .await;
    assert!(
        !response.status().is_success(),
        "an escalation that did not pause the bot must not answer success: {}",
        response.status()
    );
    let body = json(response).await;
    assert_ne!(
        body["escalated"],
        json!(true),
        "the answer must not claim the bot was stopped: {body}"
    );

    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let stored = store
        .get_bot(&bot.id)
        .await
        .expect("read the bot")
        .expect("the bot exists");
    assert!(
        stored.paused_at.is_none(),
        "the archived bot was not paused and must not be reported as paused"
    );

    cleanup(repositories, database).await;
}

/// A takeover requires the bot to be stopped; a failed pause leaves no takeover.
#[tokio::test]
async fn a_takeover_that_cannot_pause_the_bot_is_not_recorded() {
    let (app, repositories, database) = external_app().await;
    let bot = create_bot(&repositories).await;
    archive(&repositories, &bot.id).await;

    let response = request(
        &app,
        "POST",
        &format!("/api/bots/{}/screen/takeover", bot.id),
        None,
    )
    .await;
    assert!(
        !response.status().is_success(),
        "a takeover that did not pause the bot must not answer success: {}",
        response.status()
    );

    let screen = request(&app, "GET", &format!("/api/bots/{}/screen", bot.id), None).await;
    assert_eq!(screen.status(), StatusCode::OK);
    let body = json(screen).await;
    assert_eq!(
        body["takeover_active"],
        json!(false),
        "a failed pause must not be recorded as a takeover: {body}"
    );

    cleanup(repositories, database).await;
}
