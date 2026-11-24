pub use phoenix_api_company_apex::apex;
pub use phoenix_api_company_core::companies;
pub use phoenix_api_company_core::company;
pub use phoenix_api_company_core::company_blueprints;
pub use phoenix_api_company_enterprise::enterprise_pipeline;
pub use phoenix_api_company_enterprise::enterprise_releases;
pub use phoenix_api_company_enterprise::war_rooms;
pub use phoenix_api_company_workforce::company_workforce as workforce;
pub use phoenix_api_company_workforce::workforce_restart_recovery;

use crate::AppState;
use async_trait::async_trait;
use axum::Router;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

#[derive(Default)]
pub struct EnterpriseApiPlugin;

impl EnterpriseApiPlugin {
    pub const ID: &'static str = "phoenix.api.enterprise";

    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl PhoenixPlugin for EnterpriseApiPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("enterprise", "company_os"));
        manifest.capabilities.extend([
            "enterprise.company".into(),
            "enterprise.apex".into(),
            "enterprise.blueprints".into(),
            "enterprise.releases".into(),
            "enterprise.pipeline".into(),
            "enterprise.war_rooms".into(),
            "enterprise.workforce".into(),
        ]);
        manifest
            .requested_permissions
            .insert("system.company".into());
        manifest
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Enterprise API plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Enterprise API plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(apex::router())
        .merge(company::router())
        .merge(companies::router())
        .merge(enterprise_pipeline::router())
        .merge(enterprise_releases::router())
        .merge(war_rooms::router())
        .merge(workforce::router())
        .merge(workforce_restart_recovery::router())
}

