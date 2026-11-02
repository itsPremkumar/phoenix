//! Phoenix Company OS Plugin (`phoenix.company.core`).

pub mod api;
pub mod domain;
pub mod services;
pub mod storage;

pub use api::create_company_router;
pub use api::router::create_router;
pub use domain::*;
pub use services::*;
pub use storage::*;

use async_trait::async_trait;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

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
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("system", "company"));
        manifest.capabilities.extend([
            "company.os".into(),
            "company.archetypes".into(),
            "company.hierarchy".into(),
            "company.workforce".into(),
            "company.apex".into(),
            "company.releases".into(),
        ]);
        manifest.requested_permissions.insert("system.company".into());
        manifest
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "company plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "company plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
