//! Phoenix Code Intelligence Plugin (`phoenix.codeintel.core`).
#![allow(unused_imports, dead_code)]

pub mod ast_grep;
pub mod code_exec;
pub mod code_graph;
pub mod code_index;
pub mod repo_map;
pub mod repo_twin;
pub mod repomap;
pub mod router;
pub mod syntax_guard;
pub mod test_runner;

use async_trait::async_trait;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub use repomap::{SymbolLocation, SymbolQueryRequest};
pub use router::create_router;

#[derive(Default)]
pub struct CodeIntelPlugin;

impl CodeIntelPlugin {
    pub const ID: &'static str = "phoenix.codeintel.core";

    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl PhoenixPlugin for CodeIntelPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("developer", "codeintel"));
        manifest.capabilities.extend([
            "codeintel.repomap".into(),
            "codeintel.ast".into(),
        ]);
        manifest
            .requested_permissions
            .insert("developer.codeintel".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        // The code intelligence HTTP surface is plugin-owned and required; a host that cannot
        // mount it fails this activation instead of hiding the surface.
        context
            .register_required_route(
                format!("/api/plugins/{}/v1", Self::ID),
                create_router(),
            )
            .map_err(|error| error.to_string())?;
        tracing::info!(plugin = Self::ID, "codeintel plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "codeintel plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
