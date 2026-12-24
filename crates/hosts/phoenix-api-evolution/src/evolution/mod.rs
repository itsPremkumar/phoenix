pub mod adaptive;
pub mod bot_learning;
pub mod evolution;
pub mod evolution_adaptive;
pub mod harness;
pub mod learning;
pub mod recipes;
pub mod skills;

use async_trait::async_trait;
use axum::Router;
use phoenix_api_kernel::AppState;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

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

pub fn router(state: AppState) -> Router<AppState> {
    let learning_hub = std::sync::Arc::new(bot_learning::BotLearningHub::new(std::sync::Arc::new(
        phoenix_bot::learning::SurrealBotLearningRepository::new(
            state.store.repositories().engine.clone(),
            state.store.owner_id(),
        ),
    )));
    Router::new()
        .merge(evolution::router())
        .merge(evolution_adaptive::router())
        .merge(learning::router())
        .merge(bot_learning::routes(learning_hub))
        .merge(skills::router(state))
        .merge(recipes::router())
        .merge(harness::router())
        .merge(adaptive::router())
}
