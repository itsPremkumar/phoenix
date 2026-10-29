//! Alpha-compatible experience-library API over the primary SurrealDB ledger.

use axum::body::{to_bytes, Body};
use http::{Method, Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage::capability_ledger::CapabilityLedger;
use phoenix_storage::Store;
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tempfile::tempdir;
use tower::ServiceExt;

async fn request(
    app: &axum::Router,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(path);
    let request_body = match body {
        Some(body) => {
            builder = builder.header("content-type", "application/json");
            Body::from(body.to_string())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(builder.body(request_body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn experience_list_and_detail_match_the_frontend_contract() {
    let directory = tempdir().unwrap();
    let sqlite = Store::new(&directory.path().join("sqlite-sentinel.db")).unwrap();
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories = SurrealRepositories::open_in_memory("harness-experience-contract-test")
        .await
        .unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            capability_ledger: Some(repositories.capability_ledger.clone()),
            ..Default::default()
        },
    );
    let ledger = repositories.capability_ledger.scoped_to("local-user");
    ledger
        .put(
            "harness_experience",
            "planner-exp-1",
            "active",
            json!({
                "experience_id":"planner-exp-1",
                "title":"Planner lesson",
                "lesson":"Keep plans evidence based",
                "finding":"benefit",
                "status":"active",
                "scope":"workspace",
                "task_type":"coding",
                "domain_tags":["rust", "agents"],
                "component_ids":["planner"],
                "created_at":"2026-01-01T00:00:00Z"
            }),
            Some(0),
        )
        .await
        .unwrap();

    let (status, list) = request(
        &app,
        Method::GET,
        "/api/harness/experiences?task_type=coding&scope=workspace&status=active&domain_tag=rust&limit=5",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list["experiences"].as_array().unwrap().len(), 1);
    assert_eq!(list["experiences"][0]["experience_id"], "planner-exp-1");
    assert_eq!(list["experiences"][0]["staleness"], json!([]));
    assert_eq!(list["total"], 1);
    assert_eq!(list["limit"], 5);
    assert_eq!(list["complete"], true);

    let (status, detail) = request(
        &app,
        Method::GET,
        "/api/harness/experiences/planner-exp-1",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["metadata"]["experience_id"], "planner-exp-1");
    assert_eq!(detail["markdown"], "Keep plans evidence based");
    assert_eq!(detail["staleness"], json!([]));
    assert!(detail["redactions"].as_array().is_some());
}

#[tokio::test]
async fn experience_maintenance_is_dry_run_by_default_and_never_deletes_records() {
    let directory = tempdir().unwrap();
    let sqlite = Store::new(&directory.path().join("sqlite-sentinel.db")).unwrap();
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories = SurrealRepositories::open_in_memory("harness-experience-maintenance-test")
        .await
        .unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            capability_ledger: Some(repositories.capability_ledger.clone()),
            ..Default::default()
        },
    );
    let ledger = repositories.capability_ledger.scoped_to("local-user");
    for (id, created_at) in [
        ("lesson-old", "2026-01-01T00:00:00Z"),
        ("lesson-new", "2026-02-01T00:00:00Z"),
    ] {
        ledger
            .put(
                "harness_experience",
                id,
                "active",
                json!({
                    "experience_id":id,
                    "status":"active",
                    "finding":"benefit",
                    "component_ids":["planner"],
                    "created_at":created_at
                }),
                Some(0),
            )
            .await
            .unwrap();
    }

    let (status, report) = request(
        &app,
        Method::POST,
        "/api/harness/experiences/maintain",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["apply"], false);
    assert_eq!(report["plan"]["actions"].as_array().unwrap().len(), 1);
    let unchanged = ledger.get("harness_experience", "lesson-old").await.unwrap().unwrap();
    assert_eq!(unchanged.version, 1);
    assert_eq!(unchanged.body["status"], "active");

    let (status, applied) = request(
        &app,
        Method::POST,
        "/api/harness/experiences/maintain",
        Some(json!({"apply":true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{applied}");
    assert_eq!(applied["applied"][0]["status"], "applied");

    let old = ledger.get("harness_experience", "lesson-old").await.unwrap().unwrap();
    let keeper = ledger.get("harness_experience", "lesson-new").await.unwrap().unwrap();
    assert_eq!(old.body["status"], "superseded");
    assert_eq!(old.body["superseded_by"], "lesson-new");
    assert_eq!(keeper.body["supersedes"], json!(["lesson-old"]));
    assert_eq!(
        ledger.list("harness_experience", None, 10).await.unwrap().len(),
        2,
        "maintenance must preserve both source records"
    );
    assert_eq!(
        ledger.events("harness_experience", "lesson-old", 0, 10).await.unwrap().len(),
        1
    );
    assert_eq!(
        ledger.events("harness_experience", "lesson-new", 0, 10).await.unwrap().len(),
        1
    );
}
