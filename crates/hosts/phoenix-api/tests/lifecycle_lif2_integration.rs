//! Route-level coverage for the lifecycle sweep findings LIF2-2, LIF2-3,
//! LIF2-7 and LIF2-8 (companies, channel bindings, MCP config, channels).
//!
//! These tests follow the external-store route test pattern: an isolated
//! namespace/database on the configured SurrealDB service, never a local or
//! in-memory datastore. Each test removes its database at the end.

use axum::http::StatusCode;
use axum::Router;
use phoenix_storage_surrealdb::{CapabilityLedger, SurrealRepositories};
use serde_json::{json, Value};

mod support {
    include!("support/request_simple.rs");
    include!("support/json.rs");
}

use support::{json as read_json, request_simple as request};

async fn external_app() -> (Router, SurrealRepositories, String) {
    use phoenix_storage_surrealdb::config::DatabaseSettings;

    let mut settings = DatabaseSettings {
        namespace: phoenix_surreal_engine::config::TEST_SURREAL_NAMESPACE.into(),
        database: format!("api_lifecycle_{}", uuid::Uuid::new_v4().simple()),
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
        "lifecycle route tests require the configured external SurrealDB service"
    );
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open(
        &surreal,
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .expect("open isolated external database");
    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let config = phoenix_config::Config::default();
    let models = phoenix_models::build_router(&config, None, None).expect("build the model router");
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).expect("empty tool registry");
    let app = phoenix_api::router_with_extras(
        store,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            company_os_repository: Some(repositories.company_os.clone()),
            capability_ledger: Some(repositories.capability_ledger.clone()),
            ..Default::default()
        },
    );
    (app, repositories, database)
}

async fn cleanup(repositories: &SurrealRepositories, database: &str) {
    repositories
        .engine
        .remove_database(database)
        .await
        .expect("remove isolated test database");
}

fn ledger(repositories: &SurrealRepositories) -> std::sync::Arc<dyn CapabilityLedger> {
    repositories
        .capability_ledger
        .scoped_to(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
}

fn live_channels(body: &Value) -> Vec<String> {
    body["live"]
        .as_array()
        .expect("live is an array")
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn deleting_a_company_stays_deleted() {
    let (app, repositories, database) = external_app().await;

    let created = request(
        &app,
        "POST",
        "/api/companies",
        Some(json!({
            "prompt": "Operate a durable test company",
            "name": "Durable Co",
        })),
    )
    .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let created = read_json(created).await;
    let company_id = created["company"]["company_id"]
        .as_str()
        .expect("the created company has an id")
        .to_string();

    let fetched = request(&app, "GET", &format!("/api/companies/{company_id}"), None).await;
    assert_eq!(fetched.status(), StatusCode::OK);

    let deleted = request(
        &app,
        "DELETE",
        &format!("/api/companies/{company_id}"),
        None,
    )
    .await;
    assert_eq!(deleted.status(), StatusCode::OK);
    assert_eq!(read_json(deleted).await["deleted"], true);

    // The legacy import path must not resurrect the company on the next read.
    let after = request(&app, "GET", &format!("/api/companies/{company_id}"), None).await;
    assert_eq!(
        after.status(),
        StatusCode::NOT_FOUND,
        "a deleted company must not be re-imported by the next GET"
    );

    let listed = request(&app, "GET", "/api/companies", None).await;
    assert_eq!(listed.status(), StatusCode::OK);
    let listed = read_json(listed).await;
    let ids: Vec<&str> = listed["companies"]
        .as_array()
        .expect("companies is an array")
        .iter()
        .filter_map(|company| company["company_id"].as_str())
        .collect();
    assert!(!ids.contains(&company_id.as_str()));

    cleanup(&repositories, &database).await;
}

#[tokio::test]
async fn a_binding_code_is_single_use_under_racing_redemptions() {
    let (app, repositories, database) = external_app().await;
    let ledger = ledger(&repositories);
    let now = chrono::Utc::now().timestamp();
    let code = format!("race-{}", uuid::Uuid::new_v4().simple());
    let state_id = format!("chanstate_{}", uuid::Uuid::new_v4().simple());
    ledger
        .put(
            "channel_binding_state",
            &state_id,
            "pending",
            json!({
                "provider": "slack",
                "owner": phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
                "code": code,
                "consumed": false,
                "created_at": now,
                "expires_at": now + 600,
            }),
            Some(0),
        )
        .await
        .expect("seed the binding code");

    let first = request(
        &app,
        "POST",
        "/api/channels/slack/redeem",
        Some(json!({"code": code, "external_account_id": "acct-race-1"})),
    );
    let second = request(
        &app,
        "POST",
        "/api/channels/slack/redeem",
        Some(json!({"code": code, "external_account_id": "acct-race-2"})),
    );
    let (first, second) = tokio::join!(first, second);
    let statuses = [first.status(), second.status()];
    let minted = statuses
        .iter()
        .filter(|status| **status == StatusCode::CREATED)
        .count();
    assert_eq!(
        minted, 1,
        "exactly one redemption may mint a connection, got {statuses:?}"
    );
    let connections = ledger
        .list("channel_connection", None, 50)
        .await
        .expect("list connections");
    assert_eq!(
        connections.len(),
        1,
        "racing redemptions must not mint two connections"
    );

    cleanup(&repositories, &database).await;
}

#[tokio::test]
async fn disconnecting_a_connection_unregisters_the_live_adapter() {
    let (app, repositories, database) = external_app().await;
    let ledger = ledger(&repositories);
    let now = chrono::Utc::now().timestamp();
    let connection_id = format!("chanconn_{}", uuid::Uuid::new_v4().simple());
    ledger
        .put(
            "channel_connection",
            &connection_id,
            "connected",
            json!({
                "connection_id": connection_id,
                "provider": "slack",
                "owner": phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
                "status": "connected",
                "external_account_id": "acct-live",
                "created_at": now,
                "updated_at": now,
            }),
            Some(0),
        )
        .await
        .expect("seed the connection");

    // A callback URL registers a live webhook adapter for the provider without
    // needing provider credentials.
    let bound = request(
        &app,
        "POST",
        "/api/channels/slack/bind-bot",
        Some(json!({"callback_url": "http://127.0.0.1:9/slack-callback"})),
    )
    .await;
    assert_eq!(bound.status(), StatusCode::OK);

    let providers = request(&app, "GET", "/api/channels/providers", None).await;
    assert_eq!(providers.status(), StatusCode::OK);
    assert!(
        live_channels(&read_json(providers).await).contains(&"slack".to_string()),
        "the adapter is live before the disconnect"
    );

    let disconnected = request(
        &app,
        "DELETE",
        &format!("/api/channels/connections/{connection_id}"),
        None,
    )
    .await;
    assert_eq!(disconnected.status(), StatusCode::OK);
    let disconnected = read_json(disconnected).await;
    assert_eq!(disconnected["status"], "disconnected");
    assert_eq!(disconnected["live_adapter_stopped"], true);

    let providers = request(&app, "GET", "/api/channels/providers", None).await;
    assert!(
        !live_channels(&read_json(providers).await).contains(&"slack".to_string()),
        "the adapter must be unregistered after the disconnect"
    );

    cleanup(&repositories, &database).await;
}

#[tokio::test]
async fn mcp_config_crud_declares_its_runtime_is_staged() {
    let (app, repositories, database) = external_app().await;
    let ledger = ledger(&repositories);
    ledger
        .put(
            "mcp_server",
            "staged-server",
            "configured",
            json!({"name": "staged-server", "transport": "stdio", "command": "true"}),
            Some(0),
        )
        .await
        .expect("seed the MCP server");

    let patched = request(
        &app,
        "PATCH",
        "/api/mcp/config",
        Some(json!({"server_name": "staged-server", "enabled": false})),
    )
    .await;
    assert_eq!(patched.status(), StatusCode::OK);
    let patched = read_json(patched).await;
    assert_eq!(patched["applies_on_restart"], true);
    assert_eq!(patched["runtime"], "staged");

    let replaced = request(
        &app,
        "PUT",
        "/api/mcp/config",
        Some(json!({"servers": [{"name": "other-server", "command": "true"}], "replace": true})),
    )
    .await;
    assert_eq!(replaced.status(), StatusCode::OK);
    let replaced = read_json(replaced).await;
    assert_eq!(replaced["applies_on_restart"], true);
    assert_eq!(replaced["runtime"], "staged");
    assert_eq!(replaced["result"]["removed"][0], "staged-server");

    let deleted = request(&app, "DELETE", "/api/mcp/config/servers/other-server", None).await;
    assert_eq!(deleted.status(), StatusCode::OK);
    let deleted = read_json(deleted).await;
    assert_eq!(deleted["deleted"], true);
    assert_eq!(deleted["applies_on_restart"], true);
    assert_eq!(deleted["runtime"], "staged");
    assert!(deleted["runtime_note"]
        .as_str()
        .expect("a runtime note")
        .contains("until"));

    cleanup(&repositories, &database).await;
}
