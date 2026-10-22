//! End-to-end tests for the context window archive surface.

use axum::body::{to_bytes, Body};
use axum::http::{header, StatusCode};
use http::Request;
use phoenix_config::Config;
use phoenix_core::ThreadId;
use phoenix_models::build_router;
use phoenix_storage::{
    ContextWindowMessageRow, ContextWindowRow, Store, WindowReason,
};
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tempfile::tempdir;
use tower::ServiceExt;

struct Client {
    app: axum::Router,
    cookie: String,
}

impl Client {
    async fn new() -> (Self, Store, tempfile::TempDir) {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let mut config = Config::default();
        config.auth.enabled = true;
        config.auth.secure_cookies = false;
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = phoenix_api::router(store.clone(), config, models, tools);
        app.clone()
            .oneshot(
                Request::post("/api/v1/auth/initialize")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "email": "owner@example.com",
                            "password": "correct horse battery staple"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let login = app
            .clone()
            .oneshot(
                Request::post("/api/v1/auth/login/local")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "email": "owner@example.com",
                            "password": "correct horse battery staple"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let cookie = login
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        (Self { app, cookie }, store, directory)
    }

    async fn get(&self, path: &str) -> axum::response::Response {
        let (mut parts, body) = Request::get(path).body(Body::empty()).unwrap().into_parts();
        parts.headers.insert(
            header::COOKIE,
            header::HeaderValue::from_str(&self.cookie).unwrap(),
        );
        self.app
            .clone()
            .oneshot(Request::from_parts(parts, body))
            .await
            .unwrap()
    }
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

/// Archive a window with two messages in it.
async fn archive_window(store: &Store, thread: ThreadId, seq: i64) -> String {
    archive_window_with(store, thread, seq, false, 2).await
}

/// Archive a window, optionally one that was stored in part.
async fn archive_window_with(
    store: &Store,
    thread: ThreadId,
    seq: i64,
    truncated: bool,
    original_message_count: i64,
) -> String {
    let id = format!("ctxwin_{seq}");
    let row = ContextWindowRow {
        id: id.clone(),
        thread_id: thread.to_string(),
        run_id: Some("run-1".into()),
        seq,
        reason: WindowReason::Compaction.as_str().to_string(),
        message_count: 2,
        truncated,
        original_message_count,
        thread_message_count: 10 * seq,
        bytes: 64,
        tokens: 16,
        prompt: "the original request".into(),
        summary: "the work that was done".into(),
        first_message_id: "msg-1".into(),
        last_message_id: "msg-2".into(),
        created_at: "2026-01-01T00:00:00Z".into(),
    };
    let messages = vec![
        ContextWindowMessageRow {
            id: format!("{id}_m0"),
            window_id: id.clone(),
            window_seq: seq,
            thread_id: thread.to_string(),
            position: 0,
            message_id: "msg-1".into(),
            role: "user".into(),
            name: None,
            content: "the original request".into(),
            bytes: 19,
            created_at: "2026-01-01T00:00:00Z".into(),
        },
        ContextWindowMessageRow {
            id: format!("{id}_m1"),
            window_id: id.clone(),
            window_seq: seq,
            thread_id: thread.to_string(),
            position: 1,
            message_id: "msg-2".into(),
            role: "assistant".into(),
            name: None,
            content: "the migration is called aurora".into(),
            bytes: 27,
            created_at: "2026-01-01T00:00:00Z".into(),
        },
    ];
    store
        .insert_context_window(&row, &messages)
        .await
        .expect("the window lands");
    id
}

#[tokio::test]
async fn the_archived_windows_of_a_thread_are_listed_oldest_first() {
    let (client, store, _dir) = Client::new().await;
    let thread = ThreadId::new();
    store.create_thread(thread, Some("t"), None).await.unwrap();
    archive_window(&store, thread, 1).await;
    archive_window(&store, thread, 2).await;

    let response = client
        .get(&format!("/api/threads/{thread}/context-windows"))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let payload = body_json(response).await;
    let data = payload["data"].as_array().unwrap();
    assert_eq!(data.len(), 2);
    // Oldest first: the order is the information.
    assert_eq!(data[0]["seq"], 1);
    assert_eq!(data[1]["seq"], 2);
    assert_eq!(data[0]["prompt"], "the original request");
    assert_eq!(data[0]["summary"], "the work that was done");
}

#[tokio::test]
async fn a_window_is_read_back_message_by_message() {
    let (client, store, _dir) = Client::new().await;
    let thread = ThreadId::new();
    store.create_thread(thread, Some("t"), None).await.unwrap();
    archive_window(&store, thread, 1).await;

    let response = client
        .get(&format!("/api/threads/{thread}/context-windows/1"))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let payload = body_json(response).await;
    assert_eq!(payload["window"]["seq"], 1);
    assert_eq!(payload["total"], 2);
    let data = payload["data"].as_array().unwrap();
    assert_eq!(data.len(), 2);
    assert_eq!(data[0]["content"], "the original request");
    assert_eq!(data[1]["content"], "the migration is called aurora");
}

#[tokio::test]
async fn a_window_that_does_not_exist_is_not_found() {
    let (client, store, _dir) = Client::new().await;
    let thread = ThreadId::new();
    store.create_thread(thread, Some("t"), None).await.unwrap();
    let response = client
        .get(&format!("/api/threads/{thread}/context-windows/7"))
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_archived_windows_are_searchable() {
    let (client, store, _dir) = Client::new().await;
    let thread = ThreadId::new();
    store.create_thread(thread, Some("t"), None).await.unwrap();
    archive_window(&store, thread, 1).await;

    let response = client
        .get(&format!(
            "/api/threads/{thread}/context-windows/search?q=aurora"
        ))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let payload = body_json(response).await;
    let data = payload["data"].as_array().unwrap();
    assert_eq!(data.len(), 1);
    assert_eq!(data[0]["content"], "the migration is called aurora");
    assert_eq!(data[0]["window_seq"], 1);
}

#[tokio::test]
async fn a_window_that_was_stored_in_part_says_so() {
    let (client, store, _dir) = Client::new().await;
    let thread = ThreadId::new();
    store.create_thread(thread, Some("t"), None).await.unwrap();
    archive_window_with(&store, thread, 1, true, 340).await;

    let response = client
        .get(&format!("/api/threads/{thread}/context-windows"))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let payload = body_json(response).await;
    let window = &payload["data"][0];
    assert_eq!(window["truncated"], true);
    assert_eq!(window["original_message_count"], 340);
    assert_eq!(window["message_count"], 2);
}

#[tokio::test]
async fn a_whole_window_does_not_claim_to_be_truncated() {
    let (client, store, _dir) = Client::new().await;
    let thread = ThreadId::new();
    store.create_thread(thread, Some("t"), None).await.unwrap();
    archive_window(&store, thread, 1).await;

    let response = client
        .get(&format!("/api/threads/{thread}/context-windows"))
        .await;
    let payload = body_json(response).await;
    assert_eq!(payload["data"][0]["truncated"], false);
    assert_eq!(payload["data"][0]["original_message_count"], 2);
}

#[tokio::test]
async fn a_search_without_a_term_is_refused() {
    let (client, store, _dir) = Client::new().await;
    let thread = ThreadId::new();
    store.create_thread(thread, Some("t"), None).await.unwrap();
    let response = client
        .get(&format!("/api/threads/{thread}/context-windows/search"))
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}
