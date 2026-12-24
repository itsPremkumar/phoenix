//! Per-bot logs integration suite: the logs surface reconciles the existing
//! bot event log with the frontend reader's contract
//! (`frontend/src/lib/bot-logs.ts`).
//!
//! Decisions pinned here (see task-D-report.md):
//! - Lines carry no `level`: the stored events have none, so the field is
//!   omitted and the frontend reader reports `unknown` - never invented.
//! - `component` is the constant `bot.events`, the only source these lines
//!   can honestly claim.
//! - `level`/`component` query parameters are accepted and ignored: the
//!   panel applies those filters client-side over the returned page.
//! - Lines are newest-first (matching `/events`), `at` is RFC3339, and
//!   `next_cursor` is always `null` (no pagination).
//! - An unknown or foreign bot answers 404 exactly like an absent route, so
//!   no oracle reveals another caller's bot; a known owned bot never 404s.
//!
//! Each test drives the real plugin router over an isolated database of the
//! external SurrealDB test service, presenting the caller as a `Principal`
//! request extension exactly as the host auth middleware does. The host
//! `/api/bots/{id}/logs` handler shares the same `BotService` path.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::response::Response;
use axum::Router;
use phoenix_bot::{BotService, SurrealBotStore};
use phoenix_security::identity::{Principal, Role, UserId};
use phoenix_storage_surrealdb::{SurrealConfig, SurrealRepositories};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Arc;
use tower::ServiceExt as _;

mod support {
    include!("support/json.rs");
}

use support::json;

struct Fixture {
    app: Router,
    repositories: SurrealRepositories,
    database: String,
}

impl Fixture {
    async fn open() -> Result<Fixture, Box<dyn std::error::Error>> {
        let surreal = SurrealConfig::isolated_for_tests()?;
        let database = surreal.database.clone();
        let repositories = SurrealRepositories::open(
            &surreal,
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await?;
        let store = Arc::new(
            SurrealBotStore::new(repositories.bots.clone())
                .with_config(repositories.bot_config.clone())
                .with_messages(repositories.agent_messages.clone()),
        );
        let app = phoenix_bot::create_bot_router(Arc::new(BotService::new(store)));
        Ok(Fixture {
            app,
            repositories,
            database,
        })
    }

    async fn cleanup(self) -> Result<(), Box<dyn std::error::Error>> {
        self.repositories
            .engine
            .remove_database(&self.database)
            .await?;
        Ok(())
    }
}

/// One human caller: an owning session principal.
fn caller(email: &str) -> Principal {
    let mut roles = BTreeSet::new();
    roles.insert(Role::Owner);
    Principal::user(UserId::new(), email, roles)
}

async fn request(
    app: &Router,
    method: &str,
    path: &str,
    body: Option<Value>,
    caller: Option<&Principal>,
) -> Result<Response, Box<dyn std::error::Error>> {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(caller) = caller {
        builder = builder.extension(caller.clone());
    }
    let body = match body {
        Some(body) => {
            builder = builder.header(axum::http::header::CONTENT_TYPE, "application/json");
            Body::from(body.to_string())
        }
        None => Body::empty(),
    };
    Ok(app.clone().oneshot(builder.body(body)?).await?)
}

/// Create one bot as `caller` through the plugin router; return its id.
async fn create_bot(
    app: &Router,
    caller: &Principal,
    name: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = request(
        app,
        "POST",
        "/",
        Some(json!({
            "name": name,
            "role": "general",
            "actor": "test-caller",
            "max_concurrency": 1
        })),
        Some(caller),
    )
    .await?;
    let status = response.status();
    let body = json(response).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "creating bot {name} as its owner: {body}"
    );
    body["data"]["id"]
        .as_str()
        .ok_or_else(|| std::io::Error::other("the created bot response omitted its id"))
        .map(str::to_owned)
        .map_err(Into::into)
}

fn logs_path(id: &str) -> String {
    format!("/{id}/logs")
}

#[tokio::test]
async fn logs_are_scoped_to_the_bot() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::open().await?;
    let alice = caller("alice@logs.fixture");
    let bob = caller("bob@logs.fixture");
    let alice_bot = create_bot(&fixture.app, &alice, "alice-logs-bot").await?;

    // The owner reads her own bot's log: a known bot never 404s.
    let own = request(
        &fixture.app,
        "GET",
        &logs_path(&alice_bot),
        None,
        Some(&alice),
    )
    .await?;
    assert_eq!(own.status(), StatusCode::OK, "the owner reads her bot's logs");

    // Another principal gets the same 404 an unknown bot gets, and the body
    // reveals neither the bot nor any of its events.
    let foreign = request(
        &fixture.app,
        "GET",
        &logs_path(&alice_bot),
        None,
        Some(&bob),
    )
    .await?;
    assert_eq!(
        foreign.status(),
        StatusCode::NOT_FOUND,
        "another principal's bot log must read as not found"
    );
    let body = json(foreign).await;
    assert!(
        !body.to_string().contains("alice-logs-bot"),
        "the refusal must not leak the bot: {body}"
    );

    // An unknown bot is the same typed 404 (documented conflation with the
    // route-absent answer the frontend already handles as unavailable).
    let unknown = request(
        &fixture.app,
        "GET",
        &logs_path("no-such-bot"),
        None,
        Some(&alice),
    )
    .await?;
    assert_eq!(unknown.status(), StatusCode::NOT_FOUND);

    fixture.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn logs_require_principal() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::open().await?;
    let alice = caller("alice@logs.fixture");
    let id = create_bot(&fixture.app, &alice, "principal-probe").await?;

    let refused = request(&fixture.app, "GET", &logs_path(&id), None, None).await?;
    assert_eq!(
        refused.status(),
        StatusCode::UNAUTHORIZED,
        "a request without a principal must be refused"
    );
    let body = json(refused).await;
    assert!(
        body.get("lines").is_none(),
        "a refused request must not carry log lines: {body}"
    );

    // The same route answers the owner, so the refusal is about the missing
    // principal, not a route that never serves logs.
    let own = request(&fixture.app, "GET", &logs_path(&id), None, Some(&alice)).await?;
    assert_eq!(own.status(), StatusCode::OK, "the owner reads the log");

    fixture.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn logs_shape_matches_the_frontend_reader() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::open().await?;
    let alice = caller("alice@logs.fixture");
    let id = create_bot(&fixture.app, &alice, "shape-bot").await?;

    // A second event (pause) so ordering and limit have something to act on.
    let paused = request(
        &fixture.app,
        "POST",
        &format!("/{id}/pause"),
        Some(json!({"reason": "shape probe pause"})),
        Some(&alice),
    )
    .await?;
    assert_eq!(paused.status(), StatusCode::OK, "pause as the owner");

    let response = request(
        &fixture.app,
        "GET",
        &logs_path(&id),
        None,
        Some(&alice),
    )
    .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json(response).await;

    assert!(body["lines"].is_array(), "lines is an array: {body}");
    assert_eq!(
        body["next_cursor"],
        Value::Null,
        "no pagination: next_cursor is always null: {body}"
    );
    let lines = body["lines"]
        .as_array()
        .ok_or_else(|| std::io::Error::other("lines field is not an array"))?;
    assert!(
        lines.len() >= 2,
        "create + pause events are both reported: {body}"
    );
    for line in lines {
        // The exact keys the tolerant frontend reader consumes.
        assert!(
            line.get("level").is_none(),
            "no level is invented from the event kind: {line}"
        );
        let at = line["at"]
            .as_str()
            .ok_or_else(|| std::io::Error::other("timestamp is not a string"))?;
        assert!(at.contains('T'), "at is RFC3339: {at}");
        assert_eq!(
            line["component"], "bot.events",
            "the only honest component: {line}"
        );
        assert!(
            line["message"].as_str().is_some_and(|m| !m.is_empty()),
            "message is reported text: {line}"
        );
    }
    // Newest-first: timestamps never increase down the page.
    for pair in lines.windows(2) {
        let newer = pair
            .first()
            .and_then(|line| line["at"].as_str())
            .ok_or_else(|| std::io::Error::other("newer timestamp is missing"))?;
        let older = pair
            .get(1)
            .and_then(|line| line["at"].as_str())
            .ok_or_else(|| std::io::Error::other("older timestamp is missing"))?;
        assert!(newer >= older, "newest-first ordering: {newer} then {older}");
    }

    // `level`/`component` are accepted and ignored server-side (the panel
    // filters client-side); `limit` bounds the page.
    let filtered = request(
        &fixture.app,
        "GET",
        &format!("{}?level=error&component=other&limit=1", logs_path(&id)),
        None,
        Some(&alice),
    )
    .await?;
    assert_eq!(filtered.status(), StatusCode::OK);
    let filtered = json(filtered).await;
    assert_eq!(
        filtered["lines"]
            .as_array()
            .ok_or_else(|| std::io::Error::other("filtered lines field is not an array"))?
            .len(),
        1,
        "limit bounds the page while level/component do not filter: {filtered}"
    );

    fixture.cleanup().await?;
    Ok(())
}
