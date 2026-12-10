use axum::{
    routing::{get, patch, post},
    Router,
};
use std::sync::Arc;

use super::handlers::*;
use crate::services::BotService;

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
        .route("/{id}/settings", get(get_bot_settings))
        .route(
            "/{id}/settings/{section}",
            get(get_bot_setting).put(put_bot_setting),
        )
        .route("/roster", get(get_bot_roster))
        .route("/{id}/roster", patch(patch_bot_roster))
        .route(
            "/bot-sections",
            get(list_bot_sections).post(create_bot_section),
        )
        .route(
            "/bot-sections/{id}",
            patch(update_bot_section).delete(delete_bot_section),
        )
        .route("/{id}/logs", get(get_bot_logs))
        .route("/{id}/capabilities", get(get_capabilities))
        .route("/{id}/performance", get(get_performance))
        .route("/{id}/inbox", get(get_inbox))
        .with_state(state)
}
