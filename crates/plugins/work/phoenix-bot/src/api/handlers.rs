//! Axum HTTP handler implementations for bot routes.

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::domain::BotPatch;
use crate::services::BotService;

#[derive(Clone)]
pub struct ApiState {
    pub service: Arc<BotService>,
}

#[derive(Deserialize)]
pub struct ListBotsQuery {
    pub status: Option<String>,
    pub department: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Deserialize)]
pub struct InboxQuery {
    pub unread_only: Option<bool>,
    pub limit: Option<usize>,
}

fn error_response(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "detail": message, "error": message }))).into_response()
}

pub async fn list_bots(
    State(state): State<ApiState>,
    Query(query): Query<ListBotsQuery>,
) -> Response {
    match state
        .service
        .list_bots(
            query.status.as_deref(),
            query.department.as_deref(),
            query.limit.unwrap_or(200),
        )
        .await
    {
        Ok(bots) => Json(json!({
            "bots": bots,
            "data": bots,
            "count": bots.len(),
        }))
        .into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub async fn get_bot(State(state): State<ApiState>, Path(id): Path<String>) -> Response {
    match state.service.get_bot(&id).await {
        Ok(Some(bot)) => {
            let mut val = serde_json::to_value(&bot).unwrap_or(json!({}));
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "data".into(),
                    serde_json::to_value(&bot).unwrap_or(json!({})),
                );
                obj.insert("unread_messages".into(), json!(0));
                obj.insert(
                    "usage".into(),
                    json!({ "runs": 0, "input_tokens": 0, "output_tokens": 0, "cost_micros": 0 }),
                );
            }
            Json(val).into_response()
        }
        Ok(None) => error_response(StatusCode::NOT_FOUND, "bot not found"),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub async fn patch_bot(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Json(patch): Json<BotPatch>,
) -> Response {
    match state.service.patch_bot(&id, patch, "operator").await {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => error_response(StatusCode::BAD_REQUEST, &err),
    }
}

pub async fn get_capabilities(State(state): State<ApiState>, Path(id): Path<String>) -> Response {
    match state.service.get_capabilities(&id).await {
        Ok(caps) => Json(json!(caps)).into_response(),
        Err(err) => {
            if err.contains("not found") {
                error_response(StatusCode::NOT_FOUND, &err)
            } else {
                error_response(StatusCode::INTERNAL_SERVER_ERROR, &err)
            }
        }
    }
}

pub async fn get_performance(State(state): State<ApiState>, Path(id): Path<String>) -> Response {
    match state.service.get_performance(&id).await {
        Ok(perf) => Json(json!(perf)).into_response(),
        Err(err) => {
            if err.contains("not found") {
                error_response(StatusCode::NOT_FOUND, &err)
            } else {
                error_response(StatusCode::INTERNAL_SERVER_ERROR, &err)
            }
        }
    }
}

pub async fn get_health_overview(State(state): State<ApiState>) -> Response {
    match state.service.get_health_overview().await {
        Ok(overview) => Json(json!(overview)).into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub async fn get_inbox(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Query(query): Query<InboxQuery>,
) -> Response {
    match state
        .service
        .get_inbox(
            &id,
            query.unread_only.unwrap_or(true),
            query.limit.unwrap_or(100),
        )
        .await
    {
        Ok(inbox) => Json(json!({
            "messages": inbox.messages,
            "data": inbox.messages,
            "unread_count": inbox.unread_count,
            "count": inbox.messages.len(),
        }))
        .into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}
