//! Kanban API router builder.

use std::sync::Arc;
use axum::{
    routing::{get, post},
    Router,
};

use super::handlers::{
    create_card, delete_card, get_board, get_board_metrics, get_card, get_plugin_info,
    list_cards, list_events, move_card, sync_cards, update_card, KanbanApiState,
};
use crate::services::KanbanService;

/// Builds the axum router for the `phoenix.kanban` plugin.
pub fn create_kanban_router(service: Arc<KanbanService>) -> Router {
    let state = KanbanApiState { service };

    Router::new()
        .route("/", get(get_plugin_info))
        .route("/board", get(get_board))
        .route("/metrics", get(get_board_metrics))
        .route("/cards", get(list_cards).post(create_card))
        .route(
            "/cards/{card_id}",
            get(get_card).patch(update_card).delete(delete_card),
        )
        .route("/cards/{card_id}/move", post(move_card))
        .route("/cards/{card_id}/update", post(move_card))
        .route("/events", get(list_events))
        .route("/sync", post(sync_cards))
        .with_state(state)
}
