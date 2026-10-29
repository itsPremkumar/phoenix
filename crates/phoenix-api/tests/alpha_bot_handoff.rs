use axum::body::{to_bytes, Body};
use http::{Method, Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage::{BotRepository, Store};
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tempfile::tempdir;
use tower::ServiceExt;

async fn request(app: &axum::Router, path: &str, body: Value) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(path)
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn bot_handoff_matches_alpha_package_and_persists_to_surreal_ledger() {
    let directory = tempdir().unwrap();
    let sqlite = Store::new(&directory.path().join("sqlite-sentinel.db")).unwrap();
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories = SurrealRepositories::open_in_memory("alpha-bot-handoff-api-test")
        .await
        .unwrap();
    for (name, role) in [("architect", "architect"), ("coder", "engineer")] {
        repositories
            .bots
            .create_bot(
                name,
                None,
                role,
                None,
                None,
                None,
                &[],
                &[],
                &[],
                None,
                1,
                None,
                "test",
            )
            .await
            .unwrap();
    }
    let app = phoenix_api::router_with_extras(
        sqlite,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            capability_ledger: Some(repositories.capability_ledger.clone()),
            bot_repository: Some(repositories.bots.clone()),
            ..Default::default()
        },
    );

    let (status, package) = request(
        &app,
        "/api/bots/handoff",
        json!({
            "task_id": "task-999",
            "from_bot": "architect",
            "to_bot": "coder",
            "objective": "Implement authentication router",
            "context_summary": "Use the approved authentication specification.",
            "artifacts": ["docs/AUTH.md"],
            "acceptance_criteria": ["All tests pass", "Zero lint errors"],
            "handoff_notes": "Report any changed requirements.",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(package["task_id"], "task-999");
    assert_eq!(package["from_bot"], "architect");
    assert_eq!(package["to_bot"], "coder");
    assert_eq!(package["status"], "accepted");
    assert_eq!(package["acceptance_criteria"].as_array().unwrap().len(), 2);
    assert!(package["handoff_id"].as_str().is_some());
    assert!(package["created_at"].as_str().is_some());

    let (status, _) = request(
        &app,
        "/api/bots/handoff",
        json!({
            "task_id": "task-missing-recipient",
            "from_bot": "architect",
            "to_bot": "unknown",
            "objective": "This must be refused",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn work_discovery_ranks_active_bot_profiles_and_keeps_legacy_shape() {
    let directory = tempdir().unwrap();
    let sqlite = Store::new(&directory.path().join("sqlite-sentinel.db")).unwrap();
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories = SurrealRepositories::open_in_memory("alpha-work-discovery-api-test")
        .await
        .unwrap();
    let bot = repositories
        .bots
        .create_bot(
            "coder",
            Some("Code specialist"),
            "engineer",
            None,
            None,
            Some("engineering"),
            &["rust".into()],
            &[],
            &["rust".into(), "testing".into()],
            None,
            1,
            Some(&json!({
                "avatar": "coder.png",
                "reputation_score": 0.8,
                "responsibilities": ["backend api"],
            })),
            "test",
        )
        .await
        .unwrap();
    let archived = repositories
        .bots
        .create_bot(
            "retired-coder",
            None,
            "engineer",
            None,
            None,
            Some("engineering"),
            &["rust".into()],
            &[],
            &["testing".into()],
            None,
            1,
            None,
            "test",
        )
        .await
        .unwrap();
    repositories
        .bots
        .archive_bot(&archived.id, "test profile", "test")
        .await
        .unwrap();

    let app = phoenix_api::router_with_extras(
        sqlite,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            bot_repository: Some(repositories.bots.clone()),
            ..Default::default()
        },
    );
    let (status, result) = request(
        &app,
        "/api/bots/work-discovery/match",
        json!({
            "task_description": "Build the Rust backend API",
            "required_skills": ["rust", "testing"],
            "required_department": "engineering",
            "limit": 5,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["count"], 1);
    assert_eq!(result["matches"][0]["bot_id"], bot.id);
    assert_eq!(result["matches"][0]["bot_name"], "coder");
    assert_eq!(result["matches"][0]["avatar"], "coder.png");
    assert!(result["matches"][0]["match_score"].as_f64().is_some());
    assert!(!result["matches"][0]["reasons"].as_array().unwrap().is_empty());
    assert_eq!(result["data"], result["matches"]);

    let (status, _) = request(
        &app,
        "/api/bots/work-discovery/match",
        json!({"task_description": "ok", "limit": 21}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
