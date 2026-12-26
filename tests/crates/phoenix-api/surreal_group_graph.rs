use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::GroupGraphRepository;
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_tools::ToolRegistry;
use serde_json::Value;
use tower::ServiceExt;

#[tokio::test]
async fn nested_group_routes_use_the_injected_surreal_graph_repository() {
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
    // The API handlers resolve the request principal's owner; the injected
    // repository must be bound to that same local owner.
    let repositories =
        SurrealRepositories::open_isolated(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
            .await
            .unwrap();
    // The routes resolve groups for the request principal's owner, so the
    // raw fixture groups must carry the same owner.
    let owner = phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE;
    repositories.engine.execute(&format!("CREATE phoenix_group:grp_child SET record_id = 'grp_child', owner_id = '{owner}', name = 'child', state = 'active', policy = '{{}}', created_at = '2026-01-01T00:00:00Z'; CREATE phoenix_group:grp_parent SET record_id = 'grp_parent', owner_id = '{owner}', name = 'parent', state = 'active', policy = '{{}}', created_at = '2026-01-01T00:00:00Z';")).await.unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            group_graph_repository: Some(repositories.group_graph.clone()),
            ..Default::default()
        },
    );

    for (id, target_group_id) in [
        ("surreal-link-a", "grp_parent"),
        ("surreal-link-b", "edit-room"),
    ] {
        repositories
            .group_graph
            .insert_group_link(&phoenix_storage_surrealdb::GroupLinkRow {
                id: id.into(),
                group_id: "grp_child".into(),
                target_group_id: target_group_id.into(),
                kind: "peer".into(),
                position: 0,
                created_at: "2026-01-01T00:00:00Z".into(),
            })
            .await
            .unwrap();
    }
    let reordered_links = repositories
        .group_graph
        .reorder_group_links(
            "grp_child",
            &["surreal-link-b".into(), "surreal-link-a".into()],
        )
        .await
        .unwrap();
    assert_eq!(reordered_links[0].id, "surreal-link-b");
    assert_eq!(reordered_links[0].position, 0);
    assert_eq!(reordered_links[1].id, "surreal-link-a");
    assert_eq!(reordered_links[1].position, 1);

    let response = app
        .clone()
        .oneshot(
            Request::post("/api/groups")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"name":"edit-room"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    let group_id = body["id"].as_str().unwrap().to_owned();
    let response = app
        .clone()
        .oneshot(
            Request::post("/api/groups/edit-room/messages")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"content":"before edit"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    let message_id = body["message"]["id"].as_str().unwrap();
    let response = app
        .clone()
        .oneshot(
            Request::patch(format!("/api/groups/edit-room/messages/{message_id}"))
                .header("content-type", "application/json")
                .body(Body::from(r#"{"content":"after edit"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["message"]["content"], "after edit");
    assert!(sqlite
        .list_group_messages(&group_id, 10)
        .await
        .unwrap()
        .is_empty());

    let response = app
        .clone()
        .oneshot(
            Request::post("/api/groups/child/parents")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"parent_id":"grp_parent","kind":"visibility"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .oneshot(
            Request::get("/api/groups/child/parents")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(body["data"]["parents"][0]["parent_id"], "grp_parent");
    assert!(sqlite
        .list_group_parents("grp_child")
        .await
        .unwrap()
        .is_empty());
    let _: &dyn GroupGraphRepository = repositories.group_graph.as_ref();
}
