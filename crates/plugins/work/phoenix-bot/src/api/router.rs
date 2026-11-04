//! Router builder for `phoenix.bot.core`.

use axum::{
    routing::get,
    Router,
};
use std::sync::Arc;

use crate::services::BotService;
use super::handlers::*;

/// Creates the bot router mounted with the provided service state.
pub fn create_bot_router(service: Arc<BotService>) -> Router {
    let state = ApiState { service };

    Router::new()
        .route("/", get(list_bots))
        .route("/health/overview", get(get_health_overview))
        .route("/{id}", get(get_bot).patch(patch_bot))
        .route("/{id}/capabilities", get(get_capabilities))
        .route("/{id}/performance", get(get_performance))
        .route("/{id}/inbox", get(get_inbox))
        .with_state(state)
}
