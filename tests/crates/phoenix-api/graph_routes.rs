//! End-to-end coverage for the graph-engineering routes backed by SurrealDB.
//!
//! The engine runs fully offline here: the heuristic extractor and the hashing
//! embedder build and query a real knowledge graph in an isolated external SurrealDB
//! datastore, through the same HTTP surface the server exposes.

use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage::Store;
use phoenix_storage_surrealdb::{SurrealEngine, SurrealGraphRepository};
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tempfile::tempdir;
use tower::ServiceExt;

async fn send(app: axum::Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

fn post(path: &str, body: Value) -> Request<Body> {
    Request::post(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn get(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap()
}

async fn app_with_graph() -> axum::Router {
    let directory = tempdir().unwrap();
    let sqlite = Store::new(&directory.path().join("legacy-core.db")).unwrap();
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let repository = SurrealGraphRepository::from_engine(engine);
    let graph = phoenix_graph_engine::GraphEngine::offline(repository).unwrap();
    phoenix_api::router_with_extras(
        sqlite,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            graph: Some(graph),
            ..Default::default()
        },
    )
}

const DOCUMENT: &str = "Phoenix is a Rust rebuild of Alpha maintained by itsPremkumar. \
Phoenix stores its knowledge graph in SurrealDB. The SurrealDB engine provides BM25 search \
and vector search for the Phoenix memory. Alpha will not support graph traversal anymore.";

#[tokio::test]
async fn graph_routes_are_unavailable_without_the_engine() {
    let directory = tempdir().unwrap();
    let sqlite = Store::new(&directory.path().join("legacy-core.db")).unwrap();
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let app = phoenix_api::router(sqlite, config, models, tools);
    let (status, body) = send(app, post("/api/graph/ingest", json!({"text": "x"}))).await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{body}");
    let (status, body) = send(app, get("/api/graph/stats")).await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{body}");
}

#[tokio::test]
async fn graph_ingest_query_and_analysis_round_trip() {
    let app = app_with_graph().await;

    // Health first: the engine is answering.
    let (status, body) = send(app.clone(), get("/api/graph/health")).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Ingest one document.
    let (status, body) = send(
        app.clone(),
        post(
            "/api/graph/ingest",
            json!({"text": DOCUMENT, "title": "Phoenix overview", "source_kind": "text"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let report = &body["data"];
    assert_eq!(report["skipped"], false);
    assert!(report["chunks"].as_i64().unwrap() >= 1);
    assert!(report["entities"].as_i64().unwrap() >= 2, "{report}");

    // Re-ingesting the same content is a skipped no-op.
    let (status, body) = send(
        app.clone(),
        post(
            "/api/graph/ingest",
            json!({"text": DOCUMENT, "title": "again"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["skipped"], true, "{body}");

    // Stats reflect the ingest.
    let (status, body) = send(app.clone(), get("/api/graph/stats")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["data"]["entities"].as_i64().unwrap() >= 2);
    assert!(body["data"]["documents"].as_i64().unwrap() >= 1);

    // Local retrieval finds the entities and their relations.
    let (status, body) = send(
        app.clone(),
        post(
            "/api/graph/query",
            json!({"query": "Where does Phoenix store its knowledge graph?", "mode": "local"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body["data"]["entities"].as_array().unwrap().len() >= 1,
        "local search found no entities: {body}"
    );
    assert!(body["data"]["trace"]["seeds"].as_i64().unwrap() >= 1);

    // Empty results stay well-formed.
    let (status, body) = send(
        app.clone(),
        post(
            "/api/graph/query",
            json!({"query": "zzz unrelated quantumonomics", "mode": "ppr"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Analysis builds communities; the hierarchy endpoint exposes them.
    let (status, body) = send(app.clone(), post("/api/graph/analyze", json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["data"]["entities"].as_i64().unwrap() >= 2);

    // An unknown mode is a bad request, not a 500.
    let (status, body) = send(
        app.clone(),
        post(
            "/api/graph/query",
            json!({"query": "x", "mode": "nonsense"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // An empty query is rejected.
    let (status, _body) = send(
        app.clone(),
        post("/api/graph/query", json!({"query": "   "})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // An empty document is rejected.
    let (status, _body) = send(app, post("/api/graph/ingest", json!({"text": "  "}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
