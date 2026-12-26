use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::{SurrealAuditRepository, SurrealCoreStore, SurrealEngine};
use phoenix_tools::ToolRegistry;
use serde_json::Value;
use tower::ServiceExt;

#[tokio::test]
async fn audit_routes_read_cursor_and_event_from_injected_surreal_repository() {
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
    let core = SurrealCoreStore::new(engine.clone());
    // The API reads the audit trail of the request principal's owner, which is
    // the local installation scope in an unauthenticated test.
    let owner = phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE;
    core.append_audit("audit-one", owner, "succeeded", "run.finished", None)
        .await
        .unwrap();
    core.append_audit("audit-two", owner, "failed", "tool.failed", None)
        .await
        .unwrap();

    let app = phoenix_api::router_with_extras(
        sqlite,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            audit_repository: Some(std::sync::Arc::new(SurrealAuditRepository::new(core))),
            ..Default::default()
        },
    );

    let first = app
        .clone()
        .oneshot(
            Request::get("/api/audit?limit=1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    let first: Value =
        serde_json::from_slice(&to_bytes(first.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(first["cursor"], 1);
    assert_eq!(first["latest"], 2);
    assert_eq!(first["data"][0]["id"], "audit-one");

    let after = app
        .clone()
        .oneshot(
            Request::get("/api/audit?after=1&kind=agent_run")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(after.status(), StatusCode::OK);
    let after: Value =
        serde_json::from_slice(&to_bytes(after.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(after["cursor"], 2);
    assert_eq!(
        after["data"][0]["actor_id"],
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE
    );

    let show = app
        .oneshot(
            Request::get("/api/audit/audit-two")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(show.status(), StatusCode::OK);
    let show: Value =
        serde_json::from_slice(&to_bytes(show.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(show["seq"], 2);
    assert_eq!(show["action"], "tool.failed");
}
