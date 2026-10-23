//! End-to-end tests for the recursive agent harnessing HTTP surface.

use axum::body::{to_bytes, Body};
use axum::http::StatusCode;
use http::Request;
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage::{HarnessLessonRow, HarnessRunRow, HarnessSelectionRow, Store};
use phoenix_tools::ToolRegistry;
use serde_json::Value;
use tempfile::tempdir;
use tower::ServiceExt;

/// A client over the API.
struct Client {
    app: axum::Router,
}

impl Client {
    async fn new() -> (Self, Store, tempfile::TempDir) {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let registry = ModelRegistry::build(&config.models, &config.providers);
        let models = ModelRouter::new(Vec::new(), registry, None, None);
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = phoenix_api::router(store.clone(), config, models, tools);
        (Self { app }, store, directory)
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        let response = self
            .app
            .clone()
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
            .await
            .unwrap();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, body)
    }
}

async fn seed(store: &Store) {
    store
        .insert_harness_run(&HarnessRunRow {
            id: "run-1".to_string(),
            task_id: "legal/task-1".to_string(),
            domain: "legal".to_string(),
            mode: "agg".to_string(),
            k: 2,
            namespace: "demo-phoenix-agg2".to_string(),
            status: "ok".to_string(),
            ledger_json: Some("{\"R\":8,\"P\":6}".to_string()),
            record_json: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        })
        .await
        .unwrap();
    store
        .insert_harness_selection(&HarnessSelectionRow {
            id: "sel-1".to_string(),
            run_id: "run-1".to_string(),
            task_id: "legal/task-1".to_string(),
            mode: "agg".to_string(),
            chosen_label: "agg1".to_string(),
            chosen_run_id: "demo/agg1".to_string(),
            chosen_is_base: false,
            why: "the complete review names every requested section".to_string(),
            experience_json: Some(
                "{\"cue\":\"when a review must cover every section\"}".to_string(),
            ),
            record_json: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        })
        .await
        .unwrap();
    store
        .insert_harness_lesson(&HarnessLessonRow {
            id: "lesson-1".to_string(),
            domain: "legal".to_string(),
            mode: "agg".to_string(),
            task_id: "legal/task-1".to_string(),
            cue: "when a review must cover every requested section".to_string(),
            lesson: "ship a skill for the review and name it in the always-on text".to_string(),
            evidence:
                "the rollout produced a complete review where the base produced a partial one"
                    .to_string(),
            confidence: "high: the contrast is in every run".to_string(),
            harness_json: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn the_config_route_reports_the_budget_identity() {
    let (client, _store, _dir) = Client::new().await;
    let (status, body) = client.get("/api/harness/config").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["budget"]["rollouts_per_mode"], "4k");
    assert_eq!(body["budget"]["sessions_per_mode"], "3k");
    assert!(body["harness"]["k"].is_number());
}

#[tokio::test]
async fn the_runs_route_lists_the_recorded_runs() {
    let (client, store, _dir) = Client::new().await;
    seed(&store).await;
    let (status, body) = client.get("/api/harness/runs").await;
    assert_eq!(status, StatusCode::OK);
    let runs = body["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["id"], "run-1");
    assert_eq!(runs[0]["task_id"], "legal/task-1");
    assert_eq!(runs[0]["ledger"]["R"], 8);
}

#[tokio::test]
async fn one_run_and_its_selection_are_readable() {
    let (client, store, _dir) = Client::new().await;
    seed(&store).await;

    let (status, body) = client.get("/api/harness/runs/run-1").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["mode"], "agg");
    assert_eq!(body["k"], 2);

    let (status, body) = client.get("/api/harness/runs/run-1/selections").await;
    assert_eq!(status, StatusCode::OK);
    let selections = body["selections"].as_array().unwrap();
    assert_eq!(selections.len(), 1);
    assert_eq!(selections[0]["chosen_label"], "agg1");
    assert_eq!(selections[0]["chosen_is_base"], false);
    assert!(selections[0]["why"]
        .as_str()
        .unwrap()
        .contains("complete review"));
}

#[tokio::test]
async fn a_missing_run_is_a_404() {
    let (client, _store, _dir) = Client::new().await;
    let (status, _body) = client.get("/api/harness/runs/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_lesson_travels_with_its_evidence() {
    let (client, store, _dir) = Client::new().await;
    seed(&store).await;
    let (status, body) = client
        .get("/api/harness/lessons?domain=legal&mode=agg")
        .await;
    assert_eq!(status, StatusCode::OK);
    let lessons = body["lessons"].as_array().unwrap();
    assert_eq!(lessons.len(), 1);
    assert_eq!(
        lessons[0]["cue"],
        "when a review must cover every requested section"
    );
    assert!(lessons[0]["evidence"]
        .as_str()
        .unwrap()
        .contains("complete review"));
    assert_eq!(
        lessons[0]["confidence"],
        "high: the contrast is in every run"
    );
}
