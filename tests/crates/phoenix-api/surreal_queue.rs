use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_core::ThreadId;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::ConversationRepository;
use phoenix_storage_surrealdb::{
    SurrealConversationRepository, SurrealCoreStore, SurrealEngine, SurrealRunRepository,
};
use phoenix_tools::ToolRegistry;
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn add_message_drains_and_persists_the_injected_surreal_queue() {
    let sqlite = phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
        .await
        .unwrap()
        .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let config = Config {
        default_model: Some("missing-test-provider".into()),
        ..Default::default()
    };
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();

    let engine = SurrealEngine::open_isolated().await.unwrap();
    let core = SurrealCoreStore::new(engine);
    let conversations = SurrealConversationRepository::new(core.clone(), "local-user");
    let runs = SurrealRunRepository::new(core, "local-user");
    let thread_id = ThreadId::new();
    conversations
        .create_thread(thread_id, Some("queued turn"), None)
        .await
        .unwrap();
    conversations
        .queue_message(thread_id, "apply the queued instruction")
        .await
        .unwrap();
    // If the handler accidentally falls back to the compatibility store, this
    // sentinel must survive. The sentinel store needs the same thread id so its
    // queue is addressable.
    sqlite
        .create_thread(thread_id, Some("queued turn sentinel"), None)
        .await
        .unwrap();
    sqlite
        .queue_message(thread_id, "legacy sqlite sentinel")
        .await
        .unwrap();

    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            conversation_repository: Some(std::sync::Arc::new(conversations.clone())),
            cross_session_repository: None,
            run_repository: Some(std::sync::Arc::new(runs)),
            ..Default::default()
        },
    );

    // No provider is configured, so execution is expected to fail after the API has
    // persisted the combined user turn. The transcript and queue state are the evidence.
    let response = app
        .oneshot(
            Request::post(format!("/api/threads/{thread_id}/messages"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"content":"handle the current request"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_ne!(response.status(), StatusCode::CREATED);
    let _ = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();

    assert!(conversations
        .take_queued_messages(thread_id)
        .await
        .unwrap()
        .is_empty());
    let sqlite_queue = sqlite.take_queued_messages(thread_id).await.unwrap();
    assert_eq!(sqlite_queue.len(), 1);
    assert_eq!(sqlite_queue[0].content, "legacy sqlite sentinel");

    let messages = conversations.list_messages(thread_id, 20).await.unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].role, "user");
    let parts: serde_json::Value = serde_json::from_str(&messages[0].parts).unwrap();
    assert!(parts.to_string().contains("handle the current request"));
    assert!(parts.to_string().contains("apply the queued instruction"));
    assert!(!parts.to_string().contains("legacy sqlite sentinel"));
}
