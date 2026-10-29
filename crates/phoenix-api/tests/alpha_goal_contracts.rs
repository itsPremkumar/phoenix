use axum::body::{to_bytes, Body};
use http::{Method, Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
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
    let body = match body {
        Some(body) => {
            builder = builder.header("content-type", "application/json");
            Body::from(body.to_string())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, value)
}

#[tokio::test]
async fn alpha_goal_contract_plan_and_attempt_lifecycle_uses_surreal_ledger() {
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
    let repositories = SurrealRepositories::open_in_memory("alpha-goal-contract-api-test")
        .await
        .unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            capability_ledger: Some(repositories.capability_ledger.clone()),
            ..Default::default()
        },
    );

    let (status, _) = request(
        &app,
        Method::POST,
        "/api/goals/contracts",
        Some(json!({"objective": "Ship", "owner_id": "forged"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, contract) = request(
        &app,
        Method::POST,
        "/api/goals/contracts",
        Some(json!({"objective": "Ship the durable task API"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let contract_id = contract["id"].as_str().unwrap();
    assert_eq!(contract["objective"], "Ship the durable task API");
    assert_eq!(contract["status"], "active");
    assert!(contract["owner_id"].as_str().is_some_and(|owner| !owner.is_empty()));

    let (status, list) = request(&app, Method::GET, "/api/goals/contracts", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["id"], contract_id);

    let (status, detail) = request(
        &app,
        Method::GET,
        &format!("/api/goals/contracts/{contract_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["id"], contract_id);

    let (status, plan) = request(
        &app,
        Method::POST,
        &format!("/api/goals/contracts/{contract_id}/plans"),
        Some(json!({"content": {"steps": ["implement", "verify"]}})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(plan["version"], 1);
    assert_eq!(plan["status"], "draft");
    let plan_id = plan["id"].as_str().unwrap();

    let (status, _) = request(
        &app,
        Method::POST,
        &format!("/api/goals/contracts/{contract_id}/attempts"),
        Some(json!({"plan_id": plan_id, "intent": "Execute the approved plan"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, approved) = request(
        &app,
        Method::POST,
        &format!("/api/goals/contracts/{contract_id}/plans/1/approve"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(approved["id"], plan_id);
    assert_eq!(approved["status"], "approved");

    let (status, _) = request(
        &app,
        Method::POST,
        &format!("/api/goals/contracts/{contract_id}/plans/1/approve"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, _) = request(
        &app,
        Method::POST,
        &format!("/api/goals/contracts/{contract_id}/attempts"),
        Some(json!({"plan_id": plan_id, "intent": "Execute", "extra": true})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, attempt) = request(
        &app,
        Method::POST,
        &format!("/api/goals/contracts/{contract_id}/attempts"),
        Some(json!({"plan_id": plan_id, "intent": "Execute the approved plan"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(attempt["status"], "pending");
    let attempt_id = attempt["id"].as_str().unwrap();

    for (target, expected) in [("running", StatusCode::OK), ("succeeded", StatusCode::OK)] {
        let (status, transitioned) = request(
            &app,
            Method::POST,
            &format!("/api/goals/contracts/{contract_id}/attempts/{attempt_id}/transition"),
            Some(json!({"status": target})),
        )
        .await;
        assert_eq!(status, expected);
        assert_eq!(transitioned["status"], target);
    }

    let (status, rejected) = request(
        &app,
        Method::POST,
        &format!("/api/goals/contracts/{contract_id}/attempts/{attempt_id}/transition"),
        Some(json!({"status": "running"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(rejected["error"].as_str().is_some());

    let (status, _) = request(
        &app,
        Method::POST,
        &format!("/api/goals/contracts/{contract_id}/attempts/{attempt_id}/transition"),
        Some(json!({"status": "unknown"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, second_plan) = request(
        &app,
        Method::POST,
        &format!("/api/goals/contracts/{contract_id}/plans"),
        Some(json!({"content": {"steps": ["ship"]}})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(second_plan["version"], 2);
    let (status, second_approved) = request(
        &app,
        Method::POST,
        &format!("/api/goals/contracts/{contract_id}/plans/2/approve"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second_approved["status"], "approved");
    let (status, old_plan) = request(
        &app,
        Method::POST,
        &format!("/api/goals/contracts/{contract_id}/plans/1/approve"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(old_plan["error"].as_str().is_some());
}
