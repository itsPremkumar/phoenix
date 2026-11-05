//! Continuous learning, self-evolution, and skills routes.

pub mod adaptive;
pub mod evolution;
pub mod evolution_adaptive;
pub mod harness;
pub mod learning;
pub mod recipes;
pub mod skills;

use crate::AppState;
use async_trait::async_trait;
use axum::Router;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

/// Phoenix Self-Evolution API Plugin (`phoenix.api.evolution`).
#[derive(Default)]
pub struct EvolutionApiPlugin;

impl EvolutionApiPlugin {
    pub const ID: &'static str = "phoenix.api.evolution";

    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl PhoenixPlugin for EvolutionApiPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("evolution", "adaptive"));
        manifest.capabilities.extend([
            "evolution.adaptive".into(),
            "evolution.learning".into(),
            "evolution.skills".into(),
            "evolution.recipes".into(),
            "evolution.harness".into(),
        ]);
        manifest
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Evolution API plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Evolution API plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(evolution::router())
        .merge(evolution_adaptive::router())
        .merge(learning::router())
        .merge(skills::router())
        .merge(recipes::router())
        .merge(harness::router())
        .merge(adaptive::router())
}
