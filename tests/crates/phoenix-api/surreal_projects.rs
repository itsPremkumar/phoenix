use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tower::ServiceExt;

#[tokio::test]
async fn project_crud_routes_use_the_injected_surreal_repository() {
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
    let repositories = SurrealRepositories::open_isolated("local-user")
        .await
        .unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            project_repository: Some(repositories.projects.clone()),
            ..Default::default()
        },
    );

    let created = app
        .clone()
        .oneshot(
            Request::post("/api/projects")
                .header("content-type", "application/json")
                .body(Body::from(json!({"name":"Surreal project"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let project: Value =
        serde_json::from_slice(&to_bytes(created.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    let id = project["id"].as_str().unwrap();
    assert!(sqlite.get_project(id).await.unwrap().is_none());

    let loaded = app
        .clone()
        .oneshot(
            Request::get(format!("/api/projects/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(loaded.status(), StatusCode::OK);
    let loaded: Value =
        serde_json::from_slice(&to_bytes(loaded.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(loaded["name"], "Surreal project");

    let updated = app
        .clone()
        .oneshot(
            Request::patch(format!("/api/projects/{id}"))
                .header("content-type", "application/json")
                .body(Body::from(json!({"name":"Updated project"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(updated.status(), StatusCode::OK);

    let archived = app
        .oneshot(
            Request::post(format!("/api/projects/{id}/archive"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(archived.status(), StatusCode::OK);
}
