//! Removed bot verb stubs must stay removed.
//!
//! Seven bot routes answered success-shaped JSON without doing the work and
//! had no consumer: `clone-engine`, `route-task`, `record-task`, `workflow`,
//! `soul/backfill`, `handoff` and `generate-org`. The real handoff is the
//! ledger-backed `POST /api/bots/handoff` (parity-rest) and the real clone is
//! `POST /api/bots/{bot_id}/clone`, so those two stay pinned as working while
//! the removed paths must not answer success.
//!
//! These tests drive the composed host router against an isolated
//! namespace/database on the external SurrealDB test service - never a local
//! or in-memory datastore - and remove that database at the end.

use axum::http::StatusCode;
use axum::Router;
use phoenix_storage_surrealdb::SurrealRepositories;
use serde_json::{json, Value};

mod support {
    include!("support/request_simple.rs");
    include!("support/json.rs");
}

use support::{json, request_simple as request};

struct Fixture {
    app: Router,
    repositories: SurrealRepositories,
    database: String,
}

impl Fixture {
    async fn open() -> Result<Fixture, Box<dyn std::error::Error>> {
        let surreal = phoenix_storage_surrealdb::SurrealConfig::isolated_for_tests()?;
        let database = surreal.database.clone();
        let repositories =
            SurrealRepositories::open(&surreal, phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
                .await?;
        let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
        let config = phoenix_config::Config::default();
        let models = phoenix_models::build_router(&config, None, None)?;
        let tools = phoenix_tools::ToolRegistry::new(&[], true, &[])?;
        let extras = phoenix_api::Extras {
            capability_ledger: Some(repositories.capability_ledger.clone()),
            ..Default::default()
        };
        let app = phoenix_api::router_with_extras(store, config, models, tools, Vec::new(), extras);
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

/// Create one bot through the real host route and return its id.
async fn create_bot(app: &Router, name: &str) -> Result<String, Box<dyn std::error::Error>> {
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
        "bot {name} must be created"
    );
    json(response).await["data"]["id"]
        .as_str()
        .ok_or_else(|| std::io::Error::other("created bot response omitted its id"))
        .map(str::to_owned)
        .map_err(Into::into)
}

/// Every removed sub-resource path, with a body the old stub answered success
/// for. A 404 for an existing bot proves the route is gone, not that the bot
/// lookup failed.
fn removed_verbs(bot_id: &str) -> Vec<(String, Value)> {
    vec![
        (
            format!("/api/bots/{bot_id}/clone-engine"),
            json!({"count": 2}),
        ),
        (
            format!("/api/bots/{bot_id}/route-task"),
            json!({"role": "general"}),
        ),
        (
            format!("/api/bots/{bot_id}/record-task"),
            json!({"title": "stub work"}),
        ),
        (
            format!("/api/bots/{bot_id}/workflow"),
            json!({"steps": ["one"]}),
        ),
        (format!("/api/bots/{bot_id}/soul/backfill"), json!({})),
        (
            format!("/api/bots/{bot_id}/handoff"),
            json!({"to_bot": "someone"}),
        ),
    ]
}

#[tokio::test]
async fn removed_bot_verb_routes_return_404() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::open().await?;
    let bot_id = create_bot(&fixture.app, "removed-verb-probe").await?;

    for (path, body) in removed_verbs(&bot_id) {
        let response = request(&fixture.app, "POST", &path, Some(body)).await;
        assert!(
            matches!(
                response.status(),
                StatusCode::NOT_FOUND | StatusCode::SERVICE_UNAVAILABLE
            ),
            "{path} must be absent instead of answering {}",
            response.status()
        );
    }

    fixture.cleanup().await?;
    Ok(())
}

/// `POST /api/bots/generate-org` is removed, but the surviving
/// `GET/PATCH/DELETE /api/bots/{bot_id}` route claims the same path shape, so
/// the host answers 405 Method Not Allowed rather than 404. The old stub
/// answered success (`{"created": false, ...}`); 405 with no POST in `Allow`
/// is the honest observable and must never be a success body again.
#[tokio::test]
async fn removed_generate_org_route_is_not_served() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::open().await?;

    let response = request(
        &fixture.app,
        "POST",
        "/api/bots/generate-org",
        Some(json!({"departments": ["engineering"]})),
    )
    .await;
    assert_eq!(
        response.status(),
        StatusCode::METHOD_NOT_ALLOWED,
        "generate-org is gone; only the /api/bots/{{bot_id}} method router may claim the path"
    );
    let allow = response
        .headers()
        .get(axum::http::header::ALLOW)
        .ok_or_else(|| std::io::Error::other("method refusal omitted the Allow header"))?
        .to_str()?;
    assert!(
        !allow.contains("POST"),
        "the removed verb must not be advertised in Allow: {allow}"
    );

    fixture.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn real_handoff_route_still_works() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::open().await?;
    create_bot(&fixture.app, "handoff-sender").await?;
    create_bot(&fixture.app, "handoff-recipient").await?;

    let response = request(
        &fixture.app,
        "POST",
        "/api/bots/handoff",
        Some(json!({
            "from_bot": "handoff-sender",
            "to_bot": "handoff-recipient",
            "objective": "carry the ledger-backed handoff",
        })),
    )
    .await;
    assert_eq!(
        response.status(),
        StatusCode::CREATED,
        "the real handoff route must accept a valid handoff"
    );
    let body = json(response).await;
    assert_eq!(body["from_bot"], json!("handoff-sender"));
    assert_eq!(body["to_bot"], json!("handoff-recipient"));
    assert_eq!(body["status"], json!("accepted"));

    fixture.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn clone_route_still_works() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::open().await?;
    let source_id = create_bot(&fixture.app, "clone-source").await?;

    let response = request(
        &fixture.app,
        "POST",
        &format!("/api/bots/{source_id}/clone"),
        Some(json!({"name": "clone-copy"})),
    )
    .await;
    assert_eq!(
        response.status(),
        StatusCode::CREATED,
        "the real clone route must create the clone"
    );
    let body = json(response).await;
    assert_eq!(body["name"], json!("clone-copy"));
    assert_ne!(
        body["id"],
        json!(source_id),
        "the clone must be a new profile, not the source"
    );

    fixture.cleanup().await?;
    Ok(())
}
