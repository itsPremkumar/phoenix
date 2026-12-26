use axum::body::{to_bytes, Body};
use http::Request;
use phoenix_config::Config;
use phoenix_core::{RunId, ThreadId};
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::MessageRow;
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_tools::ToolRegistry;
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn run_messages_read_from_the_owner_scoped_surreal_repositories() {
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
    let thread_id = ThreadId::new();
    let run_id = RunId::new();
    repositories
        .conversations
        .create_thread(thread_id, Some("run messages"), None)
        .await
        .unwrap();
    repositories
        .runs
        .create_run_with_parent(run_id, thread_id, "question", None)
        .await
        .unwrap();
    repositories
        .conversations
        .insert_message(&MessageRow {
            id: "surreal-run-answer".into(),
            thread_id: thread_id.to_string(),
            role: "assistant".into(),
            parts: json!([{"type":"text","text":"answer from SurrealDB"}]).to_string(),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            run_id: Some(run_id.to_string()),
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
            conversation_repository: Some(repositories.conversations.clone()),
            cross_session_repository: None,
            run_repository: Some(repositories.runs.clone()),
            ..Default::default()
        },
    );

    let response = app
        .clone()
        .oneshot(
            Request::get(format!("/api/runs/{run_id}/messages"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), http::StatusCode::OK);
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["data"][0]["run_id"], run_id.to_string());
    assert_eq!(
        payload["data"][0]["parts"][0]["text"],
        "answer from SurrealDB"
    );
    assert!(sqlite
        .list_messages(thread_id, 10)
        .await
        .unwrap()
        .is_empty());

    // The endpoint must not reveal either existence or transcript contents for
    // a run owned by another principal.
    let foreign_thread_id = ThreadId::new();
    let foreign_run_id = RunId::new();
    let foreign_conversations = repositories.conversations.scoped_to("other-user");
    let foreign_runs = repositories.runs.scoped_to("other-user");
    foreign_conversations
        .create_thread(foreign_thread_id, Some("private run"), None)
        .await
        .unwrap();
    foreign_runs
        .create_run_with_parent(foreign_run_id, foreign_thread_id, "private question", None)
        .await
        .unwrap();
    foreign_conversations
        .insert_message(&MessageRow {
            id: "foreign-run-answer".into(),
            thread_id: foreign_thread_id.to_string(),
            role: "assistant".into(),
            parts: json!([{"type":"text","text":"private answer"}]).to_string(),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            run_id: Some(foreign_run_id.to_string()),
        })
        .await
        .unwrap();

    let response = app
        .oneshot(
            Request::get(format!("/api/runs/{foreign_run_id}/messages"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), http::StatusCode::NOT_FOUND);
}
