//! End-to-end tests for the workflow and project surfaces.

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

    async fn delete(&self, path: &str) -> axum::response::Response {
        self.send(Request::delete(path).body(Body::empty()).unwrap())
            .await
    }
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

// ---- workflows -----------------------------------------------------------

#[tokio::test]
async fn a_workflow_is_created_with_a_plan_and_a_run() {
    let (client, _store, _dir) = Client::new().await;

    let created = client
        .post(
            "/api/workflows",
            json!({
                "name": "release",
                "graph": {"nodes": {"build": {"kind": "task"}}, "edges": []}
            }),
        )
        .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let body = body_json(created).await;
    let workflow_id = body["id"].as_str().unwrap().to_string();
    assert_eq!(body["name"], json!("release"));

    // A plan version is recorded.
    let plan = client
        .post(
            &format!("/api/workflows/{workflow_id}/plans"),
            json!({"graph": {"nodes": {"build": {"kind": "task"}, "ship": {}}, "edges": []}}),
        )
        .await;
    assert_eq!(plan.status(), StatusCode::CREATED);
    let body = body_json(plan).await;
    assert_eq!(body["version"], json!(1));

    // A second plan is version 2, and the diff reports the change.
    let plan = client
        .post(
            &format!("/api/workflows/{workflow_id}/plans"),
            json!({"graph": {"nodes": {"build": {}, "ship": {}, "announce": {}}, "edges": []}}),
        )
        .await;
    let body = body_json(plan).await;
    assert_eq!(body["version"], json!(2));

    let diff = client
        .get(&format!("/api/workflows/{workflow_id}/plans/2/diff"))
        .await;
    assert_eq!(diff.status(), StatusCode::OK);
    let body = body_json(diff).await;
    assert_eq!(body["changed"], json!(true));

    // The workflow lists its plans.
    let plans = client
        .get(&format!("/api/workflows/{workflow_id}/plans"))
        .await;
    let body = body_json(plans).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_run_advances_and_records_its_events() {
    let (client, _store, _dir) = Client::new().await;
    let created = client
        .post("/api/workflows", json!({"name": "release"}))
        .await;
    let workflow_id = body_json(created).await["id"].as_str().unwrap().to_string();

    let started = client
        .post(
            "/api/workflows/runs",
            json!({"workflow_id": workflow_id, "plan_version": 1}),
        )
        .await;
    assert_eq!(started.status(), StatusCode::CREATED);
    let body = body_json(started).await;
    let run_id = body["id"].as_str().unwrap().to_string();
    assert_eq!(body["state"], json!("created"));

    // A step records the node's result.
    let stepped = client
        .post(
            &format!("/api/workflows/runs/{run_id}/step"),
            json!({"node": "build", "result": {"ok": true}}),
        )
        .await;
    assert_eq!(stepped.status(), StatusCode::OK);

    let run = client.get(&format!("/api/workflows/runs/{run_id}")).await;
    let body = body_json(run).await;
    assert_eq!(body["state"], json!("running"));
    assert_eq!(body["results"]["build"]["ok"], json!(true));

    // The event journal records it.
    let events = client
        .get(&format!("/api/workflows/runs/{run_id}/events"))
        .await;
    let body = body_json(events).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);

    // A signal is appended.
    let signalled = client
        .post(
            &format!("/api/workflows/runs/{run_id}/signals"),
            json!({"kind": "pause"}),
        )
        .await;
    assert_eq!(signalled.status(), StatusCode::OK);

    // A terminal run refuses to advance.
    client
        .post(&format!("/api/workflows/runs/{run_id}/cancel"), json!({}))
        .await;
    let stepped = client
        .post(
            &format!("/api/workflows/runs/{run_id}/step"),
            json!({"node": "ship"}),
        )
        .await;
    assert_eq!(stepped.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_run_can_be_forked_and_replayed() {
    let (client, _store, _dir) = Client::new().await;
    let created = client
        .post("/api/workflows", json!({"name": "release"}))
        .await;
    let workflow_id = body_json(created).await["id"].as_str().unwrap().to_string();
    let started = client
        .post("/api/workflows/runs", json!({"workflow_id": workflow_id}))
        .await;
    let run_id = body_json(started).await["id"].as_str().unwrap().to_string();

    let forked = client
        .post(&format!("/api/workflows/runs/{run_id}/fork"), json!({}))
        .await;
    assert_eq!(forked.status(), StatusCode::CREATED);
    let body = body_json(forked).await;
    assert_ne!(body["id"], json!(run_id));

    let replayed = client
        .post(&format!("/api/workflows/runs/{run_id}/replay"), json!({}))
        .await;
    assert_eq!(replayed.status(), StatusCode::OK);
    let body = body_json(replayed).await;
    assert_eq!(body["replayable"], json!(true));
}

#[tokio::test]
async fn a_trigger_is_armed_fired_and_disarmed() {
    let (client, _store, _dir) = Client::new().await;
    let created = client
        .post("/api/workflows", json!({"name": "nightly"}))
        .await;
    let workflow_id = body_json(created).await["id"].as_str().unwrap().to_string();

    let trigger = client
        .post(
            "/api/workflows/triggers",
            json!({"workflow_id": workflow_id, "kind": "cron", "pattern": "0 3 * * *"}),
        )
        .await;
    assert_eq!(trigger.status(), StatusCode::CREATED);
    let body = body_json(trigger).await;
    let trigger_id = body["id"].as_str().unwrap().to_string();
    assert_eq!(body["state"], json!("armed"));

    let due = client.get("/api/workflows/triggers/due").await;
    let body = body_json(due).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);

    let fired = client
        .post(
            &format!("/api/workflows/triggers/{trigger_id}/fire"),
            json!({}),
        )
        .await;
    assert_eq!(fired.status(), StatusCode::OK);
    let body = body_json(fired).await;
    assert!(body["run"]["id"].is_string());

    let disarmed = client
        .post(
            &format!("/api/workflows/triggers/{trigger_id}/disarm"),
            json!({}),
        )
        .await;
    assert_eq!(disarmed.status(), StatusCode::OK);
    let due = client.get("/api/workflows/triggers/due").await;
    let body = body_json(due).await;
    assert!(body["data"].as_array().unwrap().is_empty());
}

// ---- projects ------------------------------------------------------------

#[tokio::test]
async fn a_project_is_created_with_its_crew() {
    let (client, _store, _dir) = Client::new().await;
    let created = client
        .post(
            "/api/projects",
            json!({"name": "atlas", "agents": ["alpha"], "constitution": {"rules": ["be kind"]}}),
        )
        .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let body = body_json(created).await;
    let project_id = body["id"].as_str().unwrap().to_string();
    assert_eq!(body["phase"], json!("planning"));
    assert_eq!(body["constitution"]["rules"][0], json!("be kind"));

    let crew = client
        .get(&format!("/api/projects/{project_id}/crew"))
        .await;
    let body = body_json(crew).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_lock_is_taken_and_a_second_holder_is_refused() {
    let (client, _store, _dir) = Client::new().await;
    let created = client.post("/api/projects", json!({"name": "atlas"})).await;
    let project_id = body_json(created).await["id"].as_str().unwrap().to_string();

    let lock = client
        .post(
            &format!("/api/projects/{project_id}/locks"),
            json!({"resource": "the-schema", "holder": "alpha"}),
        )
        .await;
    assert_eq!(lock.status(), StatusCode::CREATED);
    let body = body_json(lock).await;
    let lock_id = body["id"].as_str().unwrap().to_string();

    // The same resource cannot be locked twice.
    let second = client
        .post(
            &format!("/api/projects/{project_id}/locks"),
            json!({"resource": "the-schema", "holder": "beta"}),
        )
        .await;
    assert_eq!(second.status(), StatusCode::CONFLICT);

    let released = client
        .delete(&format!("/api/projects/{project_id}/locks/{lock_id}"))
        .await;
    assert_eq!(released.status(), StatusCode::OK);
}

#[tokio::test]
async fn a_lock_request_grants_the_lock() {
    let (client, _store, _dir) = Client::new().await;
    let created = client.post("/api/projects", json!({"name": "atlas"})).await;
    let project_id = body_json(created).await["id"].as_str().unwrap().to_string();

    let request = client
        .post(
            &format!("/api/projects/{project_id}/lock-requests"),
            json!({"resource": "the-schema", "requester": "beta", "reason": "need it"}),
        )
        .await;
    assert_eq!(request.status(), StatusCode::CREATED);
    let body = body_json(request).await;
    let request_id = body["id"].as_str().unwrap().to_string();

    let resolved = client
        .post(
            &format!("/api/projects/{project_id}/lock-requests/{request_id}/resolve"),
            json!({"decision": "granted"}),
        )
        .await;
    assert_eq!(resolved.status(), StatusCode::OK);

    // A granted request becomes a held lock.
    let locks = client
        .get(&format!("/api/projects/{project_id}/locks"))
        .await;
    let body = body_json(locks).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
    assert_eq!(body["data"][0]["holder"], json!("beta"));
}

#[tokio::test]
async fn a_handoff_is_accepted() {
    let (client, _store, _dir) = Client::new().await;
    let created = client.post("/api/projects", json!({"name": "atlas"})).await;
    let project_id = body_json(created).await["id"].as_str().unwrap().to_string();

    let handoff = client
        .post(
            &format!("/api/projects/{project_id}/handoffs"),
            json!({"from_agent": "alpha", "to_agent": "beta", "summary": "your turn"}),
        )
        .await;
    assert_eq!(handoff.status(), StatusCode::CREATED);
    let body = body_json(handoff).await;
    let handoff_id = body["id"].as_str().unwrap().to_string();
    assert_eq!(body["state"], json!("pending"));

    let accepted = client
        .post(
            &format!("/api/projects/{project_id}/handoffs/{handoff_id}/accept"),
            json!({}),
        )
        .await;
    assert_eq!(accepted.status(), StatusCode::OK);
}

#[tokio::test]
async fn a_claim_takes_evidence() {
    let (client, _store, _dir) = Client::new().await;
    let created = client.post("/api/projects", json!({"name": "atlas"})).await;
    let project_id = body_json(created).await["id"].as_str().unwrap().to_string();

    let claim = client
        .post(
            &format!("/api/projects/{project_id}/epistemics/claims"),
            json!({"claim": "the build is reproducible"}),
        )
        .await;
    assert_eq!(claim.status(), StatusCode::CREATED);
    let body = body_json(claim).await;
    let claim_id = body["id"].as_str().unwrap().to_string();
    assert_eq!(body["state"], json!("asserted"));

    let evidence = client
        .post(
            &format!("/api/projects/{project_id}/epistemics/claims/{claim_id}/evidence"),
            json!({"kind": "test-report", "detail": {"passed": 12}}),
        )
        .await;
    assert_eq!(evidence.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn a_conflict_is_detected_and_resolved() {
    let (client, _store, _dir) = Client::new().await;
    let created = client.post("/api/projects", json!({"name": "atlas"})).await;
    let project_id = body_json(created).await["id"].as_str().unwrap().to_string();

    let conflict = client
        .post(
            &format!("/api/projects/{project_id}/conflicts"),
            json!({"kind": "edit", "subject": "the-schema"}),
        )
        .await;
    assert_eq!(conflict.status(), StatusCode::CREATED);
    let body = body_json(conflict).await;
    let conflict_id = body["id"].as_str().unwrap().to_string();

    let detected = client
        .post(
            &format!("/api/projects/{project_id}/conflicts/detect"),
            json!({}),
        )
        .await;
    assert_eq!(detected.status(), StatusCode::OK);

    let resolved = client
        .post(
            &format!("/api/projects/{project_id}/conflicts/resolve"),
            json!({"conflict_id": conflict_id, "resolution": "the-schema was rewritten"}),
        )
        .await;
    assert_eq!(resolved.status(), StatusCode::OK);
}

#[tokio::test]
async fn a_checkpoint_is_created_and_restored() {
    let (client, _store, _dir) = Client::new().await;
    let created = client.post("/api/projects", json!({"name": "atlas"})).await;
    let project_id = body_json(created).await["id"].as_str().unwrap().to_string();

    let checkpoint = client
        .post(
            &format!("/api/projects/{project_id}/checkpoints"),
            json!({"label": "before the refactor", "state": {"files": 3}}),
        )
        .await;
    assert_eq!(checkpoint.status(), StatusCode::CREATED);
    let body = body_json(checkpoint).await;
    let checkpoint_id = body["id"].as_str().unwrap().to_string();

    let restored = client
        .post(
            &format!("/api/projects/{project_id}/checkpoints/{checkpoint_id}/restore"),
            json!({}),
        )
        .await;
    assert_eq!(restored.status(), StatusCode::OK);
}

#[tokio::test]
async fn a_goal_is_created_and_the_phase_advances() {
    let (client, _store, _dir) = Client::new().await;
    let created = client.post("/api/projects", json!({"name": "atlas"})).await;
    let project_id = body_json(created).await["id"].as_str().unwrap().to_string();

    let goal = client
        .post(
            &format!("/api/projects/{project_id}/goals"),
            json!({"title": "ship it"}),
        )
        .await;
    assert_eq!(goal.status(), StatusCode::CREATED);
    let goal_id = body_json(goal).await["id"].as_str().unwrap().to_string();

    let subgoal = client
        .post(
            &format!("/api/projects/{project_id}/goals/{goal_id}/subgoals"),
            json!({"title": "write the docs"}),
        )
        .await;
    assert_eq!(subgoal.status(), StatusCode::CREATED);

    let phase = client
        .post(
            &format!("/api/projects/{project_id}/phase"),
            json!({"phase": "building"}),
        )
        .await;
    assert_eq!(phase.status(), StatusCode::OK);
    let body = body_json(phase).await;
    assert_eq!(body["phase"], json!("building"));

    // The completion check fails closed while a goal is unfinished.
    let check = client
        .post(
            &format!("/api/projects/{project_id}/completion-check"),
            json!({}),
        )
        .await;
    let body = body_json(check).await;
    assert_eq!(body["complete"], json!(false));
    assert_eq!(body["goals"]["total"], json!(2));
}

#[tokio::test]
async fn a_project_is_archived_and_restored() {
    let (client, _store, _dir) = Client::new().await;
    let created = client.post("/api/projects", json!({"name": "atlas"})).await;
    let project_id = body_json(created).await["id"].as_str().unwrap().to_string();

    let archived = client
        .post(&format!("/api/projects/{project_id}/archive"), json!({}))
        .await;
    assert_eq!(archived.status(), StatusCode::OK);
    let body = body_json(archived).await;
    assert_eq!(body["archived"], json!(true));

    let restored = client
        .post(&format!("/api/projects/{project_id}/restore"), json!({}))
        .await;
    assert_eq!(restored.status(), StatusCode::OK);
    let body = body_json(restored).await;
    assert_eq!(body["archived"], json!(false));
}

#[tokio::test]
async fn a_trajectory_records_and_replays_steps() {
    let (client, _store, _dir) = Client::new().await;
    let created = client.post("/api/projects", json!({"name": "atlas"})).await;
    let project_id = body_json(created).await["id"].as_str().unwrap().to_string();
    let goal = client
        .post(
            &format!("/api/projects/{project_id}/goals"),
            json!({"title": "ship it"}),
        )
        .await;
    let goal_id = body_json(goal).await["id"].as_str().unwrap().to_string();

    for index in 0..3 {
        let step = client
            .post(
                &format!("/api/projects/{project_id}/trajectories/{goal_id}/step"),
                json!({"note": format!("step {index}")}),
            )
            .await;
        assert_eq!(step.status(), StatusCode::CREATED);
    }

    let trajectory = client
        .get(&format!(
            "/api/projects/{project_id}/trajectories/{goal_id}"
        ))
        .await;
    let body = body_json(trajectory).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 3);

    let replayed = client
        .post(
            &format!("/api/projects/{project_id}/trajectories/{goal_id}/replay"),
            json!({}),
        )
        .await;
    let body = body_json(replayed).await;
    assert_eq!(body["steps"], json!(3));
    assert_eq!(body["replayable"], json!(true));
}
