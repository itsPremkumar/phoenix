//! Dedicated Filesystem Tool Plugin (`phoenix.tools.filesystem`).
//!
//! Provides granular, path-jailed file inspection, modification, patching,
//! and search capabilities in accordance with the Cordis/DeepSeek Harness plugin model.

use std::path::PathBuf;
use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_tools::{ToolPolicyConfig, FilesystemPlugin as InnerFilesystemPlugin};

pub struct FilesystemToolPlugin {
    manifest: PluginManifest,
    roots: Vec<PathBuf>,
    read_only: bool,
}

impl FilesystemToolPlugin {
    pub const ID: &'static str = "phoenix.tools.filesystem";

    pub fn new(roots: Vec<PathBuf>, read_only: bool) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "filesystem"));
        manifest.capabilities.extend([
            "workspace.filesystem.read".into(),
            "workspace.filesystem.write".into(),
            "workspace.filesystem.patch".into(),
            "workspace.filesystem.search".into(),
        ]);
        manifest.requested_permissions.insert("tools.register".into());
        Self {
            manifest,
            roots,
            read_only,
        }
    }

    pub fn read_only(roots: Vec<PathBuf>) -> Self {
        Self::new(roots, true)
    }

    pub fn read_write(roots: Vec<PathBuf>) -> Self {
        Self::new(roots, false)
    }
}

impl Default for FilesystemToolPlugin {
    fn default() -> Self {
        Self::new(vec![PathBuf::from(".")], false)
    }
}

#[async_trait]
impl PhoenixPlugin for FilesystemToolPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, read_only = self.read_only, "activating filesystem tool plugin");
        let policy = ToolPolicyConfig {
            roots: self.roots.clone(),
            read_only: self.read_only,
            ..Default::default()
        };
        let inner_plugin = InnerFilesystemPlugin::with_policy(&policy)
            .map_err(|e| format!("failed to initialize backing filesystem plugin: {e}"))?;
        inner_plugin.activate(context).await
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "filesystem tool plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        for root in &self.roots {
            if !root.exists() {
                return Err(format!("workspace root path does not exist: {}", root.display()));
            }
        }
        Ok(())
    }
}
