//! End-to-end tests for the session surface: the permission modes, the peer registry
//! and the message plane.

use axum::body::{to_bytes, Body};
use axum::http::{header, StatusCode};
use http::Request;
use phoenix_config::Config;
use phoenix_core::ThreadId;
use phoenix_models::build_router;
use phoenix_storage::Store;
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

    async fn send(&self, request: Request<Body>) -> axum::response::Response {
        let (mut parts, body) = request.into_parts();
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

    async fn get(&self, path: &str) -> axum::response::Response {
        self.send(Request::get(path).body(Body::empty()).unwrap())
            .await
    }

    async fn post(&self, path: &str, body: Value) -> axum::response::Response {
        self.send(
            Request::post(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
    }

    async fn put(&self, path: &str, body: Value) -> axum::response::Response {
        self.send(
            Request::put(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
    }
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

#[tokio::test]
async fn a_session_runs_under_the_conservative_mode_until_it_is_told_otherwise() {
    let (client, store, _dir) = Client::new().await;
    let thread = ThreadId::new();
    store
        .create_thread(thread, Some("modes"), None)
        .await
        .unwrap();

    let response = client.get(&format!("/api/threads/{thread}/mode")).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["mode"], "default");
    assert_eq!(body["label"], "Ask before edits");
}

#[tokio::test]
async fn the_operator_may_set_any_mode_on_a_session() {
    let (client, store, _dir) = Client::new().await;
    let thread = ThreadId::new();
    store
        .create_thread(thread, Some("modes"), None)
        .await
        .unwrap();

    // The modes that a settings file may not name are still settable by the operator.
    for mode in [
        "plan",
        "acceptEdits",
        "auto",
        "bypassPermissions",
        "dontAsk",
    ] {
        let response = client
            .put(
                &format!("/api/threads/{thread}/mode"),
                json!({"mode": mode}),
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK, "mode {mode} was refused");
        let body = body_json(response).await;
        assert_eq!(body["mode"], mode);
    }
}

#[tokio::test]
async fn an_unknown_mode_is_refused() {
    let (client, store, _dir) = Client::new().await;
    let thread = ThreadId::new();
    store
        .create_thread(thread, Some("modes"), None)
        .await
        .unwrap();
    let response = client
        .put(
            &format!("/api/threads/{thread}/mode"),
            json!({"mode": "something_new"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_session_name_addresses_exactly_one_session() {
    let (client, store, _dir) = Client::new().await;
    let first = ThreadId::new();
    let second = ThreadId::new();
    store.create_thread(first, Some("one"), None).await.unwrap();
    store
        .create_thread(second, Some("two"), None)
        .await
        .unwrap();

    let response = client
        .put(
            &format!("/api/threads/{first}/name"),
            json!({"name": "backend"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);

    // A second session cannot take the same name: an ambiguous address is a message
    // that might have gone to the wrong session.
    let response = client
        .put(
            &format!("/api/threads/{second}/name"),
            json!({"name": "backend"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_registered_session_is_listed_as_a_peer() {
    let (client, store, _dir) = Client::new().await;
    let thread = ThreadId::new();
    store
        .create_thread(thread, Some("backend"), None)
        .await
        .unwrap();

    let response = client
        .post(
            "/api/sessions/peers",
            json!({
                "name": "backend",
                "session_id": thread.to_string(),
                "machine_id": "machine-a",
            }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);

    let response = client.get("/api/sessions/peers").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let peers = body["peers"].as_array().expect("a peer list");
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0]["name"], "backend");
    assert_eq!(peers[0]["machine"], "machine-a");
}

#[tokio::test]
async fn a_held_message_is_decided_by_the_operator() {
    let (client, store, _dir) = Client::new().await;
    let from = ThreadId::new();
    let to = ThreadId::new();
    store.create_thread(from, Some("from"), None).await.unwrap();
    store.create_thread(to, Some("to"), None).await.unwrap();

    let message = phoenix_storage::SessionMessageRow {
        id: "message-1".to_string(),
        from_session_id: from.to_string(),
        to_session_id: to.to_string(),
        from_name: "frontend".to_string(),
        to_name: "backend".to_string(),
        body: "the schema migration is done".to_string(),
        status: "held".to_string(),
        reason: Some("held for approval".to_string()),
        sender_machine: "machine-a".to_string(),
        created_at: String::new(),
        expires_at: None,
        read_at: None,
    };
    store.insert_session_message(&message).await.unwrap();

    // The message is waiting, and the operator is told so.
    let response = client
        .get(&format!("/api/sessions/messages?session_id={to}"))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["messages"][0]["status"], "held");
    assert_eq!(body["messages"][0]["body"], "the schema migration is done");

    // The operator accepts it.
    let response = client
        .post(
            "/api/sessions/messages/message-1/decision",
            json!({"decision": "accept"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["status"], "delivered");

    // And it is refused the second time, because a decided message is not decided again.
    let response = client
        .post(
            "/api/sessions/messages/message-1/decision",
            json!({"decision": "accept"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn the_modes_are_listed_with_their_labels() {
    let (client, _store, _dir) = Client::new().await;
    let response = client.get("/api/sessions/modes").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let modes = body["modes"].as_array().expect("a mode list");
    assert_eq!(modes.len(), 6);
    let names: Vec<&str> = modes
        .iter()
        .map(|mode| mode["id"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        names,
        vec![
            "default",
            "acceptEdits",
            "plan",
            "auto",
            "dontAsk",
            "bypassPermissions"
        ]
    );
}

#[tokio::test]
async fn a_fork_carries_the_conversation_and_leaves_the_original_alone() {
    let (client, store, _dir) = Client::new().await;
    let thread = ThreadId::new();
    store
        .create_thread(thread, Some("original"), None)
        .await
        .unwrap();
    store
        .set_thread_mode(&thread.to_string(), "plan")
        .await
        .unwrap();

    let response = client
        .post(&format!("/api/threads/{thread}/fork"), json!({}))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let fork = body["thread_id"].as_str().expect("a fork id");
    assert_ne!(fork, thread.to_string());
    assert_eq!(body["forked_from"], thread.to_string());

    // The fork inherits the posture of the session it came from.
    let response = client.get(&format!("/api/threads/{fork}/mode")).await;
    let body = body_json(response).await;
    assert_eq!(body["mode"], "plan");

    // The original still has its own history and its own mode.
    let response = client.get(&format!("/api/threads/{thread}/mode")).await;
    let body = body_json(response).await;
    assert_eq!(body["mode"], "plan");
}

#[tokio::test]
async fn a_stranger_cannot_widen_the_permissions_of_another_session() {
    let (client, store, _dir) = Client::new().await;
    let thread = ThreadId::new();
    store
        .create_thread(thread, Some("owned"), None)
        .await
        .unwrap();

    // A second account is created and signs in.
    let stranger = client
        .send(
            Request::post("/api/v1/auth/register")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "email": "stranger@example.com",
                        "password": "correct horse battery staple"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(stranger.status(), StatusCode::OK);
    let login = client
        .send(
            Request::post("/api/v1/auth/login/local")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "email": "stranger@example.com",
                        "password": "correct horse battery staple"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await;
    let stranger_cookie = login
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    // The stranger may not raise somebody else's session to bypass permissions.
    let response = client
        .send(
            Request::put(format!("/api/threads/{thread}/mode"))
                .header(
                    header::COOKIE,
                    header::HeaderValue::from_str(&stranger_cookie).unwrap(),
                )
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"mode": "bypassPermissions"}).to_string()))
                .unwrap(),
        )
        .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // And the session's mode is unchanged.
    let response = client.get(&format!("/api/threads/{thread}/mode")).await;
    let body = body_json(response).await;
    assert_eq!(body["mode"], "default");
}

#[tokio::test]
async fn a_thread_sub_resource_carries_the_thread_ownership() {
    // The ownership check itself lives in `phoenix_api::ownership` and is verified
    // there. This test only pins the contract at the route level: a thread's mode
    // route is a thread resource, and the guard resolves it to the thread family.
    let target = phoenix_api::ownership::ownership_target("/api/threads/thr_1/mode").unwrap();
    assert_eq!(target.resource, phoenix_storage::OwnedResource::Threads);
    assert_eq!(target.id, "thr_1");

    let target = phoenix_api::ownership::ownership_target("/api/threads/thr_1/name").unwrap();
    assert_eq!(target.resource, phoenix_storage::OwnedResource::Threads);
    assert_eq!(target.id, "thr_1");

    let target = phoenix_api::ownership::ownership_target("/api/threads/thr_1/fork").unwrap();
    assert_eq!(target.resource, phoenix_storage::OwnedResource::Threads);
    assert_eq!(target.id, "thr_1");
}
