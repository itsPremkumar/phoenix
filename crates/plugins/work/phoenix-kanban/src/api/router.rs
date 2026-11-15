//! Kanban API router builder.

use axum::{
    routing::{delete, get, post},
    Router,
};
use std::sync::Arc;

use super::handlers::{
    create_card, create_recurring, delete_card, delete_recurring, events_stream, get_board,
    get_board_metrics, get_card, get_plugin_info, get_wip, instantiate_recurring, list_cards,
    list_events, list_recurring, log_time, metrics_history, move_card, put_wip, recurring_due,
    set_dependencies, set_estimate, start_work, stop_work, sync_cards, update_card, KanbanApiState,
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
        .route("/cards/{card_id}/work/start", post(start_work))
        .route("/cards/{card_id}/work/stop", post(stop_work))
        .route("/cards/{card_id}/time", post(log_time))
        .route("/cards/{card_id}/dependencies", post(set_dependencies))
        .route("/cards/{card_id}/estimate", post(set_estimate))
        .route("/wip", get(get_wip).put(put_wip))
        .route(
            "/recurring",
            get(list_recurring).post(create_recurring),
        )
        .route("/recurring/due", get(recurring_due))
        .route("/recurring/{def_id}", delete(delete_recurring))
        .route("/recurring/{def_id}/instantiate", post(instantiate_recurring))
        .route("/metrics/history", get(metrics_history))
        .route("/events/stream", get(events_stream))
        .route("/events", get(list_events))
        .route("/sync", post(sync_cards))
        .with_state(state)
}
