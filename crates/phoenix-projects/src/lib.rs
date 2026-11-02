//! Phoenix Projects Plugin (`phoenix.projects.core`).
//!
//! Enterprise Project OS, Multi-Agent Collaboration, Crew Operations, and Living Specs Plugin.

pub mod api;
pub mod domain;
pub mod services;
pub mod storage;

pub use api::create_projects_router;
pub use domain::*;
pub use services::*;
pub use storage::*;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct ProjectsPlugin {
    manifest: PluginManifest,
}

impl ProjectsPlugin {
    pub const ID: &'static str = "phoenix.projects.core";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("workspace", "collaboration"));
        manifest.capabilities.extend([
            "projects.manage".into(),
            "projects.membership".into(),
            "projects.crew".into(),
            "projects.decisions".into(),
            "projects.goals".into(),
            "projects.locks".into(),
            "projects.events".into(),
            "projects.approvals".into(),
        ]);
        manifest.requested_permissions.insert("projects.write".into());
        manifest.requested_permissions.insert("projects.read".into());

        Self { manifest }
    }
}

impl Default for ProjectsPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PhoenixPlugin for ProjectsPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Projects plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Projects plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
