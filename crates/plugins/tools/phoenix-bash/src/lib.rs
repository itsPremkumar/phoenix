//! Phoenix Bash & Shell Execution Plugin (`phoenix.bash`).
//!
//! Provides isolated command execution, terminal output streaming,
//! and process lifecycle management as a reusable plugin.

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BashConfig {
    pub allow_shell: bool,
    pub allowlist: Vec<String>,
    pub timeout_seconds: u64,
}

impl Default for BashConfig {
    fn default() -> Self {
        Self {
            allow_shell: true,
            allowlist: vec!["*".into()],
            timeout_seconds: 60,
        }
    }
}

pub struct BashPlugin {
    manifest: PluginManifest,
    config: BashConfig,
}

impl BashPlugin {
    pub const ID: &'static str = "phoenix.bash";

    pub fn new(config: BashConfig) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "execution"));
        manifest.capabilities.extend([
            "process.shell".into(),
            "process.execution".into(),
            "process.terminal".into(),
        ]);
        manifest.requested_permissions.insert("process.exec".into());
        manifest
            .requested_permissions
            .insert("tools.register".into());

        Self { manifest, config }
    }
}

impl Default for BashPlugin {
    fn default() -> Self {
        Self::new(BashConfig::default())
    }
}

#[async_trait]
impl PhoenixPlugin for BashPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(
            plugin = Self::ID,
            allow_shell = self.config.allow_shell,
            timeout = self.config.timeout_seconds,
            "Bash plugin activated"
        );
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Bash plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
