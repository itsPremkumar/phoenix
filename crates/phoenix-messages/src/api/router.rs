//! Router builder for Messages plugin API.

use std::sync::Arc;
use axum::{
    routing::{delete, get, patch, post},
    Router,
};

use super::handlers::{
    create_group, delete_group, delete_message, edit_message, forward_message, get_group,
    get_plugin_info, list_activity, list_dm_threads, list_groups, list_messages, list_presence,
    pin_message, post_dm, post_message, react_to_message, unpin_message, MessagesApiState,
};
use crate::services::MessagesService;

/// Builds the axum router for `phoenix.messages.core`.
pub fn create_messages_router(service: Arc<MessagesService>) -> Router {
    let state = MessagesApiState { service };

    Router::new()
        .route("/", get(get_plugin_info))
        .route("/groups", get(list_groups).post(create_group))
        .route("/groups/{name}", get(get_group).delete(delete_group))
        .route(
            "/groups/{name}/messages",
            get(list_messages).post(post_message),
        )
        .route(
            "/groups/{name}/messages/{message_id}",
            patch(edit_message).delete(delete_message),
        )
        .route(
            "/groups/{name}/messages/{message_id}/reactions",
            post(react_to_message),
        )
        .route(
            "/groups/{name}/messages/{message_id}/forward",
            post(forward_message),
        )
        .route(
            "/groups/{name}/messages/{message_id}/pin",
            post(pin_message).delete(unpin_message),
        )
        .route("/groups/{name}/presence", get(list_presence))
        .route("/groups/{name}/activity", get(list_activity))
        .route("/dm", get(list_dm_threads).post(post_dm))
        .with_state(state)
}
