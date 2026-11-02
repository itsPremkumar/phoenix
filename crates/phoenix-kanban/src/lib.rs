//! Phoenix Kanban Plugin (`phoenix.kanban`).
//!
//! Provides task board management, card lifecycle, and progress tracking
//! as an independent, enterprise-grade plugin crate.

pub mod api;
pub mod domain;
pub mod kanban;
pub mod services;
pub mod storage;

pub use api::create_kanban_router;
pub use domain::*;
pub use kanban::*;
pub use services::*;
pub use storage::*;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct KanbanPlugin {
    manifest: PluginManifest,
}

impl KanbanPlugin {
    pub const ID: &'static str = "phoenix.kanban";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "workflow"));
        manifest.capabilities.extend([
            "kanban.board".into(),
            "kanban.card.create".into(),
            "kanban.card.move".into(),
            "kanban.card.list".into(),
            "kanban.card.delete".into(),
            "kanban.events".into(),
            "kanban.sync".into(),
        ]);
        manifest.requested_permissions.insert("tools.register".into());

        Self { manifest }
    }
}

impl Default for KanbanPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PhoenixPlugin for KanbanPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Kanban plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Kanban plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
