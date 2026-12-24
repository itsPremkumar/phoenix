use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_core::{EventId, RunId, RunState, ThreadId};
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::{ConversationRepository, EventRow, RunRepository};
use phoenix_storage_surrealdb::{
    SurrealConversationRepository, SurrealCoreStore, SurrealEngine, SurrealRunRepository,
};
use phoenix_tools::ToolRegistry;
use serde_json::Value;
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
    let sqlite = phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
        .await
        .unwrap()
        .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let config = Config::default();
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
    let runs = SurrealRunRepository::new(core.clone(), "local-user");
    let thread_id = ThreadId::new();
    let run_id = RunId::new();
    conversations
        .create_thread(thread_id, Some("run inspection"), None)
        .await
        .unwrap();
    runs.create_run_with_parent(run_id, thread_id, "inspect this run", None)
        .await
        .unwrap();
    let active_thread_id = ThreadId::new();
    conversations
        .create_thread(active_thread_id, Some("active run thread"), None)
        .await
        .unwrap();
    let active_run_id = RunId::new();
    runs.create_run_with_parent(active_run_id, active_thread_id, "still running", None)
        .await
        .unwrap();
    for state in [RunState::Planning, RunState::Ready, RunState::Running] {
        runs.transition_state(run_id, state, None).await.unwrap();
    }
    runs.complete_run_with_output(run_id, "Surreal run output")
        .await
        .unwrap();

    let other_conversations = SurrealConversationRepository::new(core.clone(), "other-user");
    let other_runs = SurrealRunRepository::new(core, "other-user");
    let other_thread_id = ThreadId::new();
    other_conversations
        .create_thread(other_thread_id, Some("another owner's thread"), None)
        .await
        .unwrap();
    let other_run_id = RunId::new();
    other_runs
        .create_run_with_parent(other_run_id, other_thread_id, "private run", None)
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
        config.clone(),
        models.clone(),
        tools.clone(),
        Vec::new(),
        phoenix_api::Extras {
            conversation_repository: Some(std::sync::Arc::new(conversations.clone())),
            cross_session_repository: None,
            run_repository: Some(std::sync::Arc::new(runs.clone())),
            ..Default::default()
        },
    );
    assert!(sqlite.get_run(run_id).await.unwrap().is_none());
    let root = format!("/api/threads/{thread_id}/runs/{run_id}");

    let (status, listed) = get_json(app.clone(), format!("/api/threads/{thread_id}/runs")).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(listed["data"].as_array().unwrap().len(), 1);
    assert_eq!(listed["data"][0]["id"], run_id.to_string());
    assert_eq!(listed["data"][0]["output"], "Surreal run output");

    let (status, hidden) =
        get_json(app.clone(), format!("/api/threads/{other_thread_id}/runs")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");

    let (status, active) = get_json(app.clone(), "/api/runs".into()).await;
    assert_eq!(status, StatusCode::OK, "{active}");
    assert_eq!(active["data"].as_array().unwrap().len(), 1);
    assert_eq!(active["data"][0]["id"], active_run_id.to_string());
    assert_eq!(active["data"][0]["state"], "created");

    let partial_app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config.clone(),
        models.clone(),
        tools.clone(),
        Vec::new(),
        phoenix_api::Extras {
            conversation_repository: Some(std::sync::Arc::new(conversations.clone())),
            cross_session_repository: None,
            ..Default::default()
        },
    );
    let (status, unavailable) =
        get_json(partial_app, format!("/api/threads/{thread_id}/runs")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{unavailable}");

    let run_only_app = phoenix_api::router_with_extras(
        sqlite,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            run_repository: Some(std::sync::Arc::new(runs)),
            ..Default::default()
        },
    );
    let (status, active_from_run_only) = get_json(run_only_app.clone(), "/api/runs".into()).await;
    assert_eq!(status, StatusCode::OK, "{active_from_run_only}");
    assert_eq!(active_from_run_only["data"].as_array().unwrap().len(), 1);
    assert_eq!(
        active_from_run_only["data"][0]["id"],
        active_run_id.to_string()
    );

    let (status, unavailable) =
        get_json(run_only_app, format!("/api/threads/{thread_id}/runs")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{unavailable}");

    let (status, usage) = get_json(app.clone(), format!("{root}/usage")).await;
    assert_eq!(status, StatusCode::OK, "{usage}");
    assert_eq!(usage["run_id"], run_id.to_string());

    let (status, summary) = get_json(app.clone(), format!("{root}/events/summary")).await;
    assert_eq!(status, StatusCode::OK, "{summary}");
    assert_eq!(summary["events"], 6);
    assert_eq!(summary["kinds"]["task.evidence.recorded"], 1);

    let (status, event_page) = get_json(
        app.clone(),
        format!("{root}/events?after_seq=0&limit=20&event_types=task.evidence.recorded"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{event_page}");
    assert_eq!(event_page["data"].as_array().unwrap().len(), 1);
    assert_eq!(event_page["data"][0]["kind"], "task.evidence.recorded");
    assert_eq!(
        event_page["data"][0]["event_type"],
        "task.evidence.recorded"
    );
    assert_eq!(event_page["complete"], true);

    let (status, hidden_events) = get_json(
        app.clone(),
        format!("/api/threads/{other_thread_id}/runs/{other_run_id}/events"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{hidden_events}");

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

    let (status, supervision) =
        get_json(app.clone(), format!("/api/runs/{run_id}/supervision")).await;
    assert_eq!(status, StatusCode::OK, "{supervision}");

    let (status, security_audit) = get_json(app.clone(), "/api/security/audit".into()).await;
    assert_eq!(status, StatusCode::OK, "{security_audit}");
    assert_eq!(security_audit["events"]["task.evidence.recorded"], 1);
    assert_eq!(security_audit["events"]["turn.diff"], 1);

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
