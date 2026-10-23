use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage::{RunRepository, Store};
use phoenix_storage_surrealdb::{
    RunRecord, SurrealConversationRepository, SurrealCoreStore, SurrealEngine, SurrealMemoryStore,
    SurrealRunRepository,
};
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tempfile::tempdir;
use tower::ServiceExt;

async fn request(app: axum::Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn frontend_thread_routes_use_injected_surreal_repository() {
    let directory = tempdir().unwrap();
    let sqlite = Store::new(&directory.path().join("legacy-core.db")).unwrap();
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let engine = SurrealEngine::open_in_memory().await.unwrap();
    let core = SurrealCoreStore::new(engine.clone());
    let conversations = SurrealConversationRepository::new(core.clone(), "seed");
    let memory = SurrealMemoryStore::new(engine);
    let run_id = phoenix_core::RunId::new();
    let runs = SurrealRunRepository::new(core.clone(), "local-user");
    let now = surrealdb::types::Datetime::now();
    core.start_run(&RunRecord {
        id: surrealdb::types::RecordId::new("run", "failed-run"),
        record_id: "failed-run".into(),
        owner_id: "local-user".into(),
        thread_id: None,
        goal_id: None,
        parent_run_id: None,
        agent_id: None,
        state: "failed".into(),
        input: None,
        output: None,
        error: Some("provider unavailable".into()),
        failure_class: Some("provider".into()),
        model: None,
        created_at: now.clone(),
        updated_at: None,
        started_at: now.clone(),
        ended_at: Some(now.clone()),
        finished_at: Some(now),
        steps: 0,
        tokens_in: 0,
        tokens_out: 0,
        cost_micros: 0,
        cancel_requested: false,
        checkpoint: None,
    })
    .await
    .unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            memory_repository: Some(std::sync::Arc::new(memory)),
            conversation_repository: Some(std::sync::Arc::new(conversations)),
            run_repository: Some(std::sync::Arc::new(runs.clone())),
            ..Default::default()
        },
    );

    let (status, memory) = request(
        app.clone(),
        Request::post("/api/memory/records")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "content":"Phoenix uses SurrealDB native graph and vector indexes",
                    "type":"note",
                    "scope":"workspace",
                    "source":"surrealdb-api-test"
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{memory}");
    let memory_id = memory["data"]["id"].as_str().unwrap();
    assert!(sqlite.get_memory(memory_id).await.unwrap().is_none());

    let (status, failures) = request(
        app.clone(),
        Request::get("/api/memory/failures")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{failures}");
    assert_eq!(failures["data"][0], json!({"kind":"provider","count":1}));

    let (status, related_memory) = request(
        app.clone(),
        Request::post("/api/memory/records")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "content":"The application exposes a memory knowledge graph",
                    "type":"note",
                    "scope":"workspace"
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{related_memory}");
    let related_memory_id = related_memory["data"]["id"].as_str().unwrap();
    let (status, relation) = request(
        app.clone(),
        Request::post("/api/memory/relations")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "from_id":memory_id,
                    "to_id":related_memory_id,
                    "relation":"derived_from"
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{relation}");
    let (status, links) = request(
        app.clone(),
        Request::get(format!("/api/memory/relations/{memory_id}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{links}");
    assert!(links["data"]
        .as_array()
        .unwrap()
        .iter()
        .any(|link| { link["to_id"] == related_memory_id && link["relation"] == "derived_from" }));

    let (status, recalled) = request(
        app.clone(),
        Request::post("/api/memory/recall")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "query":"SurrealDB native graph and vector indexes",
                    "scope":"workspace",
                    "limit":5
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{recalled}");
    assert!(recalled["data"]
        .as_array()
        .unwrap()
        .iter()
        .any(|hit| hit["id"] == memory_id));

    let (status, frontend_memory) = request(
        app.clone(),
        Request::post("/api/memory")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "kind":"semantic",
                    "content":"Phoenix legacy frontend memory route reaches SurrealDB",
                    "summary":"legacy frontend route",
                    "tags":["frontend", "surrealdb"]
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{frontend_memory}");
    let frontend_memory_id = frontend_memory["data"]["id"].as_str().unwrap();
    assert!(sqlite
        .get_memory(frontend_memory_id)
        .await
        .unwrap()
        .is_none());
    let (status, frontend_search) = request(
        app.clone(),
        Request::get("/api/memory?q=legacy%20frontend%20SurrealDB")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{frontend_search}");
    assert!(frontend_search["data"]
        .as_array()
        .unwrap()
        .iter()
        .any(|hit| hit["item"]["id"] == frontend_memory_id));
    let (status, _) = request(
        app.clone(),
        Request::delete(format!("/api/memory/{frontend_memory_id}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, created) = request(
        app.clone(),
        Request::post("/api/threads")
            .header("content-type", "application/json")
            .body(Body::from(json!({"title":"Surreal UI thread"}).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let id = created["id"].as_str().unwrap();
    assert!(sqlite
        .get_thread(id.parse().unwrap())
        .await
        .unwrap()
        .is_none());

    let (status, listed) = request(
        app.clone(),
        Request::get("/api/threads").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed["data"][0]["id"], id);

    let (status, transcript) = request(
        app.clone(),
        Request::get(format!("/api/threads/{id}/messages"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(transcript["data"].as_array().unwrap().len(), 0);

    runs.create_run_with_parent(run_id, id.parse().unwrap(), "test run", None)
        .await
        .unwrap();
    for next in [
        phoenix_core::RunState::Planning,
        phoenix_core::RunState::Ready,
        phoenix_core::RunState::Running,
        phoenix_core::RunState::Completed,
    ] {
        runs.transition_state(run_id, next, None).await.unwrap();
    }
    runs.append_event(&phoenix_storage::EventRow {
        id: phoenix_core::EventId::new().to_string(),
        run_id: run_id.to_string(),
        seq: -1,
        kind: "run.note".into(),
        severity: "info".into(),
        message: "repository append".into(),
        payload: "{}".into(),
        created_at: chrono::Utc::now().to_rfc3339(),
    })
    .await
    .unwrap();

    let run_path = format!("/api/runs/{run_id}");
    let (status, run) = request(
        app.clone(),
        Request::get(run_path).body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(run["state"], "completed");
    assert!(sqlite.get_run(run_id).await.unwrap().is_none());

    let (status, events) = request(
        app.clone(),
        Request::get(format!("/api/runs/{run_id}/events"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(events["data"].as_array().unwrap().len(), 5);
    assert_eq!(events["data"][0]["kind"], "run.state_changed");
    assert_eq!(events["data"][4]["kind"], "run.note");
    assert_eq!(events["data"][4]["message"], "repository append");

    let response = app
        .clone()
        .oneshot(
            Request::get(format!("/api/runs/{run_id}/events/stream"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let body = String::from_utf8(body.to_vec()).unwrap();
    assert!(body.contains("\"to\":\"completed\""));

    let response = app
        .oneshot(
            Request::get(format!("/api/runs/{run_id}/events/stream"))
                .header("last-event-id", "99")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}
