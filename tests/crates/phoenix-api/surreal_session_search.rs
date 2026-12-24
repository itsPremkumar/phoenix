use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_storage_surrealdb::{MessageRow, SearchQuery, SessionSearchRepository};
use phoenix_tools::ToolRegistry;
use serde_json::Value;
use tower::ServiceExt;

#[tokio::test]
async fn session_search_api_uses_owner_scoped_surreal_fulltext_repository() {
    let sqlite = phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
        .await
        .unwrap()
        .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let repositories = SurrealRepositories::open_isolated("local-user")
        .await
        .unwrap();
    let thread_id = phoenix_core::ThreadId::new();
    repositories
        .conversations
        .create_thread(thread_id, Some("Local search fixture"), Some("workspace"))
        .await
        .unwrap();
    for (id, role, body) in [
        (
            "search-msg-user",
            "user",
            "Where is the local database feature configured?",
        ),
        (
            "search-msg-assistant",
            "assistant",
            "The local database uses SurrealDB FULLTEXT search.",
        ),
    ] {
        repositories
            .conversations
            .insert_message(&MessageRow {
                id: id.into(),
                thread_id: thread_id.to_string(),
                role: role.into(),
                parts: body.into(),
                tool_calls: None,
                tool_call_id: None,
                name: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                run_id: None,
            })
            .await
            .unwrap();
    }

    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            conversation_repository: Some(repositories.conversations.clone()),
            cross_session_repository: None,
            session_search_repository: Some(repositories.session_search.clone()),
            ..Default::default()
        },
    );

    let response = app
        .clone()
        .oneshot(
            Request::get("/api/sessions/search?query=SurrealDB%20FULLTEXT")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(body["data"]["strategy"], "fulltext_bm25");
    assert_eq!(body["data"]["hits"][0]["thread_id"], thread_id.to_string());
    assert!(body["data"]["hits"][0]["content"]
        .as_str()
        .unwrap()
        .contains("SurrealDB"));

    let content_search = app
        .clone()
        .oneshot(
            Request::post("/api/threads/search/content")
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::json!({"q": "SurrealDB FULLTEXT", "limit": 10}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(content_search.status(), StatusCode::OK);
    let content_search: Value = serde_json::from_slice(
        &to_bytes(content_search.into_body(), 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(content_search["data"]
        .as_array()
        .unwrap()
        .iter()
        .any(|hit| hit["thread_id"] == thread_id.to_string()));

    assert!(sqlite
        .search_sessions(&SearchQuery {
            query: Some("SurrealDB FULLTEXT".into()),
            ..Default::default()
        })
        .await
        .unwrap()
        .hits
        .is_empty());

    let read = app
        .clone()
        .oneshot(
            Request::get(format!("/api/sessions/search?session_id={thread_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(read.status(), StatusCode::OK);
    let read: Value =
        serde_json::from_slice(&to_bytes(read.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(read["data"]["hits"].as_array().unwrap().len(), 2);

    let browse = app
        .clone()
        .oneshot(
            Request::get("/api/sessions/search")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(browse.status(), StatusCode::OK);
    let browse: Value =
        serde_json::from_slice(&to_bytes(browse.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(
        browse["data"]["sessions"][0]["thread_id"],
        thread_id.to_string()
    );
    assert_eq!(browse["data"]["sessions"][0]["message_count"], 2);

    let scroll = app
        .clone()
        .oneshot(
            Request::get(format!(
                "/api/sessions/search?session_id={thread_id}&around_message_id=search-msg-user"
            ))
            .body(Body::empty())
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(scroll.status(), StatusCode::OK);
    let scroll: Value =
        serde_json::from_slice(&to_bytes(scroll.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(scroll["data"]["strategy"], "scroll");
    assert_eq!(scroll["data"]["hits"].as_array().unwrap().len(), 2);

    // The repository's explicit owner binding prevents another account from seeing this thread.
    let other_owner: std::sync::Arc<dyn SessionSearchRepository> =
        repositories.session_search.scoped_to("other-user");
    assert!(other_owner
        .search_sessions(&SearchQuery {
            query: Some("SurrealDB FULLTEXT".into()),
            ..Default::default()
        })
        .await
        .unwrap()
        .hits
        .is_empty());
}
