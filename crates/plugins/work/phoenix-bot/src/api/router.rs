//! Router builder for `phoenix.bot.core`.
//!
//! Every capability the plugin's manifest advertises has a route here. The
//! gate that checks that is worth more than a comment.

use axum::{
    routing::{get, post},
    Router,
};
use std::sync::Arc;

use super::handlers::*;
use crate::services::BotService;

/// Creates the bot router mounted with the provided service state.
pub fn create_bot_router(service: Arc<BotService>) -> Router {
    let state = ApiState { service };

    Router::new()
        .route("/", get(list_bots).post(create_bot))
        .route("/health/overview", get(get_health_overview))
        .route("/kill-switch", get(get_kill_switch).post(set_kill_switch))
        .route(
            "/{id}",
            get(get_bot)
                .patch(patch_bot)
                .post(transition_bot)
                .delete(delete_bot),
        )
        .route("/{id}/pause", post(pause_bot))
        .route("/{id}/resume", post(resume_bot))
        .route("/{id}/archive", post(archive_bot))
        .route("/{id}/heartbeat", post(heartbeat_bot))
        .route("/{id}/events", get(get_events))
        .route("/{id}/soul/revisions", get(get_soul_revisions))
        .route("/{id}/routines", get(get_routines))
        .route("/{id}/model-config", get(get_model_config))
        .route("/{id}/state", get(get_state))
        .route("/{id}/capabilities", get(get_capabilities))
        .route("/{id}/performance", get(get_performance))
        .route("/{id}/inbox", get(get_inbox))
        .with_state(state)
}
