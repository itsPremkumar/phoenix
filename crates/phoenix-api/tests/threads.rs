//! End-to-end tests for the thread surface.

use axum::body::{Body, to_bytes};
use axum::http::{StatusCode, header};
use http::Request;
use phoenix_config::Config;
use phoenix_models::build_router;
use phoenix_storage::Store;
use phoenix_tools::ToolRegistry;
use serde_json::{Value, json};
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

    async fn patch(&self, path: &str, body: Value) -> axum::response::Response {
        self.send(
            Request::patch(path)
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

/// Create a thread and return its id.
async fn create_thread(client: &Client, title: &str) -> String {
    let response = client.post("/api/threads", json!({"title": title})).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn a_thread_is_created_patched_and_deleted() {
    let (client, _store, _dir) = Client::new().await;
    let thread_id = create_thread(&client, "first").await;

    let patched = client
        .patch(
            &format!("/api/threads/{thread_id}"),
            json!({"title": "renamed"}),
        )
        .await;
    assert_eq!(patched.status(), StatusCode::OK);

    let read = client.get(&format!("/api/threads/{thread_id}")).await;
    let body = body_json(read).await;
    assert_eq!(body["title"], json!("renamed"));

    let deleted = client
        .send(
            Request::delete(format!("/api/threads/{thread_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);

    let gone = client.get(&format!("/api/threads/{thread_id}")).await;
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_thread_search_finds_by_title() {
    let (client, _store, _dir) = Client::new().await;
    create_thread(&client, "release planning").await;
    create_thread(&client, "unrelated").await;

    let found = client
        .post("/api/threads/search", json!({"q": "release"}))
        .await;
    assert_eq!(found.status(), StatusCode::OK);
    let body = body_json(found).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
    assert_eq!(body["data"][0]["title"], json!("release planning"));
}

#[tokio::test]
async fn thread_search_pages_the_repository_and_reports_more_rows() {
    let (client, _store, _dir) = Client::new().await;
    create_thread(&client, "first").await;
    create_thread(&client, "second").await;
    create_thread(&client, "third").await;

    let page = client
        .post(
            "/api/threads/search",
            json!({"q": "", "limit": 1, "offset": 1}),
        )
        .await;
    assert_eq!(page.status(), StatusCode::OK);
    let body = body_json(page).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
    assert_eq!(body["offset"], json!(1));
    assert_eq!(body["limit"], json!(1));
    assert_eq!(body["has_more"], json!(true));

    let final_page = client
        .post(
            "/api/threads/search",
            json!({"q": "", "limit": 1, "offset": 3}),
        )
        .await;
    let final_body = body_json(final_page).await;
    assert!(final_body["data"].as_array().unwrap().is_empty());
    assert_eq!(final_body["has_more"], json!(false));
}

#[tokio::test]
async fn thread_state_round_trips() {
    let (client, _store, _dir) = Client::new().await;
    let thread_id = create_thread(&client, "stateful").await;

    let set = client
        .post(
            &format!("/api/threads/{thread_id}/state"),
            json!({"key": "mode", "value": "planning"}),
        )
        .await;
    assert_eq!(set.status(), StatusCode::CREATED);

    let read = client.get(&format!("/api/threads/{thread_id}/state")).await;
    let body = body_json(read).await;
    assert_eq!(body["data"][0]["key"], json!("mode"));
    assert_eq!(body["data"][0]["value"], json!("planning"));
}

#[tokio::test]
async fn the_history_is_append_only_and_undoable() {
    let (client, _store, _dir) = Client::new().await;
    let thread_id = create_thread(&client, "history").await;

    let appended = client
        .post(
            &format!("/api/threads/{thread_id}/history"),
            json!({"kind": "edit", "payload": {"message": "changed"}}),
        )
        .await;
    assert_eq!(appended.status(), StatusCode::CREATED);

    let read = client
        .get(&format!("/api/threads/{thread_id}/history"))
        .await;
    let body = body_json(read).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
    assert_eq!(body["data"][0]["kind"], json!("edit"));

    let undone = client
        .post(&format!("/api/threads/{thread_id}/undo"), json!({}))
        .await;
    assert_eq!(undone.status(), StatusCode::OK);
    let body = body_json(undone).await;
    assert_eq!(body["thread_id"], json!(thread_id));
}

#[tokio::test]
async fn a_branch_is_created() {
    let (client, _store, _dir) = Client::new().await;
    let thread_id = create_thread(&client, "branching").await;
    let branch = client
        .post(
            &format!("/api/threads/{thread_id}/branches"),
            json!({"name": "alternative"}),
        )
        .await;
    assert_eq!(branch.status(), StatusCode::CREATED);
    let body = body_json(branch).await;
    assert_eq!(body["name"], json!("alternative"));
}

#[tokio::test]
async fn the_thread_goal_is_set_and_cleared() {
    let (client, _store, _dir) = Client::new().await;
    let thread_id = create_thread(&client, "goal").await;

    let set = client
        .put(
            &format!("/api/threads/{thread_id}/goal"),
            json!({"objective": "ship it"}),
        )
        .await;
    assert_eq!(set.status(), StatusCode::OK);

    let read = client.get(&format!("/api/threads/{thread_id}/goal")).await;
    let body = body_json(read).await;
    assert_eq!(body["goal"]["objective"], json!("ship it"));

    let cleared = client
        .send(
            Request::delete(format!("/api/threads/{thread_id}/goal"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(cleared.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn feedback_is_recorded_and_summarised() {
    let (client, _store, _dir) = Client::new().await;
    let thread_id = create_thread(&client, "feedback").await;

    let created = client
        .post(
            &format!("/api/threads/{thread_id}/runs/run_1/feedback"),
            json!({"category": "correctness", "rating": 1, "comment": "good"}),
        )
        .await;
    assert_eq!(created.status(), StatusCode::CREATED);

    let stats = client
        .get(&format!(
            "/api/threads/{thread_id}/runs/run_1/feedback/stats"
        ))
        .await;
    let body = body_json(stats).await;
    assert_eq!(body["count"], json!(1));
    assert_eq!(body["average_rating"], json!(1.0));
}

#[tokio::test]
async fn an_upload_is_recorded_and_removed() {
    let (client, _store, _dir) = Client::new().await;
    let thread_id = create_thread(&client, "uploads").await;

    let uploaded = client
        .post(
            &format!("/api/threads/{thread_id}/uploads"),
            json!({"filename": "notes.md", "content": "hello"}),
        )
        .await;
    assert_eq!(uploaded.status(), StatusCode::CREATED);
    let body = body_json(uploaded).await;
    assert_eq!(body["filename"], json!("notes.md"));
    assert_eq!(body["bytes"], json!(5));

    let listed = client
        .get(&format!("/api/threads/{thread_id}/uploads/list"))
        .await;
    let body = body_json(listed).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);

    let limits = client
        .get(&format!("/api/threads/{thread_id}/uploads/limits"))
        .await;
    assert_eq!(limits.status(), StatusCode::OK);

    let removed = client
        .send(
            Request::delete(format!("/api/threads/{thread_id}/uploads/notes.md"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(removed.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn the_agent_plane_registers_agents_and_delivers_messages() {
    let (client, _store, _dir) = Client::new().await;
    let thread_id = create_thread(&client, "agents").await;

    let registered = client
        .post(
            &format!("/api/threads/{thread_id}/agent-messages/register"),
            json!({"agent_name": "alpha", "role": "coder"}),
        )
        .await;
    assert_eq!(registered.status(), StatusCode::CREATED);

    let roster = client
        .get(&format!("/api/threads/{thread_id}/agent-messages/roster"))
        .await;
    let body = body_json(roster).await;
    assert_eq!(body["data"][0]["agent_name"], json!("alpha"));
    assert_eq!(body["data"][0]["role"], json!("coder"));

    let posted = client
        .post(
            &format!("/api/threads/{thread_id}/agent-messages/messages"),
            json!({"content": "your turn", "to_agent": "alpha", "from_agent": "beta"}),
        )
        .await;
    assert_eq!(posted.status(), StatusCode::CREATED);
    let body = body_json(posted).await;
    assert_eq!(body["status"], json!("unread"));

    let inbox = client
        .get(&format!("/api/threads/{thread_id}/agent-messages/inbox"))
        .await;
    let body = body_json(inbox).await;
    assert_eq!(body["unread"], json!(1));
}

#[tokio::test]
async fn verification_fails_closed_without_evidence() {
    let (client, _store, _dir) = Client::new().await;
    let thread_id = create_thread(&client, "verified").await;
    let verification = client
        .get(&format!("/api/threads/{thread_id}/runs/run_1/verification"))
        .await;
    assert_eq!(verification.status(), StatusCode::OK);
    let body = body_json(verification).await;
    assert_eq!(body["verified"], json!(false));
}

#[tokio::test]
async fn a_scheduled_task_is_created_for_a_thread() {
    let (client, _store, _dir) = Client::new().await;
    let thread_id = create_thread(&client, "scheduled").await;
    let created = client
        .post(
            &format!("/api/threads/{thread_id}/scheduled-tasks"),
            json!({"kind": "cron", "spec": {"expression": "0 3 * * *"}}),
        )
        .await;
    assert_eq!(created.status(), StatusCode::CREATED);

    let listed = client
        .get(&format!("/api/threads/{thread_id}/scheduled-tasks"))
        .await;
    let body = body_json(listed).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
    assert_eq!(body["data"][0]["state"], json!("armed"));
}
