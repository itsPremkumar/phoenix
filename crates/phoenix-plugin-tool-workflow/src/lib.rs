//! Dedicated Workflow Tool Plugin (`phoenix.tools.workflow`).
//!
//! Provides Kanban boards, task automation, scheduled cron tasks,
//! and agent work journals.

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct WorkflowToolPlugin {
    manifest: PluginManifest,
}

impl WorkflowToolPlugin {
    pub const ID: &'static str = "phoenix.tools.workflow";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "workflow"));
        manifest.capabilities.extend([
            "workflow.kanban".into(),
            "workflow.automation".into(),
            "workflow.journal".into(),
            "workflow.cron".into(),
        ]);
        manifest.requested_permissions.insert("tools.register".into());
        Self { manifest }
    }
}

impl Default for WorkflowToolPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PhoenixPlugin for WorkflowToolPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "workflow tool plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "workflow tool plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
