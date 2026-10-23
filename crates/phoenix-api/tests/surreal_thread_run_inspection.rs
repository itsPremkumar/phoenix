use axum::body::{Body, to_bytes};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_core::{EventId, RunId, RunState, ThreadId};
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage::{ConversationRepository, EventRow, RunRepository, Store};
use phoenix_storage_surrealdb::{
    SurrealConversationRepository, SurrealCoreStore, SurrealEngine, SurrealRunRepository,
};
use phoenix_tools::ToolRegistry;
use serde_json::Value;
use tempfile::tempdir;
use tower::ServiceExt;

async fn get_json(app: axum::Router, path: String) -> (StatusCode, Value) {
    let response = app
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn thread_run_inspection_routes_read_the_injected_surreal_run_repository() {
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

    let engine = SurrealEngine::open_in_memory().await.unwrap();
    let core = SurrealCoreStore::new(engine);
    let conversations = SurrealConversationRepository::new(core.clone(), "local-user");
    let runs = SurrealRunRepository::new(core, "local-user");
    let thread_id = ThreadId::new();
    let run_id = RunId::new();
    conversations
        .create_thread(thread_id, Some("run inspection"), None)
        .await
        .unwrap();
    runs.create_run_with_parent(run_id, thread_id, "inspect this run", None)
        .await
        .unwrap();
    for state in [RunState::Planning, RunState::Ready, RunState::Running] {
        runs.transition_state(run_id, state, None).await.unwrap();
    }
    runs.complete_run_with_output(run_id, "Surreal run output")
        .await
        .unwrap();
    for (kind, payload) in [
        (
            "task.evidence.recorded",
            r#"{"evidence":"Surreal evidence"}"#,
        ),
        ("turn.diff", r#"{"files_changed":1}"#),
    ] {
        runs.append_event(&EventRow {
            id: EventId::new().to_string(),
            run_id: run_id.to_string(),
            seq: -1,
            kind: kind.into(),
            severity: "info".into(),
            message: "fixture event".into(),
            payload: payload.into(),
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .await
        .unwrap();
    }

    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            conversation_repository: Some(std::sync::Arc::new(conversations)),
            run_repository: Some(std::sync::Arc::new(runs)),
            ..Default::default()
        },
    );
    assert!(sqlite.get_run(run_id).await.unwrap().is_none());
    let root = format!("/api/threads/{thread_id}/runs/{run_id}");

    let (status, usage) = get_json(app.clone(), format!("{root}/usage")).await;
    assert_eq!(status, StatusCode::OK, "{usage}");
    assert_eq!(usage["run_id"], run_id.to_string());

    let (status, summary) = get_json(app.clone(), format!("{root}/events/summary")).await;
    assert_eq!(status, StatusCode::OK, "{summary}");
    assert_eq!(summary["events"], 6);
    assert_eq!(summary["kinds"]["task.evidence.recorded"], 1);

    let (status, verification) = get_json(app.clone(), format!("{root}/verification")).await;
    assert_eq!(status, StatusCode::OK, "{verification}");
    assert_eq!(verification["evidence"], 1);

    let (status, changes) = get_json(app.clone(), format!("{root}/workspace-changes")).await;
    assert_eq!(status, StatusCode::OK, "{changes}");
    assert_eq!(changes["changes"], 1);

    let (status, joined) = get_json(app.clone(), format!("{root}/join")).await;
    assert_eq!(status, StatusCode::OK, "{joined}");
    assert_eq!(joined["state"], "completed");
    assert_eq!(joined["output"], "Surreal run output");

    let response = app
        .oneshot(
            Request::post(format!("{root}/verification/recheck"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let rechecked: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(rechecked["evidence"], 1);
}
