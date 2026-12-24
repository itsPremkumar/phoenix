//! Emergency-stop authority across adapters, and canonical plugin state.
//!
//! These tests run against the isolated external SurrealDB test store opened by
//! [`SurrealRepositories::open_isolated`] (normally through
//! `powershell/tests/Run-IsolatedDbTests.ps1`). There is no embedded engine:
//! without the test service endpoint the tests fail instead of falling back.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_plugins::{FilePluginStateStore, PluginActivation, PluginHost, Registry};
use phoenix_storage_surrealdb::{
    estop::{SCOPE_GLOBAL, SCOPE_OWNER},
    EstopRepository, RunRepository, SurrealEstopRepository, SurrealPluginStateStore,
    SurrealRepositories, LOCAL_OWNER_SCOPE,
};
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tower::ServiceExt;

const API_TOKEN: &str = "estop-authority-test-token";
const GOVERNANCE_NAMESPACE: &str = "/api/plugins/phoenix.governance.core/v1";

async fn isolated_repositories() -> SurrealRepositories {
    SurrealRepositories::open_isolated(LOCAL_OWNER_SCOPE)
        .await
        .expect("the isolated external SurrealDB test store opens")
}

/// The composed API application with the governance plugin mounted exactly as
/// the host mounts it (route contribution through the plugin-route seam, which
/// keeps the API auth middleware around it).
async fn application(
    repositories: &SurrealRepositories,
    estop: Arc<dyn EstopRepository>,
) -> axum::Router {
    let mut config = Config::default();
    config.auth.enabled = true;
    config.server.api_token = Some(phoenix_security::Secret::new(API_TOKEN));
    let models =
        phoenix_models::build_router(&config, None, None).expect("the default model router builds");
    let tools = ToolRegistry::new(&[], true, &[]).expect("an empty tool registry builds");

    let mut host = PluginHost::new();
    let activation = PluginActivation {
        grants: BTreeSet::from([
            "system.governance".to_string(),
            "tools.register".to_string(),
            "services.register".to_string(),
            "routes.register".to_string(),
        ]),
        ..Default::default()
    };
    host.mount(
        vec![Arc::new(phoenix_governance::GovernancePlugin::new(estop))],
        &BTreeMap::from([(
            phoenix_governance::GovernancePlugin::ID.to_string(),
            activation,
        )]),
    )
    .await
    .expect("the governance plugin mounts");

    let mut extras = phoenix_api::Extras {
        identity_repository: Some(repositories.identity.clone()),
        ownership_repository: Some(repositories.ownership.clone()),
        health_repository: Some(repositories.health.clone()),
        estop_repository: Some(repositories.estops.clone()),
        ..Default::default()
    };
    for contribution in host.route_contributions() {
        extras
            .register_plugin_routes(
                phoenix_api::PluginApiRoutes::from_contribution(contribution)
                    .expect("the governance route contribution is valid"),
            )
            .expect("the governance route contribution registers");
    }
    phoenix_api::router_with_extras(
        repositories.store_for_owner(LOCAL_OWNER_SCOPE),
        config,
        models,
        tools,
        host.statuses().to_vec(),
        extras,
    )
}

async fn call(
    app: &axum::Router,
    method: &str,
    path: &str,
    bearer: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(token) = bearer {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let request = match body {
        Some(body) => builder
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("the request builds"),
        None => builder.body(Body::empty()).expect("the request builds"),
    };
    let response = app.clone().oneshot(request).await.expect("the app answers");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("the response body reads");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn seed_thread(repositories: &SurrealRepositories) -> phoenix_core::ThreadId {
    let thread_id = phoenix_core::ThreadId::new();
    repositories
        .store_for_owner(LOCAL_OWNER_SCOPE)
        .create_thread(thread_id, None, None)
        .await
        .expect("the thread is created");
    thread_id
}

async fn request_turn(
    app: &axum::Router,
    thread_id: phoenix_core::ThreadId,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("/api/threads/{thread_id}/runs/wait"),
        Some(API_TOKEN),
        Some(json!({"content": "hello"})),
    )
    .await
}

async fn engage_through_plugin_route(
    app: &axum::Router,
    scope: Option<&str>,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("{GOVERNANCE_NAMESPACE}/estop/engage"),
        Some(API_TOKEN),
        Some(json!({"scope": scope, "reason": "integration test stop"})),
    )
    .await
}

fn assert_turn_refused_by_stop(status: StatusCode, body: &Value) {
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "an engaged stop refuses admission: {body}"
    );
    assert!(
        body["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("emergency stop is holding")),
        "the refusal names the emergency stop: {body}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn estop_engaged_through_governance_plugin_route_blocks_agent_turn() {
    let repositories = isolated_repositories().await;
    let app = application(&repositories, repositories.estops.clone()).await;
    let thread_id = seed_thread(&repositories).await;

    // No anonymous stop toggling: without a credential the API layer refuses
    // the request before the handler runs.
    let (status, _) = call(
        &app,
        "POST",
        &format!("{GOVERNANCE_NAMESPACE}/estop/engage"),
        None,
        Some(json!({"reason": "anonymous attempt"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = engage_through_plugin_route(&app, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["engaged"], true);
    assert_eq!(body["reason"], "integration test stop");

    // Cross-adapter agreement: the plugin route and the API governance route
    // read the same persisted stop.
    let (status, body) = call(&app, "GET", "/api/estop", Some(API_TOKEN), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["scope"], SCOPE_GLOBAL);
    assert_eq!(body["data"]["active"], true);

    let (status, body) = request_turn(&app, thread_id).await;
    assert_turn_refused_by_stop(status, &body);
}

#[tokio::test(flavor = "multi_thread")]
async fn estop_engaged_through_api_governance_route_blocks_agent_turn() {
    let repositories = isolated_repositories().await;
    let app = application(&repositories, repositories.estops.clone()).await;
    let thread_id = seed_thread(&repositories).await;

    let (status, body) = call(
        &app,
        "POST",
        "/api/estop",
        Some(API_TOKEN),
        Some(json!({"reason": "api governance stop"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let (status, body) = request_turn(&app, thread_id).await;
    assert_turn_refused_by_stop(status, &body);
}

#[tokio::test(flavor = "multi_thread")]
async fn estop_engaged_through_governance_plugin_route_survives_gateway_restart() {
    let repositories = isolated_repositories().await;
    let first = application(&repositories, repositories.estops.clone()).await;
    let (status, _) = engage_through_plugin_route(&first, None).await;
    assert_eq!(status, StatusCode::OK);
    drop(first);

    // A restart rebuilds the plugin and its controller around a fresh
    // repository handle over the same store: nothing in memory may carry the
    // stop, and nothing in memory may lose it either.
    let restarted_estop = Arc::new(SurrealEstopRepository::new(repositories.engine.clone()));
    let restarted = application(&repositories, restarted_estop).await;

    let (status, body) = call(
        &restarted,
        "GET",
        &format!("{GOVERNANCE_NAMESPACE}/estop/status"),
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["engaged"], true);
    assert_eq!(body["reason"], "integration test stop");

    let thread_id = seed_thread(&repositories).await;
    let (status, body) = request_turn(&restarted, thread_id).await;
    assert_turn_refused_by_stop(status, &body);
}

#[tokio::test(flavor = "multi_thread")]
async fn estop_does_not_admit_new_turns_while_one_run_is_in_flight() {
    let repositories = isolated_repositories().await;
    let app = application(&repositories, repositories.estops.clone()).await;
    let thread_id = seed_thread(&repositories).await;
    let store = repositories.store_for_owner(LOCAL_OWNER_SCOPE);
    let run_id = phoenix_core::RunId::new();
    store
        .create_run_with_parent(run_id, thread_id, "an in-flight run", None)
        .await
        .expect("the in-flight run is created");
    for next in [
        phoenix_core::RunState::Planning,
        phoenix_core::RunState::Ready,
        phoenix_core::RunState::Running,
    ] {
        store
            .transition_state(run_id, next, None)
            .await
            .expect("the in-flight run advances");
    }

    let (status, _) = engage_through_plugin_route(&app, None).await;
    assert_eq!(status, StatusCode::OK);

    // Documented policy: the stop is checked at turn admission. It refuses new
    // turns; it deliberately does not cancel a run that is already in flight.
    // Operators cancel those explicitly through the run cancellation route.
    let (status, body) = request_turn(&app, thread_id).await;
    assert_turn_refused_by_stop(status, &body);

    let run = store
        .get_run(run_id)
        .await
        .expect("the in-flight run reads")
        .expect("the in-flight run exists");
    assert_eq!(run.state, phoenix_core::RunState::Running.as_str());
    assert!(!run.cancel_requested, "the stop does not cancel the run");
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_scoped_stop_blocks_agent_turn() {
    let repositories = isolated_repositories().await;
    let app = application(&repositories, repositories.estops.clone()).await;
    let thread_id = seed_thread(&repositories).await;

    let (status, body) = engage_through_plugin_route(&app, Some(SCOPE_OWNER)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["engaged"], true);
    assert!(
        repositories
            .estops
            .global_estop()
            .await
            .expect("the global scope reads")
            .is_none(),
        "the stop is owner-scoped, not global"
    );
    assert!(repositories
        .estops
        .active_estop(SCOPE_OWNER)
        .await
        .expect("the owner scope reads")
        .is_some());

    // Owner-scoped stops are admission-blocking too: the coarser operator
    // sentinel fails closed rather than letting turns through.
    let (status, body) = request_turn(&app, thread_id).await;
    assert_turn_refused_by_stop(status, &body);
}

fn write_package(directory: &std::path::Path, id: &str) {
    std::fs::create_dir_all(directory).expect("the package directory is created");
    std::fs::write(
        directory.join(phoenix_plugins::registry::MANIFEST_FILE),
        serde_json::to_string_pretty(&json!({
            "id": id,
            "version": "1.0.0",
            "description": "a test package",
            "requested_permissions": ["tools.register"],
            "tools": []
        }))
        .expect("the manifest encodes"),
    )
    .expect("the manifest is written");
}

#[tokio::test(flavor = "multi_thread")]
async fn plugin_enablement_written_by_standalone_cli_is_visible_to_the_server_registry() {
    let repositories = isolated_repositories().await;
    let root = tempfile::tempdir().expect("a registry root");
    let source = tempfile::tempdir().expect("a package source");
    write_package(source.path(), "acme.status");

    // The standalone CLI (`phoenix plugins enable`) builds its registry from
    // the Surreal-backed store (phoenix-cli/src/config/plugins.rs::open_registry).
    let cli_store = Arc::new(SurrealPluginStateStore::new(
        repositories.unification.clone(),
        LOCAL_OWNER_SCOPE,
        tokio::runtime::Handle::current(),
    ));
    let cli_registry = Registry::new(root.path(), cli_store.clone());
    cli_registry
        .install(source.path())
        .expect("the package installs");
    let enabled = cli_registry
        .set_enabled("acme.status", true)
        .expect("the package enables");
    assert!(enabled.enabled);

    // Package artifacts stay on disk...
    assert!(root.path().join("packages").join("acme.status").is_dir());
    // ...and no file-backed state was written by the canonical path.
    assert!(!root
        .path()
        .join(phoenix_plugins::registry::STATE_FILE)
        .exists());

    // The server registry (host startup) reads the same SurrealDB state.
    let server_store = Arc::new(SurrealPluginStateStore::new(
        repositories.unification.clone(),
        LOCAL_OWNER_SCOPE,
        tokio::runtime::Handle::current(),
    ));
    let server_registry = Registry::new(root.path(), server_store);
    let activation = server_registry
        .activation("acme.status")
        .expect("the server registry reads")
        .expect("the server registry sees the CLI enablement");
    assert!(activation.enabled);
    assert!(activation.grants.contains("tools.register"));

    // The old defect in one assertion: a file-backed registry write is
    // invisible to the server. File state is now only an explicit choice, so
    // the two stores cannot be silently confused.
    let file_root = tempfile::tempdir().expect("a second registry root");
    let file_registry = Registry::new(
        file_root.path(),
        Arc::new(FilePluginStateStore::new(file_root.path())),
    );
    let file_source = tempfile::tempdir().expect("a second package source");
    write_package(file_source.path(), "acme.fileonly");
    file_registry
        .install(file_source.path())
        .expect("the package installs in the file registry");
    file_registry
        .set_enabled("acme.fileonly", true)
        .expect("the package enables in the file registry");
    assert!(file_root
        .path()
        .join(phoenix_plugins::registry::STATE_FILE)
        .exists());
    let surreal_view = Registry::new(
        file_root.path(),
        Arc::new(SurrealPluginStateStore::new(
            repositories.unification.clone(),
            LOCAL_OWNER_SCOPE,
            tokio::runtime::Handle::current(),
        )),
    );
    assert!(
        surreal_view
            .activation("acme.fileonly")
            .expect("the server registry reads")
            .is_none(),
        "a file-backed write is not visible to the server registry"
    );
}
