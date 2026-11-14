//! HTTP API handlers for the Kanban plugin.

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::domain::{default_columns, CardPriority, CardStatus, KanbanCard};
use crate::services::{CardPatch, KanbanService};

#[derive(Clone)]
pub struct KanbanApiState {
    pub service: Arc<KanbanService>,
}

#[derive(Debug, Deserialize)]
pub struct ListCardsQuery {
    pub board_id: Option<String>,
    pub column: Option<String>,
    pub status: Option<String>,
    pub assignee: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct CreateCardRequest {
    pub title: String,
    pub description: Option<String>,
    pub column: Option<String>,
    pub status: Option<String>,
    pub assignee: Option<String>,
    pub priority: Option<String>,
    pub board_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct MoveCardRequest {
    pub new_status: Option<String>,
    pub column: Option<String>,
    pub status: Option<String>,
    pub bot_name: Option<String>,
    pub log_message: Option<String>,
    pub board_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SyncCardsRequest {
    pub board_id: Option<String>,
    pub cards: Vec<KanbanCard>,
}

pub async fn get_plugin_info() -> Response {
    Json(json!({
        "plugin": "phoenix.kanban.core",
        "version": "0.1.0",
        "status": "active",
        "columns": default_columns(),
        "capabilities": [
            "kanban.board",
            "kanban.card.create",
            "kanban.card.move",
            "kanban.card.list",
            "kanban.card.delete",
            "kanban.events"
        ]
    }))
    .into_response()
}

pub async fn get_board(
    State(state): State<KanbanApiState>,
    Query(query): Query<ListCardsQuery>,
) -> Response {
    let board_id = query.board_id.as_deref().unwrap_or("default");
    match state.service.get_board(board_id).await {
        Ok(board) => Json(board).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn get_board_metrics(
    State(state): State<KanbanApiState>,
    Query(query): Query<ListCardsQuery>,
) -> Response {
    let board_id = query.board_id.as_deref().unwrap_or("default");
    match state.service.get_metrics(board_id).await {
        Ok(metrics) => Json(metrics).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn list_cards(
    State(state): State<KanbanApiState>,
    Query(query): Query<ListCardsQuery>,
) -> Response {
    let board_id = query.board_id.as_deref().unwrap_or("default");
    let status_filter = query.column.as_deref().or(query.status.as_deref());
    let assignee_filter = query.assignee.as_deref();

    match state
        .service
        .list_cards(board_id, status_filter, assignee_filter)
        .await
    {
        Ok(cards) => Json(json!({
            "cards": cards,
            "tasks": cards, // Compatibility with legacy frontend
            "count": cards.len()
        }))
        .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn get_card(
    State(state): State<KanbanApiState>,
    Path(card_id): Path<String>,
) -> Response {
    match state.service.get_card(&card_id).await {
        Ok(card) => Json(card).into_response(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("Card '{card_id}' not found")})),
        )
            .into_response(),
    }
}

pub async fn create_card(
    State(state): State<KanbanApiState>,
    Json(payload): Json<CreateCardRequest>,
) -> Response {
    let board_id = payload.board_id.as_deref().unwrap_or("default");
    let st_str = payload.column.as_deref().or(payload.status.as_deref());
    let status = st_str.map(CardStatus::parse);
    let priority = payload.priority.as_deref().map(CardPriority::parse);

    match state
        .service
        .create_card(
            board_id,
            &payload.title,
            payload.description,
            status,
            payload.assignee,
            priority,
            "operator",
        )
        .await
    {
        Ok(card) => (StatusCode::CREATED, Json(card)).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn move_card(
    State(state): State<KanbanApiState>,
    Path(card_id): Path<String>,
    Json(payload): Json<MoveCardRequest>,
) -> Response {
    let board_id = payload.board_id.as_deref().unwrap_or("default");
    let st_str = payload
        .new_status
        .as_deref()
        .or(payload.column.as_deref())
        .or(payload.status.as_deref())
        .unwrap_or("in_progress");
    let new_status = CardStatus::parse(st_str);
    let actor = payload.bot_name.as_deref().unwrap_or("operator");

    match state
        .service
        .move_card(board_id, &card_id, new_status, payload.log_message, actor)
        .await
    {
        Ok(card) => Json(card).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn update_card(
    State(state): State<KanbanApiState>,
    Path(card_id): Path<String>,
    Json(patch): Json<CardPatch>,
) -> Response {
    match state
        .service
        .update_card("default", &card_id, patch, "operator")
        .await
    {
        Ok(card) => Json(card).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn delete_card(
    State(state): State<KanbanApiState>,
    Path(card_id): Path<String>,
) -> Response {
    match state.service.delete_card(&card_id, "operator").await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn list_events(
    State(state): State<KanbanApiState>,
    Query(query): Query<ListCardsQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(50);
    match state.service.list_events(limit).await {
        Ok(events) => Json(json!({"events": events, "count": events.len()})).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn sync_cards(
    State(state): State<KanbanApiState>,
    Json(payload): Json<SyncCardsRequest>,
) -> Response {
    let board_id = payload.board_id.as_deref().unwrap_or("default");
    match state.service.sync_cards(board_id, payload.cards).await {
        Ok(count) => Json(json!({"status": "synced", "count": count})).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}
