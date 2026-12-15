use crate::route_origin::RouteAssemblyReport;
use crate::AppState;
use async_trait::async_trait;
use phoenix_plugin_sdk::{
    PhoenixPlugin, PluginCategory, PluginContext, PluginManifest, PluginState, PluginStatus,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub struct ApiPlugin {
    manifest: PluginManifest,
    state: Option<Arc<AppState>>,
    route_assembly: Option<RouteAssemblyReport>,
}

impl Default for ApiPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ApiPlugin {
    pub const ID: &'static str = "phoenix.api.core";
    pub const SERVICE: &'static str = "phoenix.api.transport";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("transport", "http"));
        manifest.capabilities.extend([
            "api.http".into(),
            "api.sse".into(),
            "api.routes".into(),
            "api.plugins".into(),
        ]);
        manifest
            .requested_permissions
            .insert("transport.http".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());

        Self {
            manifest,
            state: None,
            route_assembly: None,
        }
    }

    pub fn with_state(state: Arc<AppState>) -> Self {
        let mut plugin = Self::new();
        plugin.state = Some(state);
        plugin
    }

    /// Attach the router assembly report so health can report route collisions.
    ///
    /// The router exposes the same report on `/api/plugins`; an embedder that
    /// constructs the plugin after assembling the router passes it here.
    #[must_use]
    pub fn with_route_assembly(mut self, report: RouteAssemblyReport) -> Self {
        self.route_assembly = Some(report);
        self
    }

    pub fn state(&self) -> Option<&Arc<AppState>> {
        self.state.as_ref()
    }
}

/// Readiness inputs the API host can observe about itself.
#[derive(Debug, Clone)]
pub struct ApiReadiness {
    /// Storage/schema probe result; `Err` carries the probe's message.
    pub storage: Result<(), String>,
    /// Plugin registrations reported by the plugin host.
    pub plugins: Vec<PluginStatus>,
    /// Router assembly report, when the host passed one to the plugin.
    pub route_assembly: Option<RouteAssemblyReport>,
}

impl ApiReadiness {
    /// Assess readiness and return every actionable reason it is degraded.
    ///
    /// # Errors
    ///
    /// Returns one message joining the storage, route-collision and plugin
    /// readiness problems found; `Ok(())` only when every observable input is
    /// healthy.
    pub fn assess(&self) -> Result<(), String> {
        let mut problems = Vec::new();
        if let Err(error) = &self.storage {
            problems.push(format!("storage/schema is not ready: {error}"));
        }
        match &self.route_assembly {
            Some(report) => {
                let collisions = report.production_collision_count();
                if collisions > 0 {
                    problems.push(format!(
                        "{collisions} production route collision(s): {}",
                        report.collision_summary()
                    ));
                }
            }
            None => problems.push(
                "route collision count is unknown: the API plugin has no router assembly report"
                    .to_string(),
            ),
        }
        problems.extend(plugin_readiness_problems(&self.plugins));
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("; "))
        }
    }
}

/// Readiness of the plugin registrations the API host depends on.
///
/// A plugin is mandatory when it is active or when an active plugin depends
/// on it (transitively); a failed plugin is always reported. Disabled plugins
/// nobody depends on stay optional. The composition profile's `required` set
/// is not carried into the API host, so the dependency closure of active
/// plugins is the observable proxy for "mandatory".
fn plugin_readiness_problems(statuses: &[PluginStatus]) -> Vec<String> {
    if statuses.is_empty() {
        return vec![
            "plugin readiness is unknown: the API host received no plugin registrations"
                .to_string(),
        ];
    }
    let by_id = statuses
        .iter()
        .map(|status| (status.id.as_str(), status))
        .collect::<BTreeMap<_, _>>();
    let mut mandatory = statuses
        .iter()
        .filter(|status| status.state == PluginState::Active)
        .map(|status| status.id.as_str())
        .collect::<BTreeSet<_>>();
    let mut pending = mandatory.iter().copied().collect::<Vec<_>>();
    while let Some(id) = pending.pop() {
        let Some(status) = by_id.get(id) else {
            continue;
        };
        for dependency in &status.dependencies {
            if mandatory.insert(dependency.as_str()) {
                pending.push(dependency.as_str());
            }
        }
    }
    let mut problems = Vec::new();
    for id in &mandatory {
        match by_id.get(id) {
            None => problems.push(format!(
                "mandatory plugin `{id}` is not registered with the API host"
            )),
            Some(status) if status.state != PluginState::Active => problems.push(format!(
                "mandatory plugin `{id}` is {}: {}",
                plugin_state_label(status.state),
                status
                    .failure_reason
                    .as_deref()
                    .unwrap_or("no failure reason recorded")
            )),
            Some(_) => {}
        }
    }
    for status in statuses {
        if status.state == PluginState::Failed && !mandatory.contains(status.id.as_str()) {
            problems.push(format!(
                "plugin `{}` failed: {}",
                status.id,
                status
                    .failure_reason
                    .as_deref()
                    .unwrap_or("no failure reason recorded")
            ));
        }
    }
    problems
}

fn plugin_state_label(state: PluginState) -> &'static str {
    match state {
        PluginState::Active => "active",
        PluginState::Disabled => "disabled",
        PluginState::Failed => "failed",
        PluginState::Stopped => "stopped",
    }
}

#[async_trait]
impl PhoenixPlugin for ApiPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Phoenix API plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Phoenix API plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        let Some(state) = self.state.as_ref() else {
            return Err(
                "the API plugin is not attached to application state; its readiness cannot be observed"
                    .to_string(),
            );
        };
        ApiReadiness {
            storage: state
                .database_health()
                .await
                .map_err(|error| error.to_string()),
            plugins: state.plugin_statuses.clone(),
            route_assembly: self.route_assembly.clone(),
        }
        .assess()
    }
}

#[cfg(test)]
mod tests {
    use super::{ApiPlugin, ApiReadiness};
    use crate::route_origin::{RouteAssemblyReport, RouteOrigin};
    use phoenix_plugin_sdk::{PhoenixPlugin, PluginState, PluginStatus};
    use std::collections::{BTreeMap, BTreeSet};

    fn status(id: &str, state: PluginState, dependencies: &[&str]) -> PluginStatus {
        PluginStatus {
            id: id.into(),
            version: "1.0.0".into(),
            category: None,
            dependencies: dependencies.iter().map(|id| (*id).to_string()).collect(),
            capabilities: Vec::new(),
            requested_permissions: Vec::new(),
            granted_permissions: Vec::new(),
            state,
            failure_reason: None,
        }
    }

    fn colliding_report() -> RouteAssemblyReport {
        let mut report = RouteAssemblyReport::new();
        report.mount_family("core", "/", RouteOrigin::HostDirect);
        assert!(report.register_route("GET", "/api/live", RouteOrigin::HostDirect));
        assert!(!report.register_route(
            "GET",
            "/api/live",
            RouteOrigin::Plugin {
                plugin_id: "phoenix.swarm.core".into(),
            },
        ));
        report
    }

    #[tokio::test]
    async fn readiness_is_ok_for_a_healthy_configured_plugin_set() {
        let plugin = phoenix_plugins::SharedServicePlugin::new(
            "phoenix.test.healthy",
            "1.0.0",
            "memory",
            "retrieval",
            "phoenix.test.service",
            std::sync::Arc::new("healthy service".to_string()),
        )
        .unwrap();
        let mut host = phoenix_plugins::PluginHost::new();
        host.mount(
            vec![std::sync::Arc::new(plugin)],
            &BTreeMap::from([(
                "phoenix.test.healthy".to_string(),
                phoenix_plugins::PluginActivation {
                    grants: BTreeSet::from(["services.register".into()]),
                    ..Default::default()
                },
            )]),
        )
        .await
        .unwrap();
        assert_eq!(host.statuses()[0].state, PluginState::Active);

        let readiness = ApiReadiness {
            storage: Ok(()),
            plugins: host.statuses().to_vec(),
            route_assembly: Some(RouteAssemblyReport::new()),
        };
        assert_eq!(readiness.assess(), Ok(()));
        host.shutdown().await.unwrap();
    }

    #[test]
    fn a_disabled_mandatory_dependency_degrades_readiness_with_the_reason() {
        let readiness = ApiReadiness {
            storage: Ok(()),
            plugins: vec![
                status(
                    "phoenix.api.consumer",
                    PluginState::Active,
                    &["phoenix.memory.core"],
                ),
                status("phoenix.memory.core", PluginState::Disabled, &[]),
                status("phoenix.optional.tool", PluginState::Disabled, &[]),
            ],
            route_assembly: Some(RouteAssemblyReport::new()),
        };
        let error = readiness.assess().unwrap_err();
        assert!(error.contains("mandatory plugin `phoenix.memory.core` is disabled"));
        assert!(
            !error.contains("phoenix.optional.tool"),
            "an unreferenced disabled plugin is optional: {error}"
        );
    }

    #[test]
    fn a_failed_plugin_degrades_readiness_even_without_dependents() {
        let mut failed = status("phoenix.broken", PluginState::Failed, &[]);
        failed.failure_reason = Some("activation returned an error".into());
        let readiness = ApiReadiness {
            storage: Ok(()),
            plugins: vec![status("phoenix.api.core", PluginState::Active, &[]), failed],
            route_assembly: Some(RouteAssemblyReport::new()),
        };
        let error = readiness.assess().unwrap_err();
        assert!(error.contains("plugin `phoenix.broken` failed: activation returned an error"));
    }

    #[test]
    fn a_duplicate_registration_degrades_readiness_and_names_both_origins() {
        let report = colliding_report();
        let collision = &report.collisions()[0];
        assert_eq!(collision.first, RouteOrigin::HostDirect);
        assert_eq!(
            collision.second,
            RouteOrigin::Plugin {
                plugin_id: "phoenix.swarm.core".into()
            }
        );

        let readiness = ApiReadiness {
            storage: Ok(()),
            plugins: vec![status("phoenix.api.core", PluginState::Active, &[])],
            route_assembly: Some(report),
        };
        let error = readiness.assess().unwrap_err();
        assert!(error.contains("1 production route collision(s)"));
        assert!(error.contains("phoenix.swarm.core"));
        assert!(error.contains("/api/live"));
    }

    #[test]
    fn a_test_only_duplicate_does_not_degrade_readiness() {
        // The known `GET /api/live` duplicate lives in test routers only; it
        // is recorded but must not count as a production collision.
        let mut report = RouteAssemblyReport::new();
        assert!(report.register_route("GET", "/api/live", RouteOrigin::TestHarness));
        assert!(!report.register_route("GET", "/api/live", RouteOrigin::TestHarness));
        assert_eq!(report.collisions().len(), 1);

        let readiness = ApiReadiness {
            storage: Ok(()),
            plugins: vec![status("phoenix.api.core", PluginState::Active, &[])],
            route_assembly: Some(report),
        };
        assert_eq!(readiness.assess(), Ok(()));
    }

    #[test]
    fn storage_schema_and_route_report_are_each_reported_when_unknown_or_failing() {
        let readiness = ApiReadiness {
            storage: Err("schema migration 0042 pending".into()),
            plugins: vec![status("phoenix.api.core", PluginState::Active, &[])],
            route_assembly: None,
        };
        let error = readiness.assess().unwrap_err();
        assert!(error.contains("storage/schema is not ready: schema migration 0042 pending"));
        assert!(error.contains("route collision count is unknown"));

        let unknown_plugins = ApiReadiness {
            storage: Ok(()),
            plugins: Vec::new(),
            route_assembly: Some(RouteAssemblyReport::new()),
        };
        let error = unknown_plugins.assess().unwrap_err();
        assert!(error.contains("plugin readiness is unknown"));
    }

    #[tokio::test]
    async fn health_check_without_application_state_is_degraded_not_ok() {
        let error = ApiPlugin::new().health_check().await.unwrap_err();
        assert!(error.contains("not attached to application state"));
    }
}
