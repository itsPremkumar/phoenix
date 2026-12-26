use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_tools::ToolRegistry;
use serde_json::Value;
use tower::ServiceExt;

#[tokio::test]
async fn evolution_routes_scope_surreal_records_and_keep_sqlite_empty() {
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
    let repositories = SurrealRepositories::open_isolated("evolution-api-test")
        .await
        .unwrap();
    repositories
        .evolution
        .scoped_to("another-owner")
        .create_evolution_experiment("surreal-exp", "prompt", "system", "{}", None, None)
        .await
        .unwrap();
    repositories
        .evolution
        .scoped_to("another-owner")
        .insert_evolution_candidate(phoenix_storage_surrealdb::EvolutionCandidateSpec {
            id: "private-candidate",
            experiment_id: "surreal-exp",
            iteration: 1,
            target_kind: "prompt",
            target_name: "system",
            body: "private candidate text",
            parent_id: None,
            state: "proposed",
            score_json: None,
            composite: None,
            constraints_json: "[]",
            rejection_reason: None,
            rationale: None,
        })
        .await
        .unwrap();
    repositories
        .evolution
        .scoped_to("local-user")
        .create_evolution_experiment("local-exp", "prompt", "system", "{}", None, None)
        .await
        .unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            evolution_repository: Some(repositories.evolution.clone()),
            ..Default::default()
        },
    );

    let response = app
        .clone()
        .oneshot(
            Request::get("/api/evolution/surreal-exp")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = app
        .clone()
        .oneshot(
            Request::get("/api/evolution/surreal-exp/candidates")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert!(body["data"].as_array().unwrap().is_empty());

    let response = app
        .clone()
        .oneshot(
            Request::get("/api/evolution/surreal-exp/report")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = app
        .clone()
        .oneshot(
            Request::get("/api/evolution/local-exp")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(body["id"], "local-exp");

    let response = app
        .oneshot(Request::get("/api/evolution").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
    assert_eq!(body["data"][0]["id"], "local-exp");
    assert!(sqlite
        .get_evolution_experiment("surreal-exp")
        .await
        .unwrap()
        .is_none());
    assert!(sqlite
        .get_evolution_experiment("local-exp")
        .await
        .unwrap()
        .is_none());
}
