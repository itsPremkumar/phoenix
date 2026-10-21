//! End-to-end tests for the group and capability-mesh surfaces.

use axum::body::{to_bytes, Body};
use axum::http::{header, StatusCode};
use http::Request;
use phoenix_config::Config;
use phoenix_models::build_router;
use phoenix_storage::Store;
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tempfile::tempdir;
use tower::ServiceExt;

/// A signed-in client over the application.
struct Client {
    app: axum::Router,
    cookie: String,
}

impl Client {
    /// Build an application with an empty store, create the first owner account and sign in.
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

    /// Send a request with the session cookie attached.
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

    /// `GET` a path.
    async fn get(&self, path: &str) -> axum::response::Response {
        self.send(Request::get(path).body(Body::empty()).unwrap())
            .await
    }

    /// `POST` a JSON body.
    async fn post(&self, path: &str, body: Value) -> axum::response::Response {
        self.send(
            Request::post(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
    }

    /// `PUT` a JSON body.
    async fn put(&self, path: &str, body: Value) -> axum::response::Response {
        self.send(
            Request::put(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
    }

    /// `DELETE` a path.
    async fn delete(&self, path: &str) -> axum::response::Response {
        self.send(Request::delete(path).body(Body::empty()).unwrap())
            .await
    }
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

/// Create a group and return its id.
async fn create_group(client: &Client, name: &str) -> String {
    let response = client
        .post(
            "/api/groups",
            json!({"name": name, "members": ["alpha", "beta"]}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn a_group_is_created_with_its_members() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .post(
            "/api/groups",
            json!({"name": "engineering", "description": "the build team"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let body = body_json(response).await;
    assert_eq!(body["name"], json!("engineering"));
    assert_eq!(body["state"], json!("active"));

    let listed = client.get("/api/groups").await;
    assert_eq!(listed.status(), StatusCode::OK);
    let body = body_json(listed).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_duplicate_group_name_is_refused() {
    let (client, _store, _dir) = Client::new().await;
    create_group(&client, "engineering").await;
    let response = client
        .post("/api/groups", json!({"name": "engineering"}))
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn members_are_added_and_removed() {
    let (client, _store, _dir) = Client::new().await;
    create_group(&client, "engineering").await;

    let added = client
        .post(
            "/api/groups/engineering/members",
            json!({"bot_name": "gamma", "role": "reviewer"}),
        )
        .await;
    assert_eq!(added.status(), StatusCode::CREATED);

    let roster = client.get("/api/groups/engineering/roster").await;
    assert_eq!(roster.status(), StatusCode::OK);
    let body = body_json(roster).await;
    let names = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["bot_name"].as_str())
        .collect::<Vec<_>>();
    assert!(names.contains(&"gamma"));
    assert!(names.contains(&"alpha"));

    let removed = client.delete("/api/groups/engineering/members/gamma").await;
    assert_eq!(removed.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn messages_are_posted_and_read_back() {
    let (client, _store, _dir) = Client::new().await;
    create_group(&client, "engineering").await;

    let posted = client
        .post(
            "/api/groups/engineering/messages",
            json!({"content": "the build is green", "from_bot": "alpha"}),
        )
        .await;
    assert_eq!(posted.status(), StatusCode::CREATED);
    let body = body_json(posted).await;
    assert_eq!(body["content"], json!("the build is green"));
    assert_eq!(body["status"], json!("unread"));

    let listed = client.get("/api/groups/engineering/messages").await;
    let body = body_json(listed).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_message_to_a_non_member_is_refused() {
    let (client, _store, _dir) = Client::new().await;
    create_group(&client, "engineering").await;
    let response = client
        .post(
            "/api/groups/engineering/messages",
            json!({"content": "hello", "to_bot": "stranger"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_group_cannot_be_moved_under_its_own_descendant() {
    let (client, _store, _dir) = Client::new().await;
    create_group(&client, "parent").await;
    let child = client
        .post("/api/groups", json!({"name": "child", "parent": "parent"}))
        .await;
    assert_eq!(child.status(), StatusCode::CREATED);

    // Moving the parent under the child would create a cycle.
    let response = client
        .post("/api/groups/parent/move", json!({"parent": "child"}))
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_group_tree_reports_parents_and_children() {
    let (client, _store, _dir) = Client::new().await;
    create_group(&client, "parent").await;
    client
        .post("/api/groups", json!({"name": "child", "parent": "parent"}))
        .await;

    let tree = client.get("/api/groups/tree").await;
    assert_eq!(tree.status(), StatusCode::OK);
    let body = body_json(tree).await;
    let roots = body["data"].as_array().unwrap();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0]["name"], json!("parent"));
    assert_eq!(roots[0]["children"].as_array().unwrap().len(), 1);

    let descendants = client.get("/api/groups/parent/descendants").await;
    let body = body_json(descendants).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_resource_claim_is_held_and_released() {
    let (client, _store, _dir) = Client::new().await;
    create_group(&client, "engineering").await;

    let claimed = client
        .post(
            "/api/groups/engineering/claims",
            json!({"resource": "the-release", "bot_name": "alpha"}),
        )
        .await;
    assert_eq!(claimed.status(), StatusCode::CREATED);
    let body = body_json(claimed).await;
    let claim_id = body["id"].as_str().unwrap().to_string();

    let listed = client.get("/api/groups/engineering/claims").await;
    let body = body_json(listed).await;
    assert_eq!(body["data"][0]["state"], json!("held"));

    let released = client
        .delete(&format!("/api/groups/engineering/claims/{claim_id}"))
        .await;
    assert_eq!(released.status(), StatusCode::OK);
}

#[tokio::test]
async fn rules_links_and_goals_round_trip() {
    let (client, _store, _dir) = Client::new().await;
    create_group(&client, "engineering").await;
    create_group(&client, "design").await;

    let rule = client
        .post(
            "/api/groups/engineering/rules",
            json!({"kind": "mention", "pattern": "@design", "action": "route"}),
        )
        .await;
    assert_eq!(rule.status(), StatusCode::CREATED);

    let link = client
        .post(
            "/api/groups/engineering/links",
            json!({"target": "design", "kind": "peer"}),
        )
        .await;
    assert_eq!(link.status(), StatusCode::CREATED);

    let goal = client
        .post(
            "/api/groups/engineering/goals",
            json!({"title": "ship the release"}),
        )
        .await;
    assert_eq!(goal.status(), StatusCode::CREATED);
    let body = body_json(goal).await;
    let goal_id = body["id"].as_str().unwrap().to_string();

    let updated = client
        .put(
            &format!("/api/groups/engineering/goals/{goal_id}"),
            json!({"state": "active"}),
        )
        .await;
    assert_eq!(updated.status(), StatusCode::OK);
}

#[tokio::test]
async fn presence_and_activity_are_recorded() {
    let (client, _store, _dir) = Client::new().await;
    create_group(&client, "engineering").await;

    let heartbeat = client
        .post(
            "/api/groups/engineering/activity/heartbeat",
            json!({"bot_name": "alpha", "status": "online"}),
        )
        .await;
    assert_eq!(heartbeat.status(), StatusCode::OK);

    let presence = client.get("/api/groups/engineering/presence").await;
    let body = body_json(presence).await;
    assert_eq!(body["data"][0]["status"], json!("online"));

    let activity = client.get("/api/groups/engineering/activity").await;
    let body = body_json(activity).await;
    assert!(!body["data"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn the_capability_mesh_records_and_routes() {
    let (client, _store, _dir) = Client::new().await;

    let recorded = client
        .post(
            "/api/capability-mesh/records",
            json!({"bot_name": "alpha", "capability": "rust", "status": "assigned", "score": 0.9}),
        )
        .await;
    assert_eq!(recorded.status(), StatusCode::CREATED);

    let recorded = client
        .post(
            "/api/capability-mesh/records",
            json!({"bot_name": "beta", "capability": "rust", "status": "assigned", "score": 0.4}),
        )
        .await;
    assert_eq!(recorded.status(), StatusCode::CREATED);

    let routed = client
        .post("/api/capability-mesh/route", json!({"capability": "rust"}))
        .await;
    assert_eq!(routed.status(), StatusCode::OK);
    let body = body_json(routed).await;
    // The best-scoring bot is routed first.
    assert_eq!(body["data"][0]["bot_name"], json!("alpha"));

    // The policy reports that capabilities narrow, never grant.
    let policy = client.get("/api/capability-mesh/policy").await;
    let body = body_json(policy).await;
    assert_eq!(body["grants"], json!(false));
}

#[tokio::test]
async fn a_capability_composition_is_recorded() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .post(
            "/api/capability-mesh/compose",
            json!({"name": "backend", "members": ["alpha", "beta"], "intent": "server work"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let body = body_json(response).await;
    assert_eq!(body["name"], json!("backend"));
    assert_eq!(body["members"].as_array().unwrap().len(), 2);
}
