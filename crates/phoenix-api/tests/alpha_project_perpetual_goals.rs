use axum::body::{to_bytes, Body};
use http::{Method, Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage::Store;
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tempfile::tempdir;
use tower::ServiceExt;

async fn request(
    app: &axum::Router,
    method: Method,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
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
async fn perpetual_goal_matches_alpha_contract_and_is_durably_journalled() {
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
    let repositories = SurrealRepositories::open_in_memory("alpha-project-perpetual-api-test")
        .await
        .unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            capability_ledger: Some(repositories.capability_ledger.clone()),
            project_repository: Some(repositories.projects.clone()),
            ..Default::default()
        },
    );

    let (status, project) = request(
        &app,
        Method::POST,
        "/api/projects",
        json!({"name": "Autonomy contract test", "description": "Test goal persistence"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let project_id = project["id"].as_str().unwrap();

    let (status, goal) = request(
        &app,
        Method::POST,
        &format!("/api/projects/{project_id}/perpetual/goals"),
        json!({"title": "Maintain the system", "description": "Keep it healthy", "priority": 3}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(goal["goal_id"].as_str().is_some());
    assert_eq!(goal["title"], "Maintain the system");
    assert_eq!(goal["description"], "Keep it healthy");
    assert_eq!(goal["priority"], 3);
    assert_eq!(goal["status"], "active");
    assert_eq!(goal["progress_percent"], 0.0);
    assert_eq!(goal["subtasks"], json!([]));
    assert!(goal["created_at"].as_str().is_some());
    assert!(goal["updated_at"].as_str().is_some());

    let (status, daemon) = request(
        &app,
        Method::GET,
        &format!("/api/projects/{project_id}/perpetual/status"),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(daemon["telemetry"]["state"], "stopped");
    assert_eq!(daemon["active_goal"]["goal_id"], goal["goal_id"]);
    assert_eq!(daemon["all_goals"].as_array().unwrap().len(), 2);
    assert_eq!(daemon["tasks"], json!([]));
    assert_eq!(daemon["continuous_supervision"], false);
    assert_eq!(daemon["telemetry"]["uptime_seconds"], 0.0);
    assert_eq!(daemon["telemetry"]["last_heartbeat_at"], Value::Null);

    let (status, project_goal) = request(
        &app,
        Method::POST,
        &format!("/api/projects/{project_id}/goals"),
        json!({"title": "Review project reliability", "description": "Inspect open reliability work"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, discovered) = request(
        &app,
        Method::POST,
        &format!("/api/projects/{project_id}/perpetual/discover"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(discovered["discovered_count"], 1);
    assert_ne!(discovered["tasks"][0]["task_id"], project_goal["id"]);
    assert_eq!(discovered["tasks"][0]["source_goal_id"], project_goal["id"]);
    assert_eq!(discovered["tasks"][0]["source"], "project_goal");
    assert_eq!(discovered["tasks"][0]["priority"], 5);
    assert_eq!(discovered["tasks"][0]["status"], "discovered");
    let (status, after_discovery) = request(
        &app,
        Method::GET,
        &format!("/api/projects/{project_id}/perpetual/status"),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after_discovery["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(after_discovery["tasks"][0]["source_goal_id"], project_goal["id"]);
    assert!(after_discovery["active_goal"]["subtasks"]
        .as_array()
        .unwrap()
        .contains(&discovered["tasks"][0]["task_id"]));
    let (status, duplicate_scan) = request(
        &app,
        Method::POST,
        &format!("/api/projects/{project_id}/perpetual/discover"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(duplicate_scan["discovered_count"], 0);

    let (status, invalid_start) = request(
        &app,
        Method::POST,
        &format!("/api/projects/{project_id}/perpetual/start"),
        json!({"interval_seconds": "900"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, custom_start) = request(
        &app,
        Method::POST,
        &format!("/api/projects/{project_id}/perpetual/start"),
        json!({"interval_seconds": 120, "goals": ["Preserve the existing default", "Track verified progress"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(custom_start["body"]["goals"].as_array().unwrap().len(), 4);
    assert_eq!(custom_start["body"]["active_goal_id"], custom_start["body"]["goals"][3]["goal_id"]);
    assert_eq!(custom_start["body"]["interval_seconds"], 120);

    let (status, _) = request(
        &app,
        Method::POST,
        &format!("/api/projects/{project_id}/perpetual/start"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, heartbeat) = request(
        &app,
        Method::POST,
        &format!("/api/projects/{project_id}/perpetual/heartbeat"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(heartbeat["heartbeat"], 2);
    assert_eq!(heartbeat["state"], "running");
    assert_eq!(heartbeat["task_executor_available"], false);
    assert!(heartbeat["execution_note"].as_str().is_some());

    let (status, stopped) = request(
        &app,
        Method::POST,
        &format!("/api/projects/{project_id}/perpetual/stop"),
        json!({"reason": "operator test"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stopped["body"]["stop_reason"], "operator test");

    let (status, rejected) = request(
        &app,
        Method::POST,
        &format!("/api/projects/{project_id}/perpetual/goals"),
        json!({"title": "x", "priority": 11}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(rejected["error"].as_str().is_some());

    let (status, goals) = request(
        &app,
        Method::GET,
        &format!("/api/projects/{project_id}/perpetual/goals"),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let stored_goal = goals["goals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|stored| stored["goal_id"] == goal["goal_id"])
        .unwrap();
    assert_eq!(stored_goal["description"], "Keep it healthy");

    let (status, rejected_avo) = request(
        &app,
        Method::POST,
        &format!("/api/projects/{project_id}/avo/iterate"),
        json!({"hypothesis": "A measured candidate"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(rejected_avo["error"].as_str().is_some());

    let (status, avo_attempt) = request(
        &app,
        Method::POST,
        &format!("/api/projects/{project_id}/avo/iterate"),
        json!({
            "hypothesis": "Improve measured quality",
            "modification": "Candidate description",
            "correctness": true,
            "performance_score": 0.8,
            "quality_score": 0.9
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(avo_attempt["committed"], true);
    assert_eq!(avo_attempt["composite_score"], 0.92);
    assert_eq!(avo_attempt["evaluation_executor_available"], false);
    assert!(avo_attempt["version_id"].as_str().is_some());
    let (status, avo_lineage) = request(
        &app,
        Method::GET,
        &format!("/api/projects/{project_id}/avo/lineage"),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(avo_lineage["versions"].as_array().unwrap().len(), 1);
    assert_eq!(avo_lineage["head_id"], avo_attempt["version_id"]);
    assert_eq!(avo_lineage["pareto_frontier"].as_array().unwrap().len(), 1);

    let (status, _) = request(
        &app,
        Method::POST,
        "/api/projects/project-that-does-not-exist/perpetual/goals",
        json!({"title": "Do not create an orphan"}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
