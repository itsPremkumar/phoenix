#![forbid(unsafe_code)]
pub mod batches;
pub mod router;
pub mod supervision;

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_security::identity::RbacPolicy;
use phoenix_storage_surrealdb::BatchRepository;

pub use batches::{SubagentBatch, SubagentBatchTask};
pub use router::{batches_summary_json, create_router, create_router_with_batches, FleetApiState};
pub use supervision::{RestartStrategy, SupervisorNode};

#[derive(Default)]
pub struct FleetPlugin {
    batches: Option<Arc<dyn BatchRepository>>,
    policy: Option<Arc<RbacPolicy>>,
}

impl FleetPlugin {
    pub const ID: &'static str = "phoenix.fleet.core";

    pub fn new() -> Self {
        Self::default()
    }

    /// Attach the durable owner-scoped batch repository the status route
    /// reports from. Without it the route is explicitly unavailable instead
    /// of returning fixed zeroes.
    pub fn with_batch_repository(mut self, batches: Arc<dyn BatchRepository>) -> Self {
        self.batches = Some(batches);
        self
    }

    /// Attach the host RBAC policy used to authorize fleet reads.
    pub fn with_policy(mut self, policy: RbacPolicy) -> Self {
        self.policy = Some(Arc::new(policy));
        self
    }
}

#[async_trait]
impl PhoenixPlugin for FleetPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("agents", "fleet"));
        manifest.capabilities.extend([
            "fleet.fan_out".into(),
            "fleet.barrier".into(),
            "fleet.supervision".into(),
        ]);
        manifest.requested_permissions.insert("agents.fleet".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let router = match (&self.batches, &self.policy) {
            (Some(batches), Some(policy)) => {
                create_router_with_batches(batches.clone(), policy.clone())
            }
            (Some(batches), None) => {
                create_router_with_batches(batches.clone(), Arc::new(RbacPolicy::default_policy()))
            }
            _ => create_router(),
        };
        context
            .register_required_route(format!("/api/plugins/{}/v1", Self::ID), router)
            .map_err(|error| error.to_string())?;
        tracing::info!(plugin = Self::ID, "fleet plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "fleet plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_plugins::{PluginActivation, PluginHost};

    fn configuration() -> std::collections::BTreeMap<String, PluginActivation> {
        [(
            FleetPlugin::ID.to_owned(),
            PluginActivation {
                grants: ["routes.register".into(), "agents.fleet".into()]
                    .into_iter()
                    .collect(),
                ..PluginActivation::default()
            },
        )]
        .into_iter()
        .collect()
    }

    #[tokio::test]
    async fn activation_registers_the_compatibility_router_without_a_repository() {
        let mut host = PluginHost::new();
        host.mount(vec![Arc::new(FleetPlugin::new())], &configuration())
            .await
            .expect("the fleet plugin mounts");
        let contributions = host.route_contributions();
        assert_eq!(contributions.len(), 1);
        assert_eq!(
            contributions[0].namespace(),
            "/api/plugins/phoenix.fleet.core/v1"
        );
        host.shutdown().await.expect("the host shuts down");
    }

    #[tokio::test]
    async fn activation_registers_the_durable_router_when_a_repository_is_wired() {
        let repositories =
            phoenix_storage_surrealdb::SurrealRepositories::open_isolated("fleet-plugin-test")
                .await
                .expect("the isolated SurrealDB test store is configured");
        let mut host = PluginHost::new();
        host.mount(
            vec![Arc::new(
                FleetPlugin::new().with_batch_repository(repositories.batches.clone()),
            )],
            &configuration(),
        )
        .await
        .expect("the fleet plugin mounts");
        assert_eq!(host.route_contributions().len(), 1);
        host.shutdown().await.expect("the host shuts down");
    }
}
