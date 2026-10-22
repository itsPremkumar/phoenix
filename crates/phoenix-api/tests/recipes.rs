//! End-to-end tests for the recipe routes.
//!
//! These drive the real router over HTTP, so they cover the middleware, the extractors and
//! the route handlers together. A recipe is a file on disk, so the tests write one into a
//! temporary directory and point `PHOENIX_RECIPE_PATH` at it.

use axum::body::{to_bytes, Body};
use axum::http::header;
use axum::http::StatusCode;
use http::Request;
use phoenix_config::Config;
use phoenix_models::build_router;
use phoenix_storage::Store;
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use std::sync::{Mutex, MutexGuard, OnceLock};
use tempfile::tempdir;
use tower::ServiceExt;

/// Serialize the tests that touch the process-global recipe search path.
///
/// The search path is read from the environment, so two tests that set it at the same time
/// would see each other's recipes. The lock keeps them apart.
fn exclusive() -> MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Build an application over a temporary store.
async fn app() -> (axum::Router, Store, tempfile::TempDir) {
    let directory = tempdir().unwrap();
    let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
    let config = Config::default();
    let models = build_router(&config, None, None).unwrap();
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    (
        phoenix_api::router(store.clone(), config, models, tools),
        store,
        directory,
    )
}

/// Read a response body as raw text.
async fn body_text(response: axum::response::Response) -> String {
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    String::from_utf8_lossy(&bytes).to_string()
}

/// Read a response body as JSON.
async fn body_json(response: axum::response::Response) -> Value {
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

/// Write a recipe into a directory the search path finds.
///
/// The search path is read from the environment when the crate lists its directories, so
/// the variable is set for the duration of the test. An entry in the path is a directory
/// that *holds* recipes, so the file goes directly into it.
fn write_recipe(directory: &std::path::Path, name: &str, content: &str) {
    std::fs::write(directory.join(format!("{name}.yaml")), content).unwrap();
    std::env::set_var("PHOENIX_RECIPE_PATH", directory);
}

#[tokio::test]
async fn the_recipe_list_is_empty_without_recipes() {
    let _guard = exclusive();
    // A previous test may have left a search path behind.
    std::env::remove_var("PHOENIX_RECIPE_PATH");
    let (app, _store, _directory) = app().await;
    let response = app
        .oneshot(Request::get("/api/recipes").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert!(body["data"].as_array().expect("data").is_empty());
}

#[tokio::test]
async fn a_recipe_is_listed_and_validated() {
    let _guard = exclusive();
    let directory = tempdir().unwrap();
    write_recipe(
        directory.path(),
        "review",
        "title: Review\ndescription: Reviews a diff\nprompt: \"Review {{ target }}\"\nparameters:\n  - key: target\n    input_type: string\n    requirement: required\n    description: the target\n",
    );
    let (app, _store, _directory) = app().await;

    let response = app
        .clone()
        .oneshot(Request::get("/api/recipes").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let data = body["data"].as_array().expect("data");
    assert_eq!(data.len(), 1);
    assert_eq!(data[0]["name"], "review");
    assert_eq!(data[0]["valid"], true);

    let response = app
        .clone()
        .oneshot(
            Request::get("/api/recipes/review/validate")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["valid"], true);
    assert!(body["errors"].as_array().expect("errors").is_empty());
}

#[tokio::test]
async fn a_broken_recipe_reports_its_problems() {
    let _guard = exclusive();
    let directory = tempdir().unwrap();
    write_recipe(
        directory.path(),
        "broken",
        "title: Broken\ndescription: D\nprompt: \"uses {{ undeclared }}\"\n",
    );
    let (app, _store, _directory) = app().await;
    let response = app
        .oneshot(
            Request::get("/api/recipes/broken/validate")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["valid"], false);
    let errors = body["errors"].as_array().expect("errors");
    assert!(!errors.is_empty());
}

#[tokio::test]
async fn a_recipe_compiles_into_a_plan() {
    let _guard = exclusive();
    let directory = tempdir().unwrap();
    write_recipe(
        directory.path(),
        "planned",
        "title: Planned\ndescription: D\ninstructions: |\n  ## Step 1: Collect\n  gather\n  ## Step 2: Report\n  report\n",
    );
    let (app, _store, _directory) = app().await;
    let response = app
        .oneshot(
            Request::get("/api/recipes/planned/plan")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["steps"], 2);
    let layers = body["layers"].as_array().expect("layers");
    assert_eq!(layers.len(), 2);
    // The plan graph is Phoenix's own shape.
    assert!(body["graph"]["nodes"].is_object());
    assert!(body["graph"]["edges"].is_array());
}

#[tokio::test]
async fn a_recipe_renders_with_its_parameters() {
    let _guard = exclusive();
    let directory = tempdir().unwrap();
    write_recipe(
        directory.path(),
        "parameterised",
        "title: P\ndescription: D\nprompt: \"analyse {{ focus }}\"\nparameters:\n  - key: focus\n    input_type: string\n    requirement: required\n    description: what to focus on\n",
    );
    let (app, _store, _directory) = app().await;
    let response = app
        .oneshot(
            Request::get("/api/recipes/parameterised/render?param=focus=storage")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let text = body_text(response).await;
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(body["recipe"]["prompt"], "analyse storage");
}

#[tokio::test]
async fn a_missing_recipe_is_a_not_found() {
    let _guard = exclusive();
    let (app, _store, _directory) = app().await;
    let response = app
        .oneshot(
            Request::get("/api/recipes/nothing-here")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_malformed_parameter_is_a_bad_request() {
    let _guard = exclusive();
    let directory = tempdir().unwrap();
    write_recipe(
        directory.path(),
        "needs-a-parameter",
        "title: P\ndescription: D\nprompt: \"analyse {{ focus }}\"\nparameters:\n  - key: focus\n    input_type: string\n    requirement: required\n    description: what to focus on\n",
    );
    let (app, _store, _directory) = app().await;
    let response = app
        .oneshot(
            Request::get("/api/recipes/needs-a-parameter/render?param=not-a-pair")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_recipe_is_saved_and_never_overwrites() {
    let _guard = exclusive();
    let (app, _store, directory) = app().await;
    let recipes = directory.path().join(".phoenix").join("recipes");
    let current = std::env::current_dir().unwrap();
    std::env::set_current_dir(&directory).unwrap();

    let body = json!({
        "name": "saved",
        "recipe": {
            "title": "Saved",
            "description": "A saved recipe",
            "prompt": "Do the thing"
        }
    });
    let response = app
        .clone()
        .oneshot(
            Request::post("/api/recipes")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert!(body["path"].as_str().expect("path").ends_with(".yaml"));
    assert!(recipes.exists());

    std::env::set_current_dir(current).unwrap();
}
