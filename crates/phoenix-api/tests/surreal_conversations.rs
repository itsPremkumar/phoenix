use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage::{
    BeliefRow, ConversationRepository, MemoryRepository, MessageRow, RunRepository, Store,
    ToolLedgerRepository, UsageRecord, UsageRepository,
};
use phoenix_storage_surrealdb::{
    RunRecord, SurrealConversationRepository, SurrealCoreStore, SurrealEngine,
    SurrealGoalContractRepository, SurrealMemoryStore, SurrealNotificationRepository,
    SurrealRunRepository, SurrealTaskRepository, SurrealToolLedgerRepository,
    SurrealUsageRepository,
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
    let memory = SurrealMemoryStore::new(engine.clone());
    let run_id = phoenix_core::RunId::new();
    let runs = SurrealRunRepository::new(core.clone(), "local-user");
    let notifications = SurrealNotificationRepository::new(core.clone(), "local-user");
    let usage = SurrealUsageRepository::new(core.clone(), "local-user");
    let usage_run_id = phoenix_core::RunId::new();
    core.start_run(&RunRecord {
        id: surrealdb::types::RecordId::new("run", usage_run_id.to_string()),
        record_id: usage_run_id.to_string(),
        owner_id: "local-user".into(),
        thread_id: None,
        goal_id: None,
        parent_run_id: None,
        agent_id: None,
        state: "completed".into(),
        input: None,
        output: None,
        error: None,
        failure_class: None,
        model: Some("test-model".into()),
        created_at: surrealdb::types::Datetime::now(),
        updated_at: None,
        started_at: surrealdb::types::Datetime::now(),
        ended_at: None,
        finished_at: Some(surrealdb::types::Datetime::now()),
        steps: 0,
        tokens_in: 0,
        tokens_out: 0,
        cost_micros: 0,
        cancel_requested: false,
        checkpoint: None,
    })
    .await
    .unwrap();
    usage
        .apply_provider_usage(
            &UsageRecord {
                id: "surreal-usage-api-1".into(),
                ts: chrono::Utc::now().to_rfc3339(),
                provider: "local".into(),
                model: "test-model".into(),
                run_id: Some(usage_run_id.to_string()),
                input_tokens: 31,
                output_tokens: 9,
                cached: None,
                reasoning: None,
                cost_micros: 0,
                latency_ms: 2,
                ok: true,
                error_kind: None,
            },
            1,
        )
        .await
        .unwrap();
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
            health_repository: Some(std::sync::Arc::new(engine)),
            conversation_repository: Some(std::sync::Arc::new(conversations.clone())),
            cross_session_repository: None,
            run_repository: Some(std::sync::Arc::new(runs.clone())),
            usage_repository: Some(std::sync::Arc::new(usage)),
            notification_repository: Some(std::sync::Arc::new(notifications)),
            task_repository: None,
            ..Default::default()
        },
    );

    let (status, health_response) = request(
        app.clone(),
        Request::get("/api/health").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{health_response}");
    assert_eq!(health_response["status"], "ok");

    let (status, ready_response) = request(
        app.clone(),
        Request::get("/api/ready").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{ready_response}");
    assert_eq!(ready_response["status"], "ready");

    let (status, runtime) = request(
        app.clone(),
        Request::get("/api/ops/runtime")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{runtime}");
    assert_eq!(runtime["active_runs"], 2);
    assert_eq!(sqlite.list_runs(10).await.unwrap().len(), 0);

    let (status, notification) = request(
        app.clone(),
        Request::post("/api/notifications")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"title":"Surreal notification"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{notification}");
    let notification_id = notification["id"].as_str().unwrap();
    assert_eq!(sqlite.list_notifications(None, 10).await.unwrap().len(), 0);

    let (status, unread) = request(
        app.clone(),
        Request::get("/api/notifications/unread-count")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{unread}");
    assert_eq!(unread["unread_count"], 1);

    let (status, marked_read) = request(
        app.clone(),
        Request::post(format!("/api/notifications/{notification_id}/read"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{marked_read}");
    assert_eq!(marked_read["read"], true);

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

    let (status, usage_response) = request(
        app.clone(),
        Request::get(format!("/api/usage?run_id={usage_run_id}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{usage_response}");
    assert_eq!(usage_response["totals"]["input_tokens"], 31);
    assert_eq!(usage_response["data"][0]["output_tokens"], 9);

    let (status, console_usage) = request(
        app.clone(),
        Request::get("/api/console/usage")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{console_usage}");
    assert_eq!(console_usage["tokens_in"], 31);
    assert_eq!(console_usage["tokens_out"], 9);

    let (status, evals_response) = request(
        app.clone(),
        Request::get("/api/diagnostics/evals")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{evals_response}");
    assert_eq!(evals_response["usage"]["input"], 31);
    assert_eq!(evals_response["usage"]["output"], 9);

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
    let (status, deleted_memory) = request(
        app.clone(),
        Request::delete(format!("/api/memory/{frontend_memory_id}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{deleted_memory}");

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

    conversations
        .scoped_to("local-user")
        .create_thread(
            phoenix_core::ThreadId::new(),
            Some("second Surreal UI thread"),
            None,
        )
        .await
        .unwrap();

    let (status, first_thread_page) = request(
        app.clone(),
        Request::post("/api/threads/search")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"q": "", "limit": 1, "offset": 0}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first_thread_page}");
    assert_eq!(first_thread_page["data"].as_array().unwrap().len(), 1);
    assert_eq!(first_thread_page["has_more"], true);
    let (status, second_thread_page) = request(
        app.clone(),
        Request::post("/api/threads/search")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"q": "", "limit": 1, "offset": 1}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second_thread_page}");
    assert_eq!(second_thread_page["data"].as_array().unwrap().len(), 1);
    assert_eq!(second_thread_page["has_more"], false);

    let (status, listed) = request(
        app.clone(),
        Request::get("/api/threads").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(listed["data"]
        .as_array()
        .unwrap()
        .iter()
        .any(|thread| thread["id"] == id));

    let (status, detail) = request(
        app.clone(),
        Request::get(format!("/api/threads/{id}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["id"], id);

    let (status, searched_threads) = request(
        app.clone(),
        Request::post("/api/threads/search")
            .header("content-type", "application/json")
            .body(Body::from(json!({"q":"Surreal UI"}).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{searched_threads}");
    assert!(searched_threads["data"]
        .as_array()
        .unwrap()
        .iter()
        .any(|thread| thread["id"] == id));

    let (status, patched) = request(
        app.clone(),
        Request::patch(format!("/api/threads/{id}"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"title":"Renamed Surreal thread"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert_eq!(patched["updated"], true);
    let updated_thread = conversations
        .scoped_to("local-user")
        .get_thread(id.parse().unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        updated_thread.title.as_deref(),
        Some("Renamed Surreal thread")
    );

    let (status, moved) = request(
        app.clone(),
        Request::post(format!("/api/threads/{id}/move"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"workspace":"surreal-workspace"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{moved}");
    assert_eq!(moved["moved"], true);
    let moved_thread = conversations
        .scoped_to("local-user")
        .get_thread(id.parse().unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(moved_thread.workspace.as_deref(), Some("surreal-workspace"));
    assert!(sqlite
        .get_thread(id.parse().unwrap())
        .await
        .unwrap()
        .is_none());

    let (status, thread_state) = request(
        app.clone(),
        Request::post(format!("/api/threads/{id}/state"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"key":"agent_context","value":{"mode":"surreal"}}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{thread_state}");
    let (status, thread_state) = request(
        app.clone(),
        Request::get(format!("/api/threads/{id}/state"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{thread_state}");
    assert_eq!(thread_state["data"][0]["key"], "agent_context");
    assert!(sqlite
        .list_thread_state(&id.to_string())
        .await
        .unwrap()
        .is_empty());

    let (status, goal) = request(
        app.clone(),
        Request::put(format!("/api/threads/{id}/goal"))
            .header("content-type", "application/json")
            .body(Body::from(json!({"goal":"ship alpha"}).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{goal}");
    let (status, goal) = request(
        app.clone(),
        Request::get(format!("/api/threads/{id}/goal"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{goal}");
    assert_eq!(goal["goal"]["goal"], "ship alpha");

    let (status, first_history) = request(
        app.clone(),
        Request::post(format!("/api/threads/{id}/history"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"kind":"checkpoint","payload":{"step":1}}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{first_history}");
    assert_eq!(first_history["seq"], 1);
    let (status, history) = request(
        app.clone(),
        Request::get(format!("/api/threads/{id}/history"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{history}");
    assert_eq!(history["data"].as_array().unwrap().len(), 1);
    assert!(sqlite
        .list_thread_history(&id.to_string(), 10)
        .await
        .unwrap()
        .is_empty());

    let foreign_thread = phoenix_core::ThreadId::new();
    conversations
        .scoped_to("foreign-owner")
        .create_thread(foreign_thread, Some("foreign"), None)
        .await
        .unwrap();
    conversations
        .scoped_to("foreign-owner")
        .insert_message(&MessageRow {
            id: phoenix_core::EventId::new().to_string(),
            thread_id: foreign_thread.to_string(),
            role: "user".into(),
            parts: "private foreign transcript marker".into(),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            run_id: None,
        })
        .await
        .unwrap();

    let (status, foreign_detail) = request(
        app.clone(),
        Request::get(format!("/api/threads/{foreign_thread}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{foreign_detail}");
    let (status, foreign_patch) = request(
        app.clone(),
        Request::patch(format!("/api/threads/{foreign_thread}"))
            .header("content-type", "application/json")
            .body(Body::from(json!({"title":"stolen"}).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{foreign_patch}");
    let (status, foreign_delete) = request(
        app.clone(),
        Request::delete(format!("/api/threads/{foreign_thread}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{foreign_delete}");
    let (status, foreign_search) = request(
        app.clone(),
        Request::post("/api/threads/search")
            .header("content-type", "application/json")
            .body(Body::from(json!({"q":"foreign"}).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{foreign_search}");
    assert!(foreign_search["data"].as_array().unwrap().is_empty());
    let (status, foreign_content_search) = request(
        app.clone(),
        Request::post("/api/threads/search/content")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"q":"private foreign transcript marker"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{foreign_content_search}");
    assert!(foreign_content_search["data"]
        .as_array()
        .unwrap()
        .is_empty());
    let foreign_still_exists = conversations
        .scoped_to("foreign-owner")
        .get_thread(foreign_thread)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(foreign_still_exists.title.as_deref(), Some("foreign"));

    let (status, visible_threads) = request(
        app.clone(),
        Request::get("/api/threads").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{visible_threads}");
    assert!(visible_threads["data"]
        .as_array()
        .unwrap()
        .iter()
        .all(|thread| thread["id"] != foreign_thread.to_string()));

    for request in [
        Request::get(format!("/api/threads/{foreign_thread}/state"))
            .body(Body::empty())
            .unwrap(),
        Request::get(format!("/api/threads/{foreign_thread}/history"))
            .body(Body::empty())
            .unwrap(),
        Request::get(format!("/api/threads/{foreign_thread}/goal"))
            .body(Body::empty())
            .unwrap(),
        Request::get(format!(
            "/api/threads/{foreign_thread}/messages/page?limit=10&offset=0"
        ))
        .body(Body::empty())
        .unwrap(),
        Request::post(format!("/api/threads/{foreign_thread}/compact"))
            .body(Body::empty())
            .unwrap(),
        Request::post(format!("/api/threads/{foreign_thread}/undo"))
            .body(Body::empty())
            .unwrap(),
    ] {
        let (status, body) = request(app.clone(), request).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }

    let (status, foreign_state) = request(
        app.clone(),
        Request::post(format!("/api/threads/{foreign_thread}/state"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"key":"private","value":"blocked"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{foreign_state}");
    let (status, foreign_history) = request(
        app.clone(),
        Request::post(format!("/api/threads/{foreign_thread}/history"))
            .header("content-type", "application/json")
            .body(Body::from(json!({"kind":"private"}).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{foreign_history}");
    let (status, foreign_goal) = request(
        app.clone(),
        Request::put(format!("/api/threads/{foreign_thread}/goal"))
            .header("content-type", "application/json")
            .body(Body::from(json!({"goal":"blocked"}).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{foreign_goal}");
    let (status, cleared_foreign_goal) = request(
        app.clone(),
        Request::delete(format!("/api/threads/{foreign_thread}/goal"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{cleared_foreign_goal}");
    assert!(conversations
        .scoped_to("foreign-owner")
        .list_thread_state(foreign_thread)
        .await
        .unwrap()
        .is_empty());
    assert!(conversations
        .scoped_to("foreign-owner")
        .list_thread_history(foreign_thread, 20)
        .await
        .unwrap()
        .is_empty());
    assert!(sqlite
        .list_thread_state(&foreign_thread.to_string())
        .await
        .unwrap()
        .is_empty());
    assert!(sqlite
        .list_thread_history(&foreign_thread.to_string(), 20)
        .await
        .unwrap()
        .is_empty());

    let (status, foreign_branch) = request(
        app.clone(),
        Request::post(format!("/api/threads/{foreign_thread}/branches"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"name":"must-not-cross-owner"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{foreign_branch}");

    let (status, branch) = request(
        app.clone(),
        Request::post(format!("/api/threads/{id}/branches"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"name":"surreal-checkpoint","state":{"message_count":1}}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{branch}");
    assert_eq!(branch["name"], "surreal-checkpoint");
    assert!(sqlite
        .list_thread_branches(&id.to_string())
        .await
        .unwrap()
        .is_empty());

    conversations
        .scoped_to("local-user")
        .insert_message(&MessageRow {
            id: phoenix_core::EventId::new().to_string(),
            thread_id: id.to_string(),
            role: "user".into(),
            parts: "surreal searchable transcript marker".into(),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            run_id: None,
        })
        .await
        .unwrap();
    let (status, searched_content) = request(
        app.clone(),
        Request::post("/api/threads/search/content")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"q":"searchable transcript marker"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{searched_content}");
    assert!(searched_content["data"]
        .as_array()
        .unwrap()
        .iter()
        .any(|result| result["thread_id"] == id));

    let (status, paged_transcript) = request(
        app.clone(),
        Request::get(format!("/api/threads/{id}/messages/page?limit=10&offset=0"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{paged_transcript}");
    assert_eq!(paged_transcript["total"], 1);
    assert_eq!(paged_transcript["data"].as_array().unwrap().len(), 1);

    let (status, compacted) = request(
        app.clone(),
        Request::post(format!("/api/threads/{id}/compact"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{compacted}");
    assert_eq!(compacted["compacted"], 1);
    let (status, undone) = request(
        app.clone(),
        Request::post(format!("/api/threads/{id}/undo"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{undone}");
    assert!(undone["undone"].as_str().unwrap().starts_with("thist_"));

    let (status, transcript) = request(
        app.clone(),
        Request::get(format!("/api/threads/{id}/messages"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(transcript["data"].as_array().unwrap().len(), 1);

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
        .clone()
        .oneshot(
            Request::get(format!("/api/runs/{run_id}/events/stream"))
                .header("last-event-id", "99")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = app
        .oneshot(
            Request::delete(format!("/api/threads/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(conversations
        .scoped_to("local-user")
        .get_thread(id.parse().unwrap())
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn thread_attachments_feedback_and_agent_inbox_use_surreal_repository() {
    let directory = tempdir().unwrap();
    let sqlite = Store::new(&directory.path().join("legacy-thread-extras.db")).unwrap();
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let engine = SurrealEngine::open_in_memory().await.unwrap();
    let conversations =
        SurrealConversationRepository::new(SurrealCoreStore::new(engine), "local-user");
    let thread_id = phoenix_core::ThreadId::new();
    conversations
        .create_thread(thread_id, Some("surreal extras"), None)
        .await
        .unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            conversation_repository: Some(std::sync::Arc::new(conversations)),
            ..Default::default()
        },
    );

    let (status, artifact) = request(
        app.clone(),
        Request::put(format!("/api/threads/{thread_id}/artifacts/report.md"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"content":"hello","kind":"markdown"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{artifact}");
    let (status, fetched) = request(
        app.clone(),
        Request::get(format!("/api/threads/{thread_id}/artifacts/report.md"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{fetched}");
    assert_eq!(fetched["path"], "report.md");
    assert!(sqlite
        .list_thread_artifacts(&thread_id.to_string(), None)
        .await
        .unwrap()
        .is_empty());

    let (status, feedback) = request(
        app.clone(),
        Request::post(format!(
            "/api/threads/{thread_id}/runs/external-run/feedback"
        ))
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"category":"useful","rating":1}).to_string(),
        ))
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{feedback}");
    let feedback_id = feedback["id"].as_str().unwrap();
    let (status, feedback_rows) = request(
        app.clone(),
        Request::get(format!(
            "/api/threads/{thread_id}/runs/external-run/feedback"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{feedback_rows}");
    assert_eq!(feedback_rows["data"].as_array().unwrap().len(), 1);
    let (status, _) = request(
        app.clone(),
        Request::delete(format!(
            "/api/threads/{thread_id}/runs/external-run/feedback/{feedback_id}"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(sqlite
        .list_thread_feedback(&thread_id.to_string(), None)
        .await
        .unwrap()
        .is_empty());

    let (status, message) = request(
        app.clone(),
        Request::post(format!("/api/threads/{thread_id}/agent-messages/messages"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"from_agent":"planner","to_agent":"builder","content":"build report"})
                    .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{message}");
    let (status, inbox) = request(
        app.clone(),
        Request::get(format!(
            "/api/threads/{thread_id}/agent-messages/inbox?agent=builder"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{inbox}");
    assert_eq!(inbox["unread"], 1);
    assert!(sqlite
        .list_thread_agent_messages(&thread_id.to_string(), None)
        .await
        .unwrap()
        .is_empty());

    let (status, registered) = request(
        app.clone(),
        Request::post(format!("/api/threads/{thread_id}/agent-messages/register"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"agent_name":"builder","role":"worker"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{registered}");
    let (status, roster) = request(
        app.clone(),
        Request::get(format!("/api/threads/{thread_id}/agent-messages/roster"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{roster}");
    assert_eq!(roster["data"][0]["agent_name"], "builder");
    let (status, roster_update) = request(
        app.clone(),
        Request::put(format!(
            "/api/threads/{thread_id}/agent-messages/builder/status"
        ))
        .header("content-type", "application/json")
        .body(Body::from(json!({"status":"working"}).to_string()))
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{roster_update}");
    assert_eq!(roster_update["status"], "working");

    let (status, scheduled) = request(
        app.clone(),
        Request::post(format!("/api/threads/{thread_id}/scheduled-tasks"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"kind":"reminder","spec":{"text":"check report"}}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{scheduled}");
    let (status, scheduled_list) = request(
        app.clone(),
        Request::get(format!("/api/threads/{thread_id}/scheduled-tasks"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{scheduled_list}");
    assert_eq!(scheduled_list["data"].as_array().unwrap().len(), 1);
    assert!(sqlite
        .list_thread_scheduled_tasks(&thread_id.to_string())
        .await
        .unwrap()
        .is_empty());
    let (status, suggestions) = request(
        app.clone(),
        Request::get(format!("/api/threads/{thread_id}/suggestions"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{suggestions}");
    assert_eq!(suggestions["data"].as_array().unwrap().len(), 0);

    let (status, upload) = request(
        app.clone(),
        Request::post(format!("/api/threads/{thread_id}/uploads"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"filename":"notes.txt","content":"hello","content_type":"text/plain"})
                    .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{upload}");
    let (status, uploads) = request(
        app.clone(),
        Request::get(format!("/api/threads/{thread_id}/uploads/list"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{uploads}");
    assert_eq!(uploads["data"].as_array().unwrap().len(), 1);
    assert!(sqlite
        .list_thread_uploads(&thread_id.to_string())
        .await
        .unwrap()
        .is_empty());
    let (status, _) = request(
        app,
        Request::delete(format!("/api/threads/{thread_id}/uploads/notes.txt"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(sqlite
        .list_thread_uploads(&thread_id.to_string())
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn frontend_goal_and_task_routes_use_injected_surreal_repository() {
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
    let core = SurrealCoreStore::new(engine);
    let tasks = SurrealTaskRepository::new(core.clone(), "local-user");
    let contracts = SurrealGoalContractRepository::new(core, "local-user");
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            task_repository: Some(std::sync::Arc::new(tasks)),
            goal_contract_repository: Some(std::sync::Arc::new(contracts)),
            ..Default::default()
        },
    );
    let (status, goal) = request(
        app.clone(),
        Request::post("/api/goals")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"title":"Surreal task workflow"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{goal}");
    let goal_id = goal["id"].as_str().unwrap();
    let (status, plan) = request(
        app.clone(),
        Request::post(format!("/api/goals/{goal_id}/plan"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"summary":"two-step plan","tasks":[
                    {"key":"first","title":"First","depends_on":[]},
                    {"key":"second","title":"Second","depends_on":["first"]}
                ]})
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{plan}");
    assert_eq!(plan["tasks"].as_array().unwrap().len(), 2);
    let first_task_id = plan["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["title"] == "First")
        .and_then(|task| task["id"].as_str())
        .expect("first plan task id");
    let second_task_id = plan["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["title"] == "Second")
        .and_then(|task| task["id"].as_str())
        .expect("second plan task id");
    let (status, analysis) = request(
        app.clone(),
        Request::get(format!("/api/goals/{goal_id}/plan/analysis"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{analysis}");
    assert_eq!(analysis["workflow"]["node_count"], 2);
    assert_eq!(analysis["workflow"]["edge_count"], 1);
    assert_eq!(analysis["workflow"]["critical_path_length"], 2);
    let (status, projection) = request(
        app.clone(),
        Request::get(format!("/api/goals/{goal_id}/projection"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{projection}");
    assert_eq!(projection["projection"]["task_count"], 2);
    assert_eq!(projection["projection"]["depth"], 2);
    let (status, dependencies) = request(
        app.clone(),
        Request::get(format!(
            "/api/goals/{goal_id}/tasks/{second_task_id}/dependencies"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{dependencies}");
    assert_eq!(
        dependencies["depends_on"],
        json!([first_task_id.to_string()])
    );
    let (status, first_events) = request(
        app.clone(),
        Request::get(format!("/api/goals/{goal_id}/tasks/{first_task_id}/events"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first_events}");
    assert!(first_events["data"].as_array().unwrap().is_empty());
    let (status, created_task) = request(
        app.clone(),
        Request::post(format!("/api/goals/{goal_id}/tasks"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"title":"Add a task through the frontend API"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created_task}");
    assert_eq!(created_task["state"], "pending");
    let task_id = created_task["id"].as_str().unwrap();
    let (status, ready_task) = request(
        app.clone(),
        Request::patch(format!("/api/goals/{goal_id}/tasks/{task_id}/state"))
            .header("content-type", "application/json")
            .body(Body::from(json!({"state":"ready"}).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{ready_task}");
    assert_eq!(ready_task["state"], "ready");
    let (status, pending) = request(
        app.clone(),
        Request::get("/api/tasks?state=pending")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{pending}");
    assert_eq!(pending["data"].as_array().unwrap().len(), 1);
    assert!(!pending["data"]
        .as_array()
        .unwrap()
        .iter()
        .any(|task| task["id"] == created_task["id"]));
    let (status, listed) = request(
        app.clone(),
        Request::get(format!("/api/goals/{goal_id}/tasks"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(listed["data"].as_array().unwrap().len(), 3);
    let (status, dependency_task) = request(
        app.clone(),
        Request::post(format!("/api/goals/{goal_id}/tasks"))
            .header("content-type", "application/json")
            .body(Body::from(json!({"title":"Add dependency"}).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{dependency_task}");
    let dependency_task_id = dependency_task["id"].as_str().unwrap();
    let (status, dependency_result) = request(
        app.clone(),
        Request::put(format!(
            "/api/goals/{goal_id}/tasks/{dependency_task_id}/dependencies"
        ))
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"depends_on":[first_task_id]}).to_string(),
        ))
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{dependency_result}");
    assert_eq!(dependency_result["depends_on"][0], first_task_id);
    let (status, rejected_cycle) = request(
        app.clone(),
        Request::put(format!(
            "/api/goals/{goal_id}/tasks/{first_task_id}/dependencies"
        ))
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"depends_on":[dependency_task_id]}).to_string(),
        ))
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{rejected_cycle}");
    let (status, contract) = request(
        app.clone(),
        Request::post(format!("/api/goals/{goal_id}/contract"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"criteria":"all tasks have results"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{contract}");
    let (status, completion) = request(
        app.clone(),
        Request::patch(format!("/api/goals/{goal_id}"))
            .header("content-type", "application/json")
            .body(Body::from(json!({"state":"completed"}).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{completion}");
    assert_eq!(completion["integrity"]["complete"], false);
    let (status, unchanged_goal) = request(
        app.clone(),
        Request::get(format!("/api/goals/{goal_id}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{unchanged_goal}");
    assert_ne!(unchanged_goal["state"], "completed");
    let (status, cancelled) = request(
        app.clone(),
        Request::post(format!("/api/goals/{goal_id}/tasks/{task_id}/cancel"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cancelled}");
    assert_eq!(cancelled["status"], "cancelled");
    let (status, cancelled_events) = request(
        app.clone(),
        Request::get(format!("/api/goals/{goal_id}/tasks/{task_id}/events"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cancelled_events}");
    assert!(cancelled_events["data"]
        .as_array()
        .unwrap()
        .iter()
        .any(|event| event["kind"] == "task.cancelled"));
    assert_eq!(sqlite.list_goals(20).await.unwrap().len(), 0);
    assert_eq!(sqlite.list_tasks(20).await.unwrap().len(), 0);
}

#[tokio::test]
async fn experience_and_world_routes_use_owner_scoped_surreal_memory() {
    let directory = tempdir().unwrap();
    let sqlite = Store::new(&directory.path().join("legacy-memory.db")).unwrap();
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let engine = SurrealEngine::open_in_memory().await.unwrap();
    let memory = SurrealMemoryStore::new(engine);
    let local = memory.scoped_to("local-user");
    local
        .insert_belief(&BeliefRow {
            id: "held-belief".into(),
            scope: "workspace-a".into(),
            agent_id: None,
            proposition: "SurrealDB is the local memory source of truth".into(),
            subject: Some("storage".into()),
            confidence: 0.9,
            status: "held".into(),
            evidence: vec!["native-adapter".into()],
            contra_evidence: Vec::new(),
            reason: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: chrono::Utc::now().to_rfc3339(),
            revised_at: None,
        })
        .await
        .unwrap();
    memory
        .scoped_to("another-user")
        .insert_belief(&BeliefRow {
            id: "private-belief".into(),
            scope: "workspace-a".into(),
            agent_id: None,
            proposition: "This belief belongs to another owner".into(),
            subject: None,
            confidence: 0.8,
            status: "held".into(),
            evidence: Vec::new(),
            contra_evidence: Vec::new(),
            reason: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: chrono::Utc::now().to_rfc3339(),
            revised_at: None,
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
            memory_repository: Some(std::sync::Arc::new(memory.clone())),
            ..Default::default()
        },
    );

    let (status, created) = request(
        app.clone(),
        Request::post("/api/experience")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "scope":"workspace-a",
                    "situation":"a local database is needed",
                    "action":"use the embedded SurrealDB engine",
                    "outcome":"memory remains local",
                    "min_evidence":1
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    let experience_id = created["id"].as_str().unwrap();
    assert!(sqlite
        .list_experiences("workspace-a", 10)
        .await
        .unwrap()
        .is_empty());

    let (status, experiences) = request(
        app.clone(),
        Request::get("/api/experience").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{experiences}");
    assert_eq!(experiences["data"][0]["id"], experience_id);

    let (status, outcome) = request(
        app.clone(),
        Request::post(format!("/api/experience/{experience_id}/outcome"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"success":true,"evidence":"run-1"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{outcome}");

    let (status, world) =
        request(app, Request::get("/api/world").body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{world}");
    assert_eq!(world["counts"]["held"], 1);
    assert_eq!(world["beliefs"]["held"][0]["id"], "held-belief");
}

#[tokio::test]
async fn cognitive_memory_routes_use_the_injected_surreal_repository() {
    let directory = tempdir().unwrap();
    let sqlite = Store::new(&directory.path().join("legacy-cognitive.db")).unwrap();
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let memory = SurrealMemoryStore::new(SurrealEngine::open_in_memory().await.unwrap());
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            memory_repository: Some(std::sync::Arc::new(memory)),
            ..Default::default()
        },
    );

    let (status, episode) = request(
        app.clone(),
        Request::post("/api/memory/cognitive/episodic")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "content":"The embedded database survives process restart",
                    "strength":0.9,
                    "scope":"workspace"
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{episode}");
    let episode_id = episode["id"].as_str().unwrap();
    assert!(sqlite
        .list_episodic("workspace", 10)
        .await
        .unwrap()
        .is_empty());

    let (status, consolidated) = request(
        app.clone(),
        Request::post("/api/memory/cognitive/consolidate")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"scope":"workspace","threshold":0.8}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{consolidated}");
    assert_eq!(consolidated["moved"], 1);
    let fact_id = consolidated["facts"][0].as_str().unwrap();

    let (status, facts) = request(
        app.clone(),
        Request::get("/api/memory/cognitive/semantic?scope=workspace")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{facts}");
    assert_eq!(facts["data"][0]["id"], fact_id);
    assert!(sqlite
        .list_semantic("workspace", 10)
        .await
        .unwrap()
        .is_empty());

    let (status, deleted_episode) = request(
        app.clone(),
        Request::delete(format!("/api/memory/cognitive/episodic/{episode_id}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{deleted_episode}");
    let (status, deleted_fact) = request(
        app.clone(),
        Request::delete(format!("/api/memory/cognitive/semantic/{fact_id}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{deleted_fact}");

    let (status, procedure) = request(
        app.clone(),
        Request::post("/api/memory/cognitive/procedural")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"skill_id":"local-backup","title":"Back up locally","steps":["export","verify"]})
                    .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{procedure}");
    let (status, deleted_procedure) = request(
        app.clone(),
        Request::delete("/api/memory/cognitive/procedural/local-backup")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{deleted_procedure}");

    let (status, working) = request(
        app.clone(),
        Request::post("/api/memory/cognitive/working")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"task_id":"task-1","key":"next","value":"verify restore"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{working}");
    let (status, cleared) = request(
        app,
        Request::delete("/api/memory/cognitive/working?scope=workspace")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cleared}");
    assert_eq!(cleared["cleared"], 1);
}

#[tokio::test]
async fn frontend_tool_ledger_route_uses_injected_surreal_repository() {
    let directory = tempdir().unwrap();
    let sqlite = Store::new(&directory.path().join("legacy-ledger.db")).unwrap();
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let engine = SurrealEngine::open_in_memory().await.unwrap();
    let core = SurrealCoreStore::new(engine);
    let run_repository = SurrealRunRepository::new(core.clone(), "local-user");
    let ledger = SurrealToolLedgerRepository::new(core.clone(), "local-user");
    let run_id = phoenix_core::RunId::new();
    let now = surrealdb::types::Datetime::now();
    core.start_run(&RunRecord {
        id: surrealdb::types::RecordId::new("run", run_id.to_string()),
        record_id: run_id.to_string(),
        owner_id: "local-user".into(),
        thread_id: None,
        goal_id: None,
        parent_run_id: None,
        agent_id: None,
        state: "running".into(),
        input: Some("call a tool".into()),
        output: None,
        error: None,
        failure_class: None,
        model: None,
        created_at: now.clone(),
        updated_at: None,
        started_at: now,
        ended_at: None,
        finished_at: None,
        steps: 0,
        tokens_in: 0,
        tokens_out: 0,
        cost_micros: 0,
        cancel_requested: false,
        checkpoint: None,
    })
    .await
    .unwrap();
    ledger
        .begin_tool_invocation(run_id, "call-1", "fs_write", "digest-1", false)
        .await
        .unwrap();

    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            run_repository: Some(std::sync::Arc::new(run_repository)),
            tool_ledger_repository: Some(std::sync::Arc::new(ledger)),
            ..Default::default()
        },
    );
    let (status, body) = request(
        app,
        Request::get(format!("/api/runs/{run_id}/tools"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"][0]["call_id"], "call-1");
    assert_eq!(body["data"][0]["tool"], "fs_write");
    assert_eq!(body["data"][0]["status"], "pending");
    assert!(sqlite
        .list_tool_invocations(run_id)
        .await
        .unwrap()
        .is_empty());
}
