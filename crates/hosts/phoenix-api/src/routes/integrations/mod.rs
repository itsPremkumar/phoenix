pub mod a2a;
pub mod always_on;
pub mod automations;
pub mod browser;
pub mod browser_stream;
pub mod captures;
pub mod channels;
pub mod command_handlers;
pub mod command_handlers_fleet;
pub mod commands;
pub mod cron;
pub mod mcp_tasks;
pub mod phoenix_link;
pub mod multimodal_voice;
pub mod tool_permissions;
pub mod voice_session;
pub mod webhooks;

use crate::AppState;
use axum::Router;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(channels::router())
        .merge(webhooks::router())
        .merge(commands::router())
        .nest("/api/gateway", commands::router())
        .merge(browser::router())
        .merge(browser_stream::router())
        .merge(multimodal_voice::router())
        .merge(voice_session::router())
        .merge(cron::router())
        .merge(automations::router())
        .merge(a2a::router())
        .merge(captures::router())
        .merge(tool_permissions::router())
        .merge(phoenix_link::router())
}
