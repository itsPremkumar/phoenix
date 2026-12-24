//! End-to-end coverage for the typed memory API backed by SurrealDB.

use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::{MemoryRecordFilter, MemoryRepository};
use phoenix_storage_surrealdb::{SurrealEngine, SurrealMemoryStore};
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tower::ServiceExt;

async fn send(app: axum::Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

fn post(path: &str, body: Value) -> Request<Body> {
    Request::post(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

#[tokio::test]
async fn typed_memory_api_uses_surreal_for_records_recall_and_graph_relations() {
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
    let memory = SurrealMemoryStore::new(engine.clone()).scoped_to("local-user");
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            memory_repository: Some(memory.clone()),
            ..Default::default()
        },
    );

    let (status, first) = send(
        app.clone(),
        post(
            "/api/memory/records",
            json!({
                "content":"Phoenix stores agent memories in SurrealDB",
                "type":"episodic",
                "scope":"workspace"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let first_id = first["data"]["id"].as_str().unwrap().to_string();

    let (status, second) = send(
        app.clone(),
        post(
            "/api/memory/records",
            json!({
                "content":"SurrealDB stores Phoenix agent memory graph edges",
                "type":"episodic",
                "scope":"workspace"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{second}");
    let second_id = second["data"]["id"].as_str().unwrap().to_string();

    let (status, listed) = send(
        app.clone(),
        Request::get("/api/memory/records?scope=workspace&limit=10")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    let records = listed["data"].as_array().unwrap();
    assert_eq!(records.len(), 2);
    assert!(records.iter().any(|record| record["id"] == first_id));
    assert!(records.iter().any(|record| record["id"] == second_id));

    let (status, recall) = send(
        app.clone(),
        post(
            "/api/memory/recall",
            json!({"query":"SurrealDB agent memories", "scope":"workspace", "limit":5}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{recall}");
    assert!(recall["data"]
        .as_array()
        .unwrap()
        .iter()
        .any(|record| { record["id"] == first_id || record["id"] == second_id }));

    let (status, linked) = send(
        app.clone(),
        post(
            "/api/memory/relations",
            json!({"from_id":first_id, "to_id":second_id, "relation":"derived_from"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{linked}");

    let (status, relations) = send(
        app,
        Request::get(format!("/api/memory/relations/{first_id}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{relations}");
    assert_eq!(relations["data"][0]["to_id"], second_id);
    assert_eq!(relations["data"][0]["relation"], "derived_from");

    assert!(sqlite.get_memory(&first_id).await.unwrap().is_none());
    assert!(sqlite.get_memory(&second_id).await.unwrap().is_none());
    let scoped_memory = memory.scoped_to("local-user");
    let persisted = scoped_memory
        .list_memory_records(
            &MemoryRecordFilter {
                scope: Some("workspace".to_string()),
                ..Default::default()
            },
            10,
        )
        .await
        .unwrap();
    assert_eq!(persisted.len(), 2);

    let other_owner_memory = memory.scoped_to("other-user");
    let other_owner_records = other_owner_memory
        .list_memory_records(
            &MemoryRecordFilter {
                scope: Some("workspace".to_string()),
                ..Default::default()
            },
            10,
        )
        .await
        .unwrap();
    assert!(other_owner_records.is_empty());
}

#[tokio::test]
async fn typed_and_cognitive_memory_writes_redact_credentials_before_surreal_persistence() {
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
    let memory = SurrealMemoryStore::new(engine).scoped_to("local-user");
    let app = phoenix_api::router_with_extras(
        sqlite,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            memory_repository: Some(memory.clone()),
            ..Default::default()
        },
    );
    let raw_secret = "api_key=abcd1234efgh5678";

    let (status, typed) = send(
        app.clone(),
        post(
            "/api/memory/records",
            json!({
                "content":format!("typed note: {raw_secret}"),
                "summary":format!("summary: {raw_secret}"),
                "type":"note",
                "scope":"workspace"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{typed}");
    assert!(!typed.to_string().contains(raw_secret));

    let (status, cognitive) = send(
        app.clone(),
        post(
            "/api/memory/cognitive/semantic",
            json!({
                "content":format!("semantic fact: {raw_secret}"),
                "subject":"credential-handling",
                "scope":"workspace"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{cognitive}");
    assert!(!cognitive.to_string().contains(raw_secret));

    let flat_rows = memory
        .list_memory_records(
            &MemoryRecordFilter {
                scope: Some("workspace".into()),
                ..MemoryRecordFilter::default()
            },
            10,
        )
        .await
        .unwrap();
    assert!(flat_rows
        .iter()
        .any(|row| row.content.contains("[REDACTED]")));
    assert!(flat_rows
        .iter()
        .all(|row| !row.content.contains(raw_secret)));

    let semantic_rows = memory.list_semantic("workspace", 10).await.unwrap();
    assert!(semantic_rows
        .iter()
        .any(|row| row.content.contains("[REDACTED]")));
    assert!(semantic_rows
        .iter()
        .all(|row| !row.content.contains(raw_secret)));
}

#[tokio::test]
async fn composed_api_does_not_fall_back_when_core_memory_plugin_is_absent() {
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
    let memory = SurrealMemoryStore::new(engine).scoped_to("local-user");
    let app = phoenix_api::router_with_extras(
        sqlite,
        config,
        models,
        tools,
        vec![phoenix_plugins::PluginStatus {
            id: "phoenix.bots.directory".into(),
            version: "test".into(),
            category: None,
            dependencies: Vec::new(),
            capabilities: Vec::new(),
            requested_permissions: Vec::new(),
            granted_permissions: Vec::new(),
            state: phoenix_plugins::PluginState::Active,
            failure_reason: None,
        }],
        phoenix_api::Extras {
            // Providing a repository must not reactivate memory once a composed host omitted
            // the core memory plugin.
            memory_repository: Some(memory),
            ..Default::default()
        },
    );

    let (status, body) = send(
        app.clone(),
        post("/api/memory/records", json!({"content":"x"})),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    let (status, body) = send(
        app.clone(),
        Request::get("/api/memory").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    for path in [
        "/api/world",
        "/api/experience",
        "/api/projects/unknown/memory",
    ] {
        let (status, body) =
            send(app.clone(), Request::get(path).body(Body::empty()).unwrap()).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{path}: {body}");
    }
    let (status, body) = send(
        app,
        Request::get("/api/presets").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["data"],
        json!([]),
        "a composed host must list active presets only"
    );
}
