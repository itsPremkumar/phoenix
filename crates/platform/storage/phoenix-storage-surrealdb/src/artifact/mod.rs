//! Phoenix Artifact Verification Plugin (`phoenix.artifact`).
//!
//! Provides artifact verification, integrity checks, diff validation,
//! and metadata proofing as a dedicated plugin crate.

pub mod artifact_verify;
pub use artifact_verify::*;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactProof {
    pub artifact_id: String,
    pub path: String,
    pub sha256: String,
    pub verified: bool,
}

pub struct ArtifactPlugin {
    manifest: PluginManifest,
}

impl ArtifactPlugin {
    pub const ID: &'static str = "phoenix.artifact";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "verification"));
        manifest.capabilities.extend([
            "artifact.verify".into(),
            "artifact.checksum".into(),
            "artifact.audit".into(),
        ]);
        manifest
            .requested_permissions
            .insert("tools.register".into());

        Self { manifest }
    }
}

impl Default for ArtifactPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PhoenixPlugin for ArtifactPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Artifact verification plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(
            plugin = Self::ID,
            "Artifact verification plugin deactivated"
        );
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
