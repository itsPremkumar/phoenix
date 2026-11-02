//! Phoenix Company OS Plugin (`phoenix.company.core`).
#![allow(unused_imports, dead_code)]

pub mod apex;
pub mod blueprints;
pub mod company;
pub mod releases;
pub mod router;

use async_trait::async_trait;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub use apex::ApexDirective;
pub use blueprints::{BlueprintRegistry, CompanyBlueprint};
pub use company::{CompanySpec, Department};
pub use releases::{ReleaseGate, ReleaseTracker};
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
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("system", "company"));
        manifest.capabilities.extend([
            "company.os".into(),
            "company.hierarchy".into(),
            "company.apex".into(),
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
