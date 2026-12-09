//! Route-level coverage for the backend CRUD gaps recorded in
//! `docs/consolidation/audits/crud-coverage-2026-12-06.md` (commit db1d9a9d):
//! task delete, bot archive, routine get/update, single-skill read and
//! approval revoke/expire.
//!
//! These tests follow the external-store route test pattern: an isolated
//! namespace/database on the configured SurrealDB service, never a local or
//! in-memory datastore. Each test removes its database at the end.

use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use axum::response::Response;
use axum::Router;
use phoenix_core::ApprovalId;
use phoenix_storage_surrealdb::{ApprovalRow, SurrealRepositories};
use serde_json::{json, Value};
use tower::ServiceExt;

async fn external_app() -> (Router, SurrealRepositories, String) {
    use phoenix_storage_surrealdb::config::DatabaseSettings;

    let mut settings = DatabaseSettings::default();
    settings.namespace = "phoenix_test".into();
    settings.database = format!("api_crud_gaps_{}", uuid::Uuid::new_v4().simple());
    if settings.endpoint.is_none() && settings.path.is_none() {
        settings.endpoint = std::env::var("PHOENIX_SURREAL_ENDPOINT").ok();
        if settings.endpoint.is_none() {
            let endpoints = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../config/endpoints.json");
            if let Ok(content) = std::fs::read_to_string(endpoints) {
                let value: Value =
                    serde_json::from_str(&content).expect("endpoints config is valid JSON");
                let host = value["host"].as_str().expect("endpoint host is configured");
                let port = value["surreal"]
                    .as_u64()
                    .expect("SurrealDB port is configured");
                settings.endpoint = Some(format!("ws://{host}:{port}"));
            }
        }
    }
    settings
        .apply_env_overrides()
        .expect("resolve external database settings");
    settings
        .resolve_credentials()
        .expect("resolve database credentials");
    let database = settings.database.clone();
    let surreal = phoenix_storage_surrealdb::SurrealConfig::from_settings(&settings)
        .expect("configured external SurrealDB");
    assert!(
        matches!(
            surreal.endpoint,
            phoenix_storage_surrealdb::config::SurrealEndpoint::Remote { .. }
        ),
        "CRUD gap route tests require the configured external SurrealDB service"
    );
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open(
        &surreal,
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .expect("open isolated external database");
    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let config = phoenix_config::Config::default();
    let models = phoenix_models::build_router(&config, None, None).expect("build the model router");
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).expect("empty tool registry");
    let app = phoenix_api::router_with_extras(
        store,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras::default(),
    );
    (app, repositories, database)
}

async fn request(app: &Router, method: &str, path: &str, body: Option<Value>) -> Response {
    let mut builder = Request::builder().method(method).uri(path);
    let body = if let Some(body) = body {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
        Body::from(body.to_string())
    } else {
        Body::empty()
    };
    app.clone()
        .oneshot(builder.body(body).expect("valid request"))
        .await
        .expect("router responded")
}

async fn json(response: Response) -> Value {
    serde_json::from_slice(
        &to_bytes(response.into_body(), 1024 * 1024)
            .await
            .expect("read body"),
    )
    .expect("JSON body")
}

#[tokio::test]
async fn task_delete_route_is_goal_scoped_and_detaches_without_cascading() {
    let (app, repositories, database) = external_app().await;

    let goal = request(
        &app,
        "POST",
        "/api/goals",
        Some(json!({"title": "delete a task"})),
    )
    .await;
    assert_eq!(goal.status(), StatusCode::CREATED);
    let goal_id = json(goal).await["id"].as_str().unwrap().to_string();

    let task = request(
        &app,
        "POST",
        &format!("/api/goals/{goal_id}/tasks"),
        Some(json!({"title": "doomed task"})),
    )
    .await;
    assert_eq!(task.status(), StatusCode::CREATED);
    let task_id = json(task).await["id"].as_str().unwrap().to_string();

    // A task can only be deleted through the goal that owns it.
    let other_goal = phoenix_core::GoalId::new().to_string();
    let wrong_goal = request(
        &app,
        "DELETE",
        &format!("/api/goals/{other_goal}/tasks/{task_id}"),
        None,
    )
    .await;
    assert_eq!(wrong_goal.status(), StatusCode::NOT_FOUND);

    let deleted = request(
        &app,
        "DELETE",
        &format!("/api/goals/{goal_id}/tasks/{task_id}"),
        None,
    )
    .await;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);

    let parsed: phoenix_core::TaskId = task_id.parse().expect("task id");
    assert!(
        repositories
            .tasks
            .get_task(parsed)
            .await
            .expect("read task")
            .is_none(),
        "the task row must be gone"
    );

    let again = request(
        &app,
        "DELETE",
        &format!("/api/goals/{goal_id}/tasks/{task_id}"),
        None,
    )
    .await;
    assert_eq!(again.status(), StatusCode::NOT_FOUND);

    let invalid = request(
        &app,
        "DELETE",
        &format!("/api/goals/{goal_id}/tasks/not-a-task"),
        None,
    )
    .await;
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);

    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove isolated test database");
}

#[tokio::test]
async fn bot_archive_route_archives_without_removing_the_delete_route() {
    let (app, repositories, database) = external_app().await;

    let created = request(
        &app,
        "POST",
        "/api/bots",
        Some(json!({"name": "archive-worker", "role": "general"})),
    )
    .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let bot_id = json(created).await["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let archived = request(
        &app,
        "POST",
        &format!("/api/bots/{bot_id}/archive"),
        Some(json!({"reason": "audit cleanup"})),
    )
    .await;
    assert_eq!(archived.status(), StatusCode::OK);
    let archived = json(archived).await;
    assert_eq!(archived["archived"], true);
    assert_eq!(archived["data"]["state"], "archived");

    let read = request(&app, "GET", &format!("/api/bots/{bot_id}"), None).await;
    assert_eq!(read.status(), StatusCode::OK);
    assert_eq!(json(read).await["data"]["state"], "archived");

    let missing = request(
        &app,
        "POST",
        "/api/bots/no-such-bot/archive",
        Some(json!({})),
    )
    .await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    // Archive is additive: the hard-delete route still works.
    let deleted = request(&app, "DELETE", &format!("/api/bots/{bot_id}"), None).await;
    assert_eq!(deleted.status(), StatusCode::OK);
    let gone = request(&app, "GET", &format!("/api/bots/{bot_id}"), None).await;
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);

    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove isolated test database");
}

#[tokio::test]
async fn routine_get_and_update_routes_round_trip() {
    let (app, repositories, database) = external_app().await;

    let bot = request(
        &app,
        "POST",
        "/api/bots",
        Some(json!({"name": "routine-worker", "role": "general"})),
    )
    .await;
    assert_eq!(bot.status(), StatusCode::CREATED);
    let bot_name = json(bot).await["data"]["name"]
        .as_str()
        .unwrap()
        .to_string();

    let created = request(
        &app,
        "POST",
        &format!("/api/bots/{bot_name}/routines"),
        Some(json!({
            "name": "nightly",
            "steps": ["collect"],
            "trigger": {"every_seconds": 60}
        })),
    )
    .await;
    assert_eq!(created.status(), StatusCode::CREATED);

    let read = request(
        &app,
        "GET",
        &format!("/api/bots/{bot_name}/routines/nightly"),
        None,
    )
    .await;
    assert_eq!(read.status(), StatusCode::OK);
    let read = json(read).await;
    assert_eq!(read["steps"][0], "collect");
    assert_eq!(read["state"], "active");

    let updated = request(
        &app,
        "PATCH",
        &format!("/api/bots/{bot_name}/routines/nightly"),
        Some(json!({"steps": ["collect", "summarize"], "state": "paused"})),
    )
    .await;
    assert_eq!(updated.status(), StatusCode::OK);
    let updated = json(updated).await;
    assert_eq!(updated["steps"].as_array().unwrap().len(), 2);
    assert_eq!(updated["state"], "paused");
    assert!(updated["updated_at"].is_string());

    let reread = request(
        &app,
        "GET",
        &format!("/api/bots/{bot_name}/routines/nightly"),
        None,
    )
    .await;
    assert_eq!(json(reread).await["steps"][1], "summarize");

    let missing = request(
        &app,
        "GET",
        &format!("/api/bots/{bot_name}/routines/missing"),
        None,
    )
    .await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let bad_state = request(
        &app,
        "PATCH",
        &format!("/api/bots/{bot_name}/routines/nightly"),
        Some(json!({"state": "  "})),
    )
    .await;
    assert_eq!(bad_state.status(), StatusCode::BAD_REQUEST);

    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove isolated test database");
}

#[tokio::test]
async fn single_skill_read_route_serves_installed_only_skills() {
    let (app, repositories, database) = external_app().await;

    repositories
        .skills
        .register_skill("installed-only", "registered without a file on disk", None)
        .await
        .expect("register skill");

    let read = request(&app, "GET", "/api/skills/installed-only", None).await;
    assert_eq!(read.status(), StatusCode::OK);
    let read = json(read).await;
    assert_eq!(read["name"], "installed-only");
    assert_eq!(read["installed"], true);
    assert_eq!(read["missing"], true);

    let missing = request(&app, "GET", "/api/skills/never-installed", None).await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove isolated test database");
}

fn approval_row(id: &str, state: &str, expires_at: Option<String>) -> ApprovalRow {
    ApprovalRow {
        id: id.to_string(),
        run_id: "run-fixture".into(),
        thread_id: None,
        call_id: Some("call-fixture".into()),
        tool: "fs_write".into(),
        args_json: Some(r#"{"path":"proof.txt"}"#.into()),
        argument_digest: Some("a".repeat(64)),
        risk: "mutating".into(),
        reason: Some("route test".into()),
        state: state.into(),
        decision_scope: None,
        created_at: Some(chrono::Utc::now().to_rfc3339()),
        expires_at,
        decided_at: None,
        actor: None,
        consumed_at: None,
        note: None,
    }
}

#[tokio::test]
async fn approval_revoke_and_expire_routes_map_typed_errors() {
    let (app, repositories, database) = external_app().await;

    let approved = ApprovalId::new().to_string();
    repositories
        .approvals
        .create_approval(&approval_row(&approved, "approved", None))
        .await
        .expect("approved fixture");
    let revoked = request(
        &app,
        "POST",
        &format!("/api/approvals/{approved}/revoke"),
        Some(json!({"reason": "operator withdrew it"})),
    )
    .await;
    assert_eq!(revoked.status(), StatusCode::OK);
    assert_eq!(json(revoked).await["revoked"], true);
    assert_eq!(
        repositories
            .approvals
            .get_approval(&approved)
            .await
            .expect("read approval")
            .expect("approval exists")
            .state,
        "revoked"
    );

    let pending = ApprovalId::new().to_string();
    repositories
        .approvals
        .create_approval(&approval_row(&pending, "pending", None))
        .await
        .expect("pending fixture");
    let not_revocable = request(
        &app,
        "POST",
        &format!("/api/approvals/{pending}/revoke"),
        Some(json!({"reason": "too early"})),
    )
    .await;
    assert_eq!(not_revocable.status(), StatusCode::CONFLICT);
    let empty_reason = request(
        &app,
        "POST",
        &format!("/api/approvals/{pending}/revoke"),
        Some(json!({"reason": "   "})),
    )
    .await;
    assert_eq!(empty_reason.status(), StatusCode::BAD_REQUEST);

    let expired = ApprovalId::new().to_string();
    let past = (chrono::Utc::now() - chrono::Duration::minutes(1)).to_rfc3339();
    repositories
        .approvals
        .create_approval(&approval_row(&expired, "pending", Some(past)))
        .await
        .expect("expired fixture");
    let expire = request(
        &app,
        "POST",
        &format!("/api/approvals/{expired}/expire"),
        None,
    )
    .await;
    assert_eq!(expire.status(), StatusCode::OK);
    assert_eq!(json(expire).await["expired"], true);
    assert_eq!(
        repositories
            .approvals
            .get_approval(&expired)
            .await
            .expect("read approval")
            .expect("approval exists")
            .state,
        "expired"
    );

    let future = ApprovalId::new().to_string();
    let later = (chrono::Utc::now() + chrono::Duration::minutes(5)).to_rfc3339();
    repositories
        .approvals
        .create_approval(&approval_row(&future, "pending", Some(later)))
        .await
        .expect("future fixture");
    let too_early = request(
        &app,
        "POST",
        &format!("/api/approvals/{future}/expire"),
        None,
    )
    .await;
    assert_eq!(too_early.status(), StatusCode::CONFLICT);

    let unknown = ApprovalId::new().to_string();
    let missing = request(
        &app,
        "POST",
        &format!("/api/approvals/{unknown}/revoke"),
        Some(json!({"reason": "nobody home"})),
    )
    .await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    let missing_expire = request(
        &app,
        "POST",
        &format!("/api/approvals/{unknown}/expire"),
        None,
    )
    .await;
    assert_eq!(missing_expire.status(), StatusCode::NOT_FOUND);

    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove isolated test database");
}
