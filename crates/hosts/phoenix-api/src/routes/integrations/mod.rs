pub use phoenix_api_integrations::a2a;
pub use phoenix_api_integrations::automations;
pub use phoenix_api_integrations::browser;
pub mod channels;
pub use phoenix_api_integrations::browser_stream;
pub use phoenix_api_integrations::captures;
pub use phoenix_api_integrations::command_handlers;
pub use phoenix_api_integrations::command_handlers_fleet;
pub use phoenix_api_integrations::commands;
pub use phoenix_api_integrations::cron;
pub use phoenix_api_integrations::mcp_tasks;
pub mod multimodal_voice;
pub use phoenix_api_integrations::phoenix_link;
pub use phoenix_api_integrations::tool_permissions;
pub mod voice_session;
pub use phoenix_api_integrations::webhooks;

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

