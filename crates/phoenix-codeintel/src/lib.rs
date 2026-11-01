//! Phoenix Code Intelligence Plugin (`phoenix.codeintel.core`).

pub mod repomap;
pub mod router;

use async_trait::async_trait;
use phoenix_plugin_sdk::{
    HealthStatus, LifecycleState, PhoenixPlugin, PluginCategory, PluginContext, PluginError,
    PluginManifest,
};

pub use repomap::{SymbolLocation, SymbolQueryRequest};
pub use router::create_router;

#[derive(Default)]
pub struct CodeIntelPlugin;

impl CodeIntelPlugin {
    pub const ID: &'static str = "phoenix.codeintel.core";

    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl PhoenixPlugin for CodeIntelPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID.to_string(),
            name: "Phoenix Code Intelligence & Repo Map".into(),
            version: "0.1.0".into(),
            category: PluginCategory::DeveloperTools,
            capabilities: vec![
                "codeintel.repomap".into(),
                "codeintel.ast".into(),
            ],
            requested_permissions: vec!["fs:read"],
        }
    }

    async fn init(&self, _ctx: &PluginContext) -> Result<(), PluginError> {
        tracing::info!(plugin = Self::ID, "codeintel plugin initialized");
        Ok(())
    }

    async fn start(&self, _ctx: &PluginContext) -> Result<(), PluginError> {
        tracing::info!(plugin = Self::ID, "codeintel plugin active");
        Ok(())
    }

    async fn stop(&self, _ctx: &PluginContext) -> Result<(), PluginError> {
        tracing::info!(plugin = Self::ID, "codeintel plugin stopped");
        Ok(())
    }

    async fn health(&self) -> Result<HealthStatus, PluginError> {
        Ok(HealthStatus {
            state: LifecycleState::Running,
            healthy: true,
            message: Some("AST indexer ready".into()),
        })
    }
}
