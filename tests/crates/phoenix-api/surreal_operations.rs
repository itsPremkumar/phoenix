use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_core::RunId;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::OperationsRepository;
use phoenix_storage_surrealdb::{SurrealEngine, SurrealOperationsRepository};
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tower::ServiceExt;

async fn send(app: axum::Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn ensure_credential_key() {
    static SET_KEY: std::sync::Once = std::sync::Once::new();
    SET_KEY.call_once(|| {
        // Fixed test-only material: never use this key outside ephemeral test stores.
        std::env::set_var(
            "PHOENIX_CREDENTIAL_KEY",
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        );
    });
}

#[tokio::test]
async fn operator_apis_use_the_injected_surreal_repository() {
    ensure_credential_key();
    let sqlite = phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
        .await
        .unwrap()
        .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let engine = SurrealEngine::open_isolated().await.unwrap();
    // The credential-request routes require the durable capability ledger.
    let capability_ledger = phoenix_storage_surrealdb::SurrealCapabilityLedger::new(
        engine.clone(),
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    );
    let repository = SurrealOperationsRepository::new(engine);
    repository
        .record_rsi_prediction(0.75, Some(RunId::new()))
        .await
        .unwrap();

    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            operations_repository: Some(std::sync::Arc::new(repository.clone())),
            capability_ledger: Some(std::sync::Arc::new(capability_ledger)),
            ..Default::default()
        },
    );

    let (status, result) = send(
        app.clone(),
        Request::post("/api/benchmarks/suites/search/run")
            .header("content-type", "application/json")
            .body(Body::from(json!({"cases":[{"passed":true}]}).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{result}");
    let (status, suites) = send(
        app.clone(),
        Request::get("/api/benchmarks/suites")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{suites}");
    assert_eq!(suites["data"][0]["suite"], "search");

    let (status, requested) = send(
        app.clone(),
        Request::post("/api/credentials/pending")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"provider":"local","reason":"configure provider"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{requested}");
    let (status, submitted) = send(
        app.clone(),
        Request::post("/api/credentials/submit")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"provider":"local","secret":"sk-test"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{submitted}");
    let (status, credentials) = send(
        app.clone(),
        Request::get("/api/credentials/pending")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{credentials}");
    assert_eq!(credentials["data"][0]["state"], "supplied");

    let (status, second_request) = send(
        app.clone(),
        Request::post("/api/credentials/pending")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"provider":"other-local","reason":"another provider"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{second_request}");
    let (status, cleared) = send(
        app.clone(),
        Request::post("/api/credentials/clear")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cleared}");
    assert_eq!(cleared["cleared"], 1);

    let (status, calibration) = send(
        app,
        Request::get("/api/intelligence/calibration")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{calibration}");
    assert!(repository.list_rsi_predictions(10).await.unwrap().len() == 1);
    assert!(sqlite
        .list_benchmark_results(None, 10)
        .await
        .unwrap()
        .is_empty());
    assert!(sqlite.list_credential_requests().await.unwrap().is_empty());
}
