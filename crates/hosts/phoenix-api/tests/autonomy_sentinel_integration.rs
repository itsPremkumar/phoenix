//! Route-level coverage for the Sentinel autonomy routes owned by
//! `crates/hosts/phoenix-api-parity-ext/src/autonomy.rs` (sweep findings
//! CTR5-3, CTR5-12, CTR5-13):
//!
//! * a repair pass is refused instead of silently running observe-only, and
//!   an observe-only pass says so in its report;
//! * the escalation/report lists apply `limit`/`status` and declare
//!   truncation honestly;
//! * an escalation resolution note is persisted in the record body.
//!
//! External-store pattern: an isolated namespace/database on the configured
//! SurrealDB service, never a local or in-memory datastore. Each test removes
//! its database at the end.

use axum::http::StatusCode;
use axum::Router;
use phoenix_storage_surrealdb::SurrealRepositories;
use serde_json::{json, Value};

mod support {
    include!("support/request_simple.rs");
    include!("support/json.rs");
}

use support::{json as body_json, request_simple as request};

async fn external_app() -> (Router, SurrealRepositories, String) {
    use phoenix_storage_surrealdb::config::DatabaseSettings;

    let mut settings = DatabaseSettings {
        namespace: phoenix_surreal_engine::config::TEST_SURREAL_NAMESPACE.into(),
        database: format!("api_sentinel_{}", uuid::Uuid::new_v4().simple()),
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
        "Sentinel route tests require the configured external SurrealDB service"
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
            capability_ledger: Some(repositories.capability_ledger.clone()),
            ..Default::default()
        },
    );
    (app, repositories, database)
}

async fn seed_escalation(repositories: &SurrealRepositories, id: &str, state: &str, kind: &str) {
    repositories
        .capability_ledger
        .put(
            "sentinel_escalation",
            id,
            state,
            json!({
                "kind": kind,
                "subject": "worker-1",
                "detail": "the worker failed",
                "raised_at": "2026-12-18T00:00:00Z",
            }),
            Some(0),
        )
        .await
        .expect("seed the escalation");
}

/// CTR5-3: `auto_heal=true` must be refused (this server has no repair engine)
/// and an observe-only pass must report the mode it actually ran.
#[tokio::test]
async fn a_repair_claim_is_refused_and_an_observe_only_pass_reports_its_mode() {
    let (app, repositories, database) = external_app().await;

    let refused = request(
        &app,
        "POST",
        "/api/autonomy/sentinel/run",
        Some(json!({"auto_heal": true})),
    )
    .await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let refused = body_json(refused).await;
    let message = refused["error"].as_str().unwrap_or("");
    assert!(message.contains("not implemented"), "{message}");
    assert!(message.contains("no repair"), "{message}");

    // The refusal wrote no report: a refused pass is not a completed pass.
    let reports = request(&app, "GET", "/api/autonomy/sentinel/reports", None).await;
    assert_eq!(body_json(reports).await["total"], json!(0));

    let ran = request(
        &app,
        "POST",
        "/api/autonomy/sentinel/run",
        Some(json!({"auto_heal": false})),
    )
    .await;
    assert_eq!(ran.status(), StatusCode::CREATED);
    let ran = body_json(ran).await;
    assert_eq!(ran["body"]["mode"], "observe_only");
    assert_eq!(ran["body"]["auto_heal"], false);

    // A bodyless POST keeps working and is observe-only too.
    let bodyless = request(&app, "POST", "/api/autonomy/sentinel/run", None).await;
    assert_eq!(bodyless.status(), StatusCode::CREATED);
    assert_eq!(body_json(bodyless).await["body"]["mode"], "observe_only");

    // Two reports exist; a limit=1 read returns one and says it truncated.
    let bounded = request(&app, "GET", "/api/autonomy/sentinel/reports?limit=1", None).await;
    assert_eq!(bounded.status(), StatusCode::OK);
    let bounded = body_json(bounded).await;
    assert_eq!(bounded["returned"], json!(1));
    assert_eq!(bounded["total"], json!(2));
    assert_eq!(bounded["truncated"], json!(true));
    assert_eq!(bounded["reports"].as_array().map(Vec::len), Some(1));

    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove isolated test database");
}

/// CTR5-12: the list routes must apply the client's `limit`/`status` and
/// declare truncation instead of silently returning a fixed cap.
#[tokio::test]
async fn the_escalation_list_applies_limit_and_status_and_declares_truncation() {
    let (app, repositories, database) = external_app().await;
    seed_escalation(&repositories, "esc_open_1", "open", "record_failed").await;
    seed_escalation(&repositories, "esc_open_2", "open", "record_blocked").await;
    seed_escalation(&repositories, "esc_done", "resolved", "record_failed").await;

    let full = request(&app, "GET", "/api/autonomy/sentinel/escalations", None).await;
    assert_eq!(full.status(), StatusCode::OK);
    let full = body_json(full).await;
    assert_eq!(full["total"], json!(3));
    assert_eq!(full["returned"], json!(3));
    assert_eq!(full["truncated"], json!(false));

    let bounded = request(
        &app,
        "GET",
        "/api/autonomy/sentinel/escalations?limit=2",
        None,
    )
    .await;
    assert_eq!(bounded.status(), StatusCode::OK);
    let bounded = body_json(bounded).await;
    assert_eq!(bounded["limit"], json!(2));
    assert_eq!(bounded["returned"], json!(2));
    assert_eq!(bounded["total"], json!(3));
    assert_eq!(bounded["truncated"], json!(true));
    assert_eq!(bounded["escalations"].as_array().map(Vec::len), Some(2));

    let open = request(
        &app,
        "GET",
        "/api/autonomy/sentinel/escalations?limit=2&status=open",
        None,
    )
    .await;
    assert_eq!(open.status(), StatusCode::OK);
    let open = body_json(open).await;
    assert_eq!(open["status"], "open");
    assert_eq!(open["returned"], json!(2));
    assert_eq!(open["total"], json!(2));
    assert_eq!(open["truncated"], json!(false));
    let rows = open["escalations"].as_array().expect("escalation rows");
    assert!(rows.iter().all(|row| row["state"] == "open"));

    let refused = request(
        &app,
        "GET",
        "/api/autonomy/sentinel/escalations?limit=201",
        None,
    )
    .await;
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let refused = body_json(refused).await;
    assert!(refused["error"]
        .as_str()
        .unwrap_or("")
        .contains("between 1 and 200"));

    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove isolated test database");
}

/// CTR5-13: the note the operator typed on resolve must reach the record body.
#[tokio::test]
async fn resolving_an_escalation_persists_the_operators_note() {
    let (app, repositories, database) = external_app().await;
    seed_escalation(&repositories, "esc_note", "open", "record_failed").await;

    let resolved = request(
        &app,
        "POST",
        "/api/autonomy/sentinel/escalations/esc_note/resolve",
        Some(json!({"note": "  Restarted the worker; index rebuilt.  "})),
    )
    .await;
    assert_eq!(resolved.status(), StatusCode::OK);
    let resolved = body_json(resolved).await;
    assert_eq!(resolved["state"], "resolved");
    assert_eq!(
        resolved["body"]["resolution_note"],
        "Restarted the worker; index rebuilt."
    );
    assert!(resolved["body"]["resolved_at"].is_string());

    // A fresh read from the store carries the note, not just the response.
    let listed = request(
        &app,
        "GET",
        "/api/autonomy/sentinel/escalations?status=resolved",
        None,
    )
    .await;
    let listed = body_json(listed).await;
    assert_eq!(
        listed["escalations"][0]["body"]["resolution_note"],
        "Restarted the worker; index rebuilt."
    );

    // An invalid note is refused before any state change.
    seed_escalation(&repositories, "esc_bad_note", "open", "queue_starvation").await;
    let refused = request(
        &app,
        "POST",
        "/api/autonomy/sentinel/escalations/esc_bad_note/resolve",
        Some(json!({"note": 7})),
    )
    .await;
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let stored = repositories
        .capability_ledger
        .get("sentinel_escalation", "esc_bad_note")
        .await
        .expect("read the seeded escalation")
        .expect("the seeded escalation exists");
    assert_eq!(stored.state, "open", "a refused note changes nothing");

    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove isolated test database");
}
