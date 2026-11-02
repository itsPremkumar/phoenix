//! Dedicated Bash & Shell Execution Tool Plugin (`phoenix.tools.bash`).
//!
//! Provides isolated process execution, command dispatching, terminal monitoring,
//! and security policy validation.

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_tools::{ToolPolicyConfig, FilesystemPlugin as InnerFilesystemPlugin};

pub struct BashToolPlugin {
    manifest: PluginManifest,
    allow_shell: bool,
    shell_allowlist: Vec<String>,
}

impl BashToolPlugin {
    pub const ID: &'static str = "phoenix.tools.bash";

    pub fn new(allow_shell: bool, shell_allowlist: Vec<String>) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "execution"));
        manifest.capabilities.extend([
            "process.shell".into(),
            "process.execution".into(),
            "process.terminal".into(),
        ]);
        manifest.requested_permissions.insert("tools.register".into());
        Self {
            manifest,
            allow_shell,
            shell_allowlist,
        }
    }
}

impl Default for BashToolPlugin {
    fn default() -> Self {
        Self::new(true, vec!["*".into()])
    }
}

#[async_trait]
impl PhoenixPlugin for BashToolPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, allow_shell = self.allow_shell, "activating bash tool plugin");
        let policy = ToolPolicyConfig {
            allow_shell: self.allow_shell,
            shell_allowlist: self.shell_allowlist.clone(),
            ..Default::default()
        };
        let inner_plugin = InnerFilesystemPlugin::with_policy(&policy)
            .map_err(|e| format!("failed to initialize backing bash plugin: {e}"))?;
        inner_plugin.activate(context).await
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "bash tool plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
