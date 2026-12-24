//! Bot ownership integration suite: the `phoenix.bot.core` plugin router must
//! resolve its caller and scope every bot read/write to that caller.
//!
//! Each test drives the real plugin router over an isolated database of the
//! external SurrealDB test service (never a local or in-memory datastore), and
//! presents the caller as a `Principal` request extension exactly as the host
//! auth middleware does. A request without a principal is anonymous, and the
//! plugin must refuse it instead of acting as the operator.
//!
//! The negative direction is always paired with the positive one: a refusal is
//! only meaningful when the owner still sees their own bot.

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

/// Create one bot through the plugin router as `caller` and return the route's
/// answer (`{ "bot": ..., "data": ... }`).
async fn create_bot(
    app: &Router,
    caller: &Principal,
    name: &str,
) -> Result<Value, Box<dyn std::error::Error>> {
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
    Ok(body)
}

fn bot_id(created: &Value) -> Result<String, Box<dyn std::error::Error>> {
    created["data"]["id"]
        .as_str()
        .ok_or_else(|| std::io::Error::other("the created bot response omitted its id"))
        .map(str::to_owned)
        .map_err(Into::into)
}

async fn listed_names(
    app: &Router,
    caller: &Principal,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let response = request(app, "GET", "/", None, Some(caller)).await?;
    assert_eq!(response.status(), StatusCode::OK, "listing as a caller");
    let body = json(response).await;
    let bots = body["bots"]
        .as_array()
        .ok_or_else(|| std::io::Error::other("the list route omitted the bots array"))?;
    Ok(bots
        .iter()
        .filter_map(|bot| bot["name"].as_str().map(str::to_string))
        .collect())
}

#[tokio::test]
async fn bot_plugin_route_without_principal_is_refused() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::open().await?;
    let alice = caller("alice@ownership.fixture");
    let created = create_bot(&fixture.app, &alice, "unowned-probe").await?;
    let name = created["data"]["name"]
        .as_str()
        .ok_or_else(|| std::io::Error::other("created bot response omitted its name"))?
        .to_string();

    let refused = request(&fixture.app, "GET", "/", None, None).await?;
    assert_eq!(
        refused.status(),
        StatusCode::UNAUTHORIZED,
        "a request without a principal must be refused"
    );
    let body = json(refused).await;
    assert!(
        !body.to_string().contains(&name),
        "a refused request must not list bots: {body}"
    );

    // The same route answers the bot's owner, so the refusal above is about
    // the missing principal, not a route that never lists anything.
    assert_eq!(listed_names(&fixture.app, &alice).await?, vec![name]);

    fixture.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn bot_plugin_list_scoped_to_principal() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::open().await?;
    let alice = caller("alice@ownership.fixture");
    let bob = caller("bob@ownership.fixture");
    create_bot(&fixture.app, &alice, "alice-only").await?;
    create_bot(&fixture.app, &bob, "bob-only").await?;

    assert_eq!(
        listed_names(&fixture.app, &alice).await?,
        vec!["alice-only".to_string()],
        "Alice's list must hold exactly her own bot"
    );
    assert_eq!(
        listed_names(&fixture.app, &bob).await?,
        vec!["bob-only".to_string()],
        "Bob's list must hold exactly his own bot"
    );

    fixture.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn bot_plugin_patch_other_principals_bot_is_refused() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::open().await?;
    let alice = caller("alice@ownership.fixture");
    let bob = caller("bob@ownership.fixture");
    let id = bot_id(&create_bot(&fixture.app, &alice, "alice-patch-target").await?)?;

    let refused = request(
        &fixture.app,
        "PATCH",
        &format!("/{id}"),
        Some(json!({"display_name": "hijacked"})),
        Some(&bob),
    )
    .await?;
    assert!(
        matches!(
            refused.status(),
            StatusCode::NOT_FOUND | StatusCode::FORBIDDEN
        ),
        "another principal's patch must be refused, got {}",
        refused.status()
    );

    let after = request(&fixture.app, "GET", &format!("/{id}"), None, Some(&alice)).await?;
    assert_eq!(after.status(), StatusCode::OK);
    let body = json(after).await;
    assert_eq!(
        body["display_name"], "alice-patch-target",
        "the refused patch must not change Alice's bot: {body}"
    );

    fixture.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn bot_get_other_principals_bot_is_not_found() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::open().await?;
    let alice = caller("alice@ownership.fixture");
    let bob = caller("bob@ownership.fixture");
    let id = bot_id(&create_bot(&fixture.app, &alice, "alice-get-target").await?)?;

    let refused = request(&fixture.app, "GET", &format!("/{id}"), None, Some(&bob)).await?;
    assert_eq!(
        refused.status(),
        StatusCode::NOT_FOUND,
        "another principal's bot must read as not found"
    );
    let body = json(refused).await;
    assert!(
        !body.to_string().contains("alice-get-target"),
        "the refusal must not leak the bot: {body}"
    );

    let own = request(&fixture.app, "GET", &format!("/{id}"), None, Some(&alice)).await?;
    assert_eq!(own.status(), StatusCode::OK, "the owner still reads it");

    fixture.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn bot_delete_other_principals_bot_is_refused_and_row_survives() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::open().await?;
    let alice = caller("alice@ownership.fixture");
    let bob = caller("bob@ownership.fixture");
    let id = bot_id(&create_bot(&fixture.app, &alice, "alice-delete-target").await?)?;

    let refused = request(
        &fixture.app,
        "DELETE",
        &format!("/{id}"),
        None,
        Some(&bob),
    )
    .await?;
    assert_eq!(
        refused.status(),
        StatusCode::NOT_FOUND,
        "another principal must not delete the bot"
    );

    let survives = request(&fixture.app, "GET", &format!("/{id}"), None, Some(&alice)).await?;
    assert_eq!(
        survives.status(),
        StatusCode::OK,
        "the refused delete must leave Alice's row in place"
    );

    // The owner can still delete it, so the refusal above is about ownership.
    let deleted = request(
        &fixture.app,
        "DELETE",
        &format!("/{id}"),
        None,
        Some(&alice),
    )
    .await?;
    assert_eq!(deleted.status(), StatusCode::OK, "the owner deletes it");

    fixture.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn bot_settings_write_other_principals_bot_is_refused() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::open().await?;
    let alice = caller("alice@ownership.fixture");
    let bob = caller("bob@ownership.fixture");
    let id = bot_id(&create_bot(&fixture.app, &alice, "alice-settings-target").await?)?;
    let path = format!("/{id}/settings/general");

    let own = request(
        &fixture.app,
        "PUT",
        &path,
        Some(json!({"value": {"tone": "calm"}})),
        Some(&alice),
    )
    .await?;
    assert_eq!(own.status(), StatusCode::OK, "the owner writes settings");

    let refused = request(
        &fixture.app,
        "PUT",
        &path,
        Some(json!({"value": {"tone": "hijacked"}})),
        Some(&bob),
    )
    .await?;
    assert_eq!(
        refused.status(),
        StatusCode::NOT_FOUND,
        "another principal must not write the bot's settings"
    );

    let read = request(&fixture.app, "GET", &path, None, Some(&alice)).await?;
    assert_eq!(read.status(), StatusCode::OK);
    let body = json(read).await;
    assert_eq!(
        body["value"]["tone"], "calm",
        "the refused write must not change the stored setting: {body}"
    );

    fixture.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn bot_inbox_read_other_principals_bot_is_refused() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::open().await?;
    let alice = caller("alice@ownership.fixture");
    let bob = caller("bob@ownership.fixture");
    let id = bot_id(&create_bot(&fixture.app, &alice, "alice-inbox-target").await?)?;
    let path = format!("/{id}/inbox");

    let own = request(&fixture.app, "GET", &path, None, Some(&alice)).await?;
    assert_eq!(own.status(), StatusCode::OK, "the owner reads the inbox");

    let refused = request(&fixture.app, "GET", &path, None, Some(&bob)).await?;
    assert_eq!(
        refused.status(),
        StatusCode::NOT_FOUND,
        "another principal must not read the bot's inbox"
    );

    fixture.cleanup().await?;
    Ok(())
}
