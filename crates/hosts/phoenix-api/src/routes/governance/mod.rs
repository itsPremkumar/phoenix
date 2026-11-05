//! Safety governance, audit, and resilience routes.

pub mod audit;
pub mod batches;
pub mod contracts;
pub mod effects;
pub mod estop;
pub mod evidence;
pub mod goal_integrity;
pub mod invariants;
pub mod inventory;
pub mod quality;
pub mod repair;

use crate::AppState;
use async_trait::async_trait;
use axum::Router;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

/// Phoenix Governance API Plugin (`phoenix.api.governance`).
#[derive(Default)]
pub struct GovernanceApiPlugin;

impl GovernanceApiPlugin {
    pub const ID: &'static str = "phoenix.api.governance";

    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl PhoenixPlugin for GovernanceApiPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("safety", "governance"));
        manifest.capabilities.extend([
            "governance.audit".into(),
            "governance.effects".into(),
            "governance.estop".into(),
            "governance.invariants".into(),
            "governance.repair".into(),
            "governance.quality".into(),
            "governance.contracts".into(),
            "governance.evidence".into(),
        ]);
        manifest.requested_permissions.insert("safety.estop".into());
        manifest.requested_permissions.insert("safety.audit".into());
        manifest
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Governance API plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Governance API plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(audit::router())
        .merge(effects::router())
        .merge(estop::router())
        .merge(invariants::router())
        .merge(repair::router())
        .merge(quality::router())
        .merge(goal_integrity::router())
        .merge(contracts::router())
        .merge(evidence::router())
        .merge(inventory::router())
        .merge(batches::router())
}
