//! Phoenix Computer & OS GUI Automation Plugin (`phoenix.computer`).
#![allow(non_snake_case, unused_assignments, unused_variables, dead_code)]
//!
//! Provides screen inspection, mouse motion, keyboard typing, and window management
//! as a clean, reusable plugin crate.

pub mod computer;
pub mod computer_windows;
pub use computer::*;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct ComputerPlugin {
    manifest: PluginManifest,
}

impl Default for ComputerPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ComputerPlugin {
    pub const ID: &'static str = "phoenix.computer";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "os"));
        manifest.capabilities.extend([
            "os.screenshot".into(),
            "os.mouse".into(),
            "os.keyboard".into(),
            "os.cursor_position".into(),
        ]);
        manifest
            .requested_permissions
            .insert("os.automation".into());
        manifest
            .requested_permissions
            .insert("tools.register".into());

        Self { manifest }
    }
}

#[async_trait]
impl PhoenixPlugin for ComputerPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Computer OS automation plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(
            plugin = Self::ID,
            "Computer OS automation plugin deactivated"
        );
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
