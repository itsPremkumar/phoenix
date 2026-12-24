use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::SkillTier;
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_tools::ToolRegistry;
use serde_json::Value;
use tower::ServiceExt;

#[tokio::test]
async fn skill_routes_read_the_injected_surreal_repository() {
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
    let repositories = SurrealRepositories::open_isolated("skills-api-test")
        .await
        .unwrap();
    repositories
        .skills
        .set_skill_tier("surreal-only", SkillTier::Graduated, Some("sentinel"))
        .await
        .unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            skill_repository: Some(repositories.skills.clone()),
            ..Default::default()
        },
    );

    let response = app
        .oneshot(
            Request::get("/api/skills/tiers")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert!(body["data"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| { row["skill_name"] == "surreal-only" && row["tier"] == "graduated" }));
    assert!(sqlite.list_skill_tiers(100, 0).await.unwrap().is_empty());
}
