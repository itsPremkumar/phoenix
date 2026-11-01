//! Phoenix Company OS Plugin (`phoenix.company.core`).

pub mod apex;
pub mod company;
pub mod router;

use async_trait::async_trait;
use phoenix_plugin_sdk::{
    HealthStatus, LifecycleState, PhoenixPlugin, PluginCategory, PluginContext, PluginError,
    PluginManifest,
};

pub use apex::ApexDirective;
pub use company::{CompanySpec, Department};
pub use router::create_router;

#[derive(Default)]
pub struct CompanyPlugin;

impl CompanyPlugin {
    pub const ID: &'static str = "phoenix.company.core";

    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl PhoenixPlugin for CompanyPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID.to_string(),
            name: "Phoenix Enterprise Company OS".into(),
            version: "0.1.0".into(),
            category: PluginCategory::System,
            capabilities: vec![
                "company.os".into(),
                "company.hierarchy".into(),
                "company.apex".into(),
            ],
            requested_permissions: vec!["system:company"],
        }
    }

    async fn init(&self, _ctx: &PluginContext) -> Result<(), PluginError> {
        tracing::info!(plugin = Self::ID, "company plugin initialized");
        Ok(())
    }

    async fn start(&self, _ctx: &PluginContext) -> Result<(), PluginError> {
        tracing::info!(plugin = Self::ID, "company plugin active");
        Ok(())
    }

    async fn stop(&self, _ctx: &PluginContext) -> Result<(), PluginError> {
        tracing::info!(plugin = Self::ID, "company plugin stopped");
        Ok(())
    }

    async fn health(&self) -> Result<HealthStatus, PluginError> {
        Ok(HealthStatus {
            state: LifecycleState::Running,
            healthy: true,
            message: Some("Company OS runtime ready".into()),
        })
    }
}
