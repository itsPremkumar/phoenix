//! Reachability coverage for the frontend's `/api/bots/roster` and
//! `/api/bot-sections` calls.
//!
//! The roster behavior is owned by the `phoenix-bot` plugin's `BotService`;
//! the host only serves it at the paths `frontend/src/lib/agent-roster.ts` and
//! `frontend/src/lib/bots.ts` call. These tests drive the composed host router
//! the Gateway serves against an isolated namespace/database on the configured
//! external SurrealDB service - never a local or in-memory datastore - and
//! remove that database at the end.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::response::Response;
use axum::Router;
use phoenix_storage_surrealdb::SurrealRepositories;
use serde_json::{json, Value};
use tower::ServiceExt;

mod support {
    include!("support/json.rs");
}

use support::json;

const PASSWORD: &str = "Isolated-Roster-2026!";

struct Fixture {
    app: Router,
    repositories: SurrealRepositories,
    database: String,
}

/// Open one isolated external database and build the composed host router
/// over it. `auth` enables the session-cookie flow the multi-principal test
/// needs; the roster routes themselves are identical either way.
async fn external_app(auth: bool) -> Fixture {
    use phoenix_storage_surrealdb::config::DatabaseSettings;

    let mut settings = DatabaseSettings {
        namespace: phoenix_surreal_engine::config::TEST_SURREAL_NAMESPACE.into(),
        database: format!("api_bot_roster_reach_{}", uuid::Uuid::new_v4().simple()),
        ..Default::default()
    };
    if settings.endpoint.is_none() && settings.path.is_none() {
        settings.endpoint = std::env::var("PHOENIX_SURREAL_ENDPOINT").ok();
        if settings.endpoint.is_none() {
            let endpoints = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../config/endpoints.json");
            if let Ok(content) = std::fs::read_to_string(endpoints) {
                let value: Value =
                    serde_json::from_str(&content).expect("endpoints config is valid JSON");
                let host = value["host"].as_str().expect("endpoint host is configured");
                let port = value["surreal"]
                    .as_u64()
                    .expect("SurrealDB port is configured");
                settings.endpoint = Some(format!("ws://{host}:{port}"));
            }
        }
    }
    settings
        .apply_env_overrides()
        .expect("resolve external database settings");
    settings
        .resolve_credentials()
        .expect("resolve database credentials");
    let database = settings.database.clone();
    let surreal = phoenix_storage_surrealdb::SurrealConfig::from_settings(&settings)
        .expect("configured external SurrealDB");
    assert!(
        matches!(
            surreal.endpoint,
            phoenix_storage_surrealdb::config::SurrealEndpoint::Remote { .. }
        ),
        "bot roster route tests require the configured external SurrealDB service"
    );
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open(
        &surreal,
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .expect("open isolated external database");
    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let mut config = phoenix_config::Config::default();
    let extras = if auth {
        config.auth.enabled = true;
        config.auth.allow_registration = true;
        config.auth.secure_cookies = false;
        phoenix_api::Extras {
            identity_repository: Some(repositories.identity.clone()),
            ownership_repository: Some(repositories.ownership.clone()),
            health_repository: Some(repositories.health.clone()),
            ..Default::default()
        }
    } else {
        phoenix_api::Extras::default()
    };
    let models = phoenix_models::build_router(&config, None, None).expect("build the model router");
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).expect("empty tool registry");
    let app = phoenix_api::router_with_extras(store, config, models, tools, Vec::new(), extras);
    Fixture {
        app,
        repositories,
        database,
    }
}

async fn request(
    app: &Router,
    method: &str,
    path: &str,
    body: Option<Value>,
    cookie: Option<&str>,
) -> Response {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    let body = if let Some(body) = body {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
        Body::from(body.to_string())
    } else {
        Body::empty()
    };
    app.clone()
        .oneshot(builder.body(body).expect("valid request"))
        .await
        .expect("router responded")
}

/// Create one bot in an owner's scope through the compat store facade,
/// exactly as the workforce routes do, and return its row.
async fn create_bot(
    repositories: &SurrealRepositories,
    owner: &str,
    name: &str,
) -> phoenix_storage_surrealdb::BotRow {
    repositories
        .store_for_owner(owner)
        .create_bot(phoenix_storage_surrealdb::BotSpec {
            name,
            display_name: None,
            role: "general",
            soul: Some("You keep the roster honest."),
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

async fn login_cookie(app: &Router, email: &str) -> String {
    let response = request(
        app,
        "POST",
        "/api/v1/auth/login/local",
        Some(json!({"email": email, "password": PASSWORD})),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    response.headers()[header::SET_COOKIE]
        .to_str()
        .expect("cookie header")
        .split(';')
        .next()
        .expect("cookie value")
        .to_owned()
}

async fn user_id(app: &Router, cookie: &str) -> String {
    let me = json(request(app, "GET", "/api/v1/auth/me", None, Some(cookie)).await).await;
    me["id"]
        .as_str()
        .expect("the session names its user")
        .to_owned()
}

async fn cleanup(fixture: Fixture) {
    fixture
        .repositories
        .engine
        .remove_database(&fixture.database)
        .await
        .expect("remove isolated test database");
}

/// Requirement 1 and 2: the frontend path serves the plugin snapshot, and the
/// legacy `{ bots, count }` projection `fetchBotRoster` reads is kept.
/// Requirement 6: no roster answer carries a stored secret.
#[tokio::test]
async fn roster_is_served_at_the_frontend_path_with_the_snapshot_and_legacy_rows() {
    let fixture = external_app(false).await;
    let bot = create_bot(
        &fixture.repositories,
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        "roster-worker",
    )
    .await;

    let secret = "sk-roster-secret";
    let written = request(
        &fixture.app,
        "PUT",
        &format!("/api/bots/{}/settings/providers", bot.name),
        Some(json!({"value": {
            "routing": [{"provider": "openai", "api_key": secret}],
            "fallbacks": ["anthropic"]
        }})),
        None,
    )
    .await;
    assert_eq!(written.status(), StatusCode::OK);

    let response = request(&fixture.app, "GET", "/api/bots/roster", None, None).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json(response).await;

    // The canonical snapshot the agent workspace reads.
    assert!(body["read_at"].is_string(), "read_at is reported: {body}");
    assert!(
        body["hidden_count"].is_number(),
        "hidden_count is reported: {body}"
    );
    assert!(body["sections"].is_array(), "sections are reported: {body}");
    let agents = body["agents"]
        .as_array()
        .expect("the snapshot lists agents");
    assert!(
        agents
            .iter()
            .any(|agent| agent["name"].as_str() == Some(bot.name.as_str())),
        "the snapshot lists the created bot: {body}"
    );

    // The legacy projection `frontend/src/lib/bots.ts::fetchBotRoster` reads.
    let legacy = body["bots"]
        .as_array()
        .expect("the legacy projection is kept");
    assert!(
        legacy
            .iter()
            .any(|row| row["name"].as_str() == Some(bot.name.as_str())),
        "the legacy projection lists the created bot: {body}"
    );
    assert_eq!(body["count"], json!(legacy.len()));

    assert!(
        !body.to_string().contains(secret),
        "the roster leaked a stored secret: {body}"
    );

    cleanup(fixture).await;
}

/// Requirement 5: section create/patch/delete round-trips, a roster patch
/// stores the section, and unknown rows are honest 404s.
#[tokio::test]
async fn sections_and_roster_patch_round_trip() {
    let fixture = external_app(false).await;
    let bot = create_bot(
        &fixture.repositories,
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        "section-worker",
    )
    .await;

    let created = request(
        &fixture.app,
        "POST",
        "/api/bot-sections",
        Some(json!({"name": "Team"})),
        None,
    )
    .await;
    assert_eq!(created.status(), StatusCode::OK);
    let created = json(created).await;
    let section_id = created["id"].as_str().expect("section id").to_owned();
    assert_eq!(created["name"], "Team");

    // The name is the storage identity: creating it again returns the same
    // section instead of silently re-keying it.
    let duplicate = request(
        &fixture.app,
        "POST",
        "/api/bot-sections",
        Some(json!({"name": "Team"})),
        None,
    )
    .await;
    assert_eq!(duplicate.status(), StatusCode::OK);
    assert_eq!(
        json(duplicate).await["id"].as_str(),
        Some(section_id.as_str())
    );

    let other = request(
        &fixture.app,
        "POST",
        "/api/bot-sections",
        Some(json!({"name": "Other"})),
        None,
    )
    .await;
    assert_eq!(other.status(), StatusCode::OK);
    let other_id = json(other).await["id"]
        .as_str()
        .expect("section id")
        .to_owned();
    let taken = request(
        &fixture.app,
        "PATCH",
        &format!("/api/bot-sections/{other_id}"),
        Some(json!({"name": "Team"})),
        None,
    )
    .await;
    assert_eq!(taken.status(), StatusCode::BAD_REQUEST);

    let patched = request(
        &fixture.app,
        "PATCH",
        &format!("/api/bots/{}/roster", bot.name),
        Some(json!({
            "section_id": section_id.clone(),
            "hidden": true,
            "pinned": true,
            "sort_order": 3,
        })),
        None,
    )
    .await;
    assert_eq!(patched.status(), StatusCode::OK);
    let patched = json(patched).await;
    assert_eq!(patched["name"], bot.name);
    assert_eq!(patched["hidden"], true);
    assert_eq!(patched["pinned"], true);
    assert_eq!(patched["section_id"], section_id);

    let roster = json(request(&fixture.app, "GET", "/api/bots/roster", None, None).await).await;
    let agent = roster["agents"]
        .as_array()
        .expect("agents")
        .iter()
        .find(|agent| agent["name"].as_str() == Some(bot.name.as_str()))
        .expect("the patched agent is listed");
    assert_eq!(agent["section_id"], section_id);
    assert_eq!(agent["hidden"], true);
    assert_eq!(roster["hidden_count"], 1);

    let renamed = request(
        &fixture.app,
        "PATCH",
        &format!("/api/bot-sections/{section_id}"),
        Some(json!({"name": "Crew", "sort_order": 5})),
        None,
    )
    .await;
    assert_eq!(renamed.status(), StatusCode::OK);
    let renamed = json(renamed).await;
    assert_eq!(renamed["name"], "Crew");
    assert_eq!(renamed["sort_order"], 5);

    let unknown_agent = request(
        &fixture.app,
        "PATCH",
        "/api/bots/no-such-bot/roster",
        Some(json!({"hidden": true})),
        None,
    )
    .await;
    assert_eq!(unknown_agent.status(), StatusCode::NOT_FOUND);

    let unknown_section = request(
        &fixture.app,
        "PATCH",
        "/api/bot-sections/no-such-section",
        Some(json!({"name": "Nope"})),
        None,
    )
    .await;
    assert_eq!(unknown_section.status(), StatusCode::NOT_FOUND);

    let deleted = request(
        &fixture.app,
        "DELETE",
        &format!("/api/bot-sections/{section_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
    let sections = json(request(&fixture.app, "GET", "/api/bot-sections", None, None).await).await;
    let remaining: Vec<&str> = sections
        .as_array()
        .expect("sections")
        .iter()
        .filter_map(|section| section["id"].as_str())
        .collect();
    assert_eq!(remaining, vec![other_id.as_str()]);

    cleanup(fixture).await;
}

/// Requirement 3: a failed roster read is an error with its reason, never an
/// empty roster. A stored section row the repository cannot decode forces the
/// read to fail without taking the whole datastore down.
#[tokio::test]
async fn a_failed_roster_read_returns_an_error_not_an_empty_roster() {
    let fixture = external_app(false).await;
    create_bot(
        &fixture.repositories,
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        "failure-worker",
    )
    .await;
    // Redefine one section field to a type the repository row cannot read,
    // then store a row of that type: `list_sections` now fails to decode.
    fixture
        .repositories
        .engine
        .execute("DEFINE FIELD OVERWRITE sort_order ON bot_section TYPE string;")
        .await
        .expect("redefine the section sort_order field");
    fixture
        .repositories
        .engine
        .execute(
            "CREATE bot_section:undecodable SET record_id = 'undecodable', \
             owner_id = 'local-user', name = 'Undecodable', sort_order = 'not-a-number', \
             created_at = time::now(), updated_at = time::now();",
        )
        .await
        .expect("store an undecodable section row");

    let response = request(&fixture.app, "GET", "/api/bots/roster", None, None).await;
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    let body = json(response).await;
    let reason = body["detail"]
        .as_str()
        .expect("the failure carries its reason");
    assert!(!reason.trim().is_empty(), "the reason is not empty: {body}");
    assert!(
        body.get("bots").is_none(),
        "a failed read must not answer an empty roster: {body}"
    );

    cleanup(fixture).await;
}

/// Requirement 4: owner scoping is per request - two principals never see each
/// other's roster, and neither sees the other's legacy projection.
#[tokio::test]
async fn two_principals_get_isolated_rosters() {
    let fixture = external_app(true).await;

    let initialized = request(
        &fixture.app,
        "POST",
        "/api/v1/auth/initialize",
        Some(json!({"email": "owner@roster.test", "password": PASSWORD})),
        None,
    )
    .await;
    assert_eq!(initialized.status(), StatusCode::OK);
    let registered = request(
        &fixture.app,
        "POST",
        "/api/v1/auth/register",
        Some(json!({"email": "second@roster.test", "password": PASSWORD})),
        None,
    )
    .await;
    assert_eq!(registered.status(), StatusCode::OK);

    let owner_cookie = login_cookie(&fixture.app, "owner@roster.test").await;
    let second_cookie = login_cookie(&fixture.app, "second@roster.test").await;
    let owner_id = user_id(&fixture.app, &owner_cookie).await;
    let second_id = user_id(&fixture.app, &second_cookie).await;
    assert_ne!(owner_id, second_id);

    create_bot(&fixture.repositories, &owner_id, "owner-worker").await;
    create_bot(&fixture.repositories, &second_id, "second-worker").await;

    let owner_roster = json(
        request(
            &fixture.app,
            "GET",
            "/api/bots/roster",
            None,
            Some(&owner_cookie),
        )
        .await,
    )
    .await;
    let owner_names: Vec<&str> = owner_roster["bots"]
        .as_array()
        .expect("legacy rows")
        .iter()
        .filter_map(|row| row["name"].as_str())
        .collect();
    assert_eq!(owner_names, vec!["owner-worker"]);
    let owner_agents: Vec<&str> = owner_roster["agents"]
        .as_array()
        .expect("agents")
        .iter()
        .filter_map(|agent| agent["name"].as_str())
        .collect();
    assert_eq!(owner_agents, vec!["owner-worker"]);

    let second_roster = json(
        request(
            &fixture.app,
            "GET",
            "/api/bots/roster",
            None,
            Some(&second_cookie),
        )
        .await,
    )
    .await;
    let second_names: Vec<&str> = second_roster["bots"]
        .as_array()
        .expect("legacy rows")
        .iter()
        .filter_map(|row| row["name"].as_str())
        .collect();
    assert_eq!(second_names, vec!["second-worker"]);
    let second_agents: Vec<&str> = second_roster["agents"]
        .as_array()
        .expect("agents")
        .iter()
        .filter_map(|agent| agent["name"].as_str())
        .collect();
    assert_eq!(second_agents, vec!["second-worker"]);

    cleanup(fixture).await;
}
