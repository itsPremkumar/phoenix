//! Phoenix Work Journal Plugin (`phoenix.journal`).
//!
//! Provides work session logging, receipt generation, and chronological activity
//! timelines as a reusable plugin crate.

pub mod bot_work_journal;
pub use bot_work_journal::*;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalEntry {
    pub id: String,
    pub title: String,
    pub body: String,
    pub timestamp_ms: u64,
}

pub struct JournalPlugin {
    manifest: PluginManifest,
}

impl JournalPlugin {
    pub const ID: &'static str = "phoenix.journal";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "journal"));
        manifest.capabilities.extend([
            "journal.entry.record".into(),
            "journal.entry.read".into(),
            "journal.timeline".into(),
        ]);
        manifest
            .requested_permissions
            .insert("tools.register".into());

        Self { manifest }
    }
}

impl Default for JournalPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PhoenixPlugin for JournalPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Work journal plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Work journal plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
