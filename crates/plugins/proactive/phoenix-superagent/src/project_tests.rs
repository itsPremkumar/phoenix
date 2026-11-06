//! Lifecycle and HTTP isolation tests over the real shared SurrealDB engine.

use super::*;
use phoenix_plugins::{PluginActivation, PluginHost};
use std::collections::{BTreeMap, BTreeSet};

struct TestAuthorizer;

impl router::PanelAuthorizer for TestAuthorizer {
    fn authorize(&self, request: &axum::extract::Request, scope: &engine::runtime::RuntimeScope)
        -> Result<router::TrustedPanelActor, router::PanelAccessError> {
        let owner = request.headers().get("x-test-owner").and_then(|value| value.to_str().ok())
            .ok_or(router::PanelAccessError::Unauthenticated)?;
        if owner != scope.owner_id { return Err(router::PanelAccessError::Forbidden); }
        Ok(router::TrustedPanelActor { id: format!("test-{owner}") })
    }
}

async fn fixture() -> (SuperagentPlugin, Vec<Arc<SuperagentCoordinator>>, tempfile::TempDir) {
    let engine = Arc::new(phoenix_storage_surrealdb::SurrealEngine::open_in_memory().await.unwrap());
    let repo = SuperagentRepository::new(engine);
    let root = tempfile::tempdir().unwrap();
    let config = SuperagentConfig { repo_root: root.path().into(), worktree_base_dir: root.path().join("work"), ..Default::default() };
    let coordinator = Arc::new(SuperagentCoordinator::new(repo.clone(), root.path().join("work"), root.path(), Arc::new(engine::EvalEngine::default())));
    let mut coordinators = vec![coordinator.clone()];
    let mut plugin = SuperagentPlugin::new(config.clone(), coordinator).with_panel_authorizer(Arc::new(TestAuthorizer));
    for (project, owner) in [("proj-alpha", "alice"), ("proj-beta", "bob")] {
        let repo = repo.for_scope(engine::runtime::RuntimeScope { owner_id: owner.into(), project: project.into(), ..Default::default() }).unwrap();
        let coordinator = Arc::new(SuperagentCoordinator::new(repo, root.path().join(project), root.path(), Arc::new(engine::EvalEngine::default())));
        plugin = plugin.with_project(project, config.clone(), coordinator.clone()).unwrap();
        coordinators.push(coordinator);
    }
    (plugin, coordinators, root)
}

fn activation(tasks: bool) -> BTreeMap<String, PluginActivation> {
    let mut grants: BTreeSet<String> = ["tools.register".into(), "routes.register".into()].into();
    if tasks { grants.insert("tasks.spawn".into()); }
    BTreeMap::from([(SuperagentPlugin::ID.into(), PluginActivation { grants, ..Default::default() })])
}

#[tokio::test]
async fn projects_register_one_tool_catalog_and_one_route_with_reverse_cleanup() {
    let (plugin, coordinators, _root) = fixture().await;
    let mut host = PluginHost::new();
    host.mount(vec![Arc::new(plugin)], &activation(true)).await.unwrap();
    let names: Vec<_> = host.tools().iter().map(|tool| tool.spec().name).collect();
    assert_eq!(names.len(), names.iter().collect::<BTreeSet<_>>().len());
    assert!(names.contains(&"superagent_eval".into()));
    assert_eq!(host.route_contributions().len(), 1);
    for coordinator in &coordinators { assert!(coordinator.effects().is_some()); }
    host.shutdown().await.unwrap();
    assert!(host.tools().is_empty());
    assert!(host.route_contributions().is_empty());
    for coordinator in coordinators { assert!(!coordinator.runtime_ready()); }
}

#[tokio::test]
async fn a_failed_project_activation_unwinds_every_registration_and_scope() {
    let (plugin, coordinators, _root) = fixture().await;
    let mut host = PluginHost::new();
    assert!(host.mount(vec![Arc::new(plugin)], &activation(false)).await.is_err());
    assert!(host.tools().is_empty());
    assert!(host.route_contributions().is_empty());
    for coordinator in coordinators { assert!(!coordinator.runtime_ready()); }
}

#[tokio::test]
async fn authenticated_project_http_routes_do_not_leak_other_owners() {
    let (plugin, _, _root) = fixture().await;
    let mut host = PluginHost::new();
    host.mount(vec![Arc::new(plugin)], &activation(true)).await.unwrap();
    let contribution = host.route_contributions().remove(0);
    let surface = (*contribution.downcast_router::<axum::Router>().unwrap()).clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let cancellation = tokio_util::sync::CancellationToken::new();
    let shutdown = cancellation.clone();
    let server = tokio::spawn(async move { axum::serve(listener, surface).with_graceful_shutdown(shutdown.cancelled_owned()).await.unwrap(); });
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(5)).build().unwrap();
    let list = client.get(format!("http://{address}/projects")).header("x-test-owner", "alice").send().await.unwrap();
    assert_eq!(list.status(), reqwest::StatusCode::OK);
    let list: serde_json::Value = list.json().await.unwrap();
    assert_eq!(list["projects"].as_array().unwrap().len(), 1);
    assert_eq!(list["projects"][0]["id"], "proj-alpha");
    for (path, owner, expected) in [
        ("/projects/proj-alpha/overview", Some("alice"), reqwest::StatusCode::OK),
        ("/projects/proj-beta/overview", Some("alice"), reqwest::StatusCode::FORBIDDEN),
        ("/overview", Some("alice"), reqwest::StatusCode::FORBIDDEN),
        ("/projects/proj-alpha/overview", None, reqwest::StatusCode::UNAUTHORIZED),
        ("/projects", None, reqwest::StatusCode::UNAUTHORIZED),
    ] {
        let mut request = client.get(format!("http://{address}{path}"));
        if let Some(owner) = owner { request = request.header("x-test-owner", owner); }
        assert_eq!(request.send().await.unwrap().status(), expected, "{path}");
    }
    cancellation.cancel();
    server.await.unwrap();
    host.shutdown().await.unwrap();
}

#[tokio::test]
async fn multi_project_activation_without_host_authorization_is_refused() {
    let (mut plugin, _, _root) = fixture().await;
    plugin.panel_authorizer = None;
    let mut host = PluginHost::new();
    assert!(host.mount(vec![Arc::new(plugin)], &activation(true)).await.is_err());
    assert!(host.route_contributions().is_empty());
    assert!(host.tools().is_empty());
}
