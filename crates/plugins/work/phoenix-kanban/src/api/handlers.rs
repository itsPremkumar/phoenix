use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{sse::Sse, IntoResponse, Response},
    Json,
};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::domain::{default_columns, CardPriority, CardStatus, KanbanCard};
use crate::services::{CardDraft, CardPatch, CardScope, KanbanService};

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
    /// Filter by stored company id. An empty value means "no company".
    pub company_id: Option<String>,
    /// Filter by stored project id. An empty value means "no project".
    pub project_id: Option<String>,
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
    /// Project id for the card's scope. The company is derived from it by the
    /// service, so a conflicting `company_id` here is ignored.
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    /// Company id for a company-level task (no project) or a personal task.
    pub company_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct MoveCardRequest {
    pub new_status: Option<String>,
    pub column: Option<String>,
    pub status: Option<String>,
    pub bot_name: Option<String>,
    pub log_message: Option<String>,
    pub board_id: Option<String>,
    /// The card version the caller read before deciding to move it (RFC3339,
    /// the card's `updated_at`). When present the move is a compare-and-set:
    /// a stale version is refused with 409 instead of overwriting a
    /// concurrent edit from another view or editor.
    pub expected_updated_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct WorkStartRequest {
    pub who: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LogTimeRequest {
    pub who: Option<String>,
    pub seconds: u64,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DependenciesRequest {
    pub dependencies: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct WipLimitsRequest {
    pub limits: std::collections::BTreeMap<String, usize>,
}

#[derive(Debug, Deserialize)]
pub struct MetricsHistoryQuery {
    pub limit: Option<usize>,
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
        "version": env!("CARGO_PKG_VERSION"),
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
        Ok(mut cards) => {
            if let Some(company) = query.company_id.as_deref() {
                if company.is_empty() {
                    cards.retain(|card| card.company_id.is_none());
                } else {
                    cards.retain(|card| card.company_id.as_deref() == Some(company));
                }
            }
            if let Some(project) = query.project_id.as_deref() {
                if project.is_empty() {
                    cards.retain(|card| card.project_id.is_none());
                } else {
                    cards.retain(|card| card.project_id.as_deref() == Some(project));
                }
            }
            let now = chrono::Utc::now();
            let cards: Vec<Value> = cards
                .iter()
                .map(|card| {
                    let mut value = serde_json::to_value(card).unwrap_or(Value::Null);
                    let not_done = card.status.as_str() != "done";
                    let overdue = not_done
                        && card
                            .deadline
                            .as_deref()
                            .and_then(|deadline| chrono::DateTime::parse_from_rfc3339(deadline).ok())
                            .map(|deadline| deadline.with_timezone(&chrono::Utc) < now)
                            .unwrap_or(false);
                    let stale = not_done
                        && now.signed_duration_since(card.updated_at).num_days() >= 7;
                    if let Some(object) = value.as_object_mut() {
                        object.insert("overdue".into(), json!(overdue));
                        object.insert("stale".into(), json!(stale));
                    }
                    value
                })
                .collect();
            Json(json!({
                "cards": cards,
                "tasks": cards,
                "count": cards.len()
            }))
            .into_response()
        }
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
        .create_card_scoped(
            board_id,
            &payload.title,
            CardDraft {
                description: payload.description,
                status,
                assignee: payload.assignee,
                priority,
                ..CardDraft::default()
            },
            CardScope {
                project_id: payload.project_id,
                project_name: payload.project_name,
                company_id: payload.company_id,
            },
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

/// Parse the optional compare-and-set version of a move request.
///
/// Absent or blank means "no version check" (the historical behavior); a
/// present value must be an RFC3339 timestamp or the request is refused before
/// any card is read or written.
fn expected_version(
    raw: Option<&str>,
) -> std::result::Result<Option<chrono::DateTime<chrono::Utc>>, String> {
    let Some(raw) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    chrono::DateTime::parse_from_rfc3339(raw)
        .map(|value| Some(value.with_timezone(&chrono::Utc)))
        .map_err(|_| format!("expected_updated_at must be an RFC3339 timestamp, got '{raw}'"))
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
    let expected = match expected_version(payload.expected_updated_at.as_deref()) {
        Ok(expected) => expected,
        Err(message) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"error": message})),
            )
                .into_response()
        }
    };
    let note = payload.log_message;

    let moved = match expected {
        Some(version) => {
            state
                .service
                .move_card_checked(board_id, &card_id, new_status, version, note, actor)
                .await
        }
        None => {
            state
                .service
                .move_card(board_id, &card_id, new_status, note, actor)
                .await
        }
    };
    match moved {
        Ok(card) => Json(card).into_response(),
        // A versioned move that lost the compare-and-set is an explicit
        // conflict, not a malformed request: the caller must re-read the card.
        Err(err @ phoenix_core::PhoenixError::Conflict(_)) => (
            StatusCode::CONFLICT,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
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
    Query(board): Query<BoardScope>,
    Json(patch): Json<CardPatch>,
) -> Response {
    match state
        .service
        .update_card(board.board_id(), &card_id, patch, "operator")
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

#[derive(Debug, Deserialize)]
pub struct BoardScope {
    pub board_id: Option<String>,
}

impl BoardScope {
    fn board_id(&self) -> &str {
        self.board_id.as_deref().unwrap_or("default")
    }
}

#[derive(Debug, Deserialize)]
pub struct EstimateRequest {
    pub estimate_hours: Option<f64>,
}

pub async fn start_work(
    State(state): State<KanbanApiState>,
    Path(card_id): Path<String>,
    Query(board): Query<BoardScope>,
    Json(payload): Json<WorkStartRequest>,
) -> Response {
    let who = payload.who.unwrap_or_else(|| "human".to_string());
    match state.service.start_work(board.board_id(), &card_id, &who).await {
        Ok(card) => Json(card).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn stop_work(
    State(state): State<KanbanApiState>,
    Path(card_id): Path<String>,
    Query(board): Query<BoardScope>,
) -> Response {
    match state.service.stop_work(board.board_id(), &card_id).await {
        Ok(card) => Json(card).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn log_time(
    State(state): State<KanbanApiState>,
    Path(card_id): Path<String>,
    Query(board): Query<BoardScope>,
    Json(payload): Json<LogTimeRequest>,
) -> Response {
    if payload.seconds == 0 {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"error": "seconds must be at least 1"})),
        )
            .into_response();
    }
    let who = payload.who.unwrap_or_else(|| "human".to_string());
    match state
        .service
        .log_time(board.board_id(), &card_id, &who, payload.seconds, payload.note)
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

pub async fn set_dependencies(
    State(state): State<KanbanApiState>,
    Path(card_id): Path<String>,
    Query(board): Query<BoardScope>,
    Json(payload): Json<DependenciesRequest>,
) -> Response {
    match state
        .service
        .set_dependencies(board.board_id(), &card_id, payload.dependencies, "operator")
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

pub async fn set_estimate(
    State(state): State<KanbanApiState>,
    Path(card_id): Path<String>,
    Query(board): Query<BoardScope>,
    Json(payload): Json<EstimateRequest>,
) -> Response {
    let patch = crate::services::CardPatch {
        estimate_hours: payload.estimate_hours,
        ..Default::default()
    };
    match state
        .service
        .update_card(board.board_id(), &card_id, patch, "operator")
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

pub async fn get_wip(
    State(state): State<KanbanApiState>,
    Query(board): Query<BoardScope>,
) -> Response {
    match state.service.wip_limits(board.board_id()).await {
        Ok(limits) => Json(json!({ "limits": limits })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn put_wip(
    State(state): State<KanbanApiState>,
    Query(board): Query<BoardScope>,
    Json(payload): Json<WipLimitsRequest>,
) -> Response {
    match state
        .service
        .set_wip_limits(board.board_id(), payload.limits, "operator")
        .await
    {
        Ok(limits) => Json(json!({ "limits": limits })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn metrics_history(
    State(state): State<KanbanApiState>,
    Query(query): Query<MetricsHistoryQuery>,
) -> Response {
    match state
        .service
        .metrics_history(query.board_id.as_deref().unwrap_or("default"), query.limit.unwrap_or(200).clamp(1, 400))
        .await
    {
        Ok(history) => Json(json!({ "history": history, "count": history.len() })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn events_stream(State(state): State<KanbanApiState>) -> Response {
    let rx = state.service.subscribe();
    let stream = tokio_stream::wrappers::BroadcastStream::new(rx).filter_map(|result| async move {
        match result {
            Ok(event) => {
                let data = serde_json::to_string(&event).ok()?;
                Some(Ok::<_, std::convert::Infallible>(
                    axum::response::sse::Event::default()
                        .event("board_event")
                        .data(data),
                ))
            }
            Err(tokio_stream::wrappers::errors::BroadcastStreamRecvError::Lagged(_)) => {
                Some(Ok::<_, std::convert::Infallible>(
                    axum::response::sse::Event::default()
                        .event("resync")
                        .data("lagged"),
                ))
            }
        }
    });
    Sse::new(stream)
        .keep_alive(axum::response::sse::KeepAlive::default())
        .into_response()
}

#[derive(Debug, Deserialize)]
pub struct RecurringBoardQuery {
    pub board_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateRecurringRequest {
    pub board_id: Option<String>,
    pub title: String,
    pub description: Option<String>,
    pub status: Option<String>,
    pub priority: Option<String>,
    pub assignee: Option<String>,
    pub trigger: Value,
}

fn board_of(board_id: Option<&str>) -> String {
    board_id.unwrap_or("default").to_string()
}

pub async fn list_recurring(
    State(state): State<KanbanApiState>,
    Query(query): Query<RecurringBoardQuery>,
) -> Response {
    let board = board_of(query.board_id.as_deref());
    match state.service.recurring_definitions(&board).await {
        Ok(defs) => Json(json!({ "recurring": defs, "count": defs.len() })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn create_recurring(
    State(state): State<KanbanApiState>,
    Query(query): Query<BoardScope>,
    Json(mut def): Json<crate::domain::RecurringCardDef>,
) -> Response {
    let board = board_of(query.board_id.as_deref());
    if def.title.trim().is_empty() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"error": "the recurring card needs a title"})),
        )
            .into_response();
    }
    def.board_id = board.clone();
    def.id = format!("rec-{}", uuid::Uuid::new_v4());
    if def.created_by.is_empty() {
        def.created_by = "operator".into();
    }
    let mut defs = match state.service.recurring_definitions(&board).await {
        Ok(defs) => defs,
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err.to_string()})),
            )
                .into_response()
        }
    };
    defs.push(def.clone());
    match state
        .service
        .set_recurring_definitions(&board, defs, "operator")
        .await
    {
        Ok(_) => (StatusCode::CREATED, Json(json!({ "definition": def }))).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn delete_recurring(
    State(state): State<KanbanApiState>,
    Path(def_id): Path<String>,
    Query(query): Query<BoardScope>,
) -> Response {
    let board = board_of(query.board_id.as_deref());
    let defs = match state.service.recurring_definitions(&board).await {
        Ok(defs) => defs,
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err.to_string()})),
            )
                .into_response()
        }
    };
    let remaining: Vec<crate::domain::RecurringCardDef> = defs
        .into_iter()
        .filter(|def| def.id != def_id)
        .collect();
    match state
        .service
        .set_recurring_definitions(&board, remaining, "operator")
        .await
    {
        Ok(_) => Json(json!({ "deleted": def_id })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn recurring_due(
    State(state): State<KanbanApiState>,
    Query(query): Query<RecurringBoardQuery>,
) -> Response {
    let board = board_of(query.board_id.as_deref());
    match state.service.recurring_definitions(&board).await {
        Ok(defs) => {
            let now = chrono::Utc::now();
            let rows: Vec<Value> = defs
                .iter()
                .map(|def| {
                    let (due, reason) =
                        crate::services::KanbanService::recurring_is_due(def, now);
                    let mut value = serde_json::to_value(def).unwrap_or(Value::Null);
                    value["due"] = json!(due);
                    value["due_reason"] = json!(reason);
                    value
                })
                .collect();
            let due_count = rows
                .iter()
                .filter(|row| row["due"] == json!(true))
                .count();
            Json(json!({
                "board": board,
                "recurring": rows,
                "due_count": due_count,
                "count": rows.len(),
            }))
            .into_response()
        }
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn instantiate_recurring(
    State(state): State<KanbanApiState>,
    Path(def_id): Path<String>,
    Query(query): Query<BoardScope>,
) -> Response {
    let board = board_of(query.board_id.as_deref());
    match state
        .service
        .instantiate_recurring(&board, &def_id, "operator")
        .await
    {
        Ok(card) => (StatusCode::CREATED, Json(card)).into_response(),
        Err(err) => (
            StatusCode::CONFLICT,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod version_tests {
    use super::expected_version;

    #[test]
    fn an_absent_or_blank_version_keeps_the_unchecked_move() {
        assert_eq!(expected_version(None), Ok(None));
        assert_eq!(expected_version(Some("   ")), Ok(None));
    }

    #[test]
    fn an_rfc3339_version_is_normalised_to_utc() {
        let parsed = expected_version(Some("2026-12-15T10:30:00+02:00")).unwrap();
        assert_eq!(
            parsed.map(|value| value.to_rfc3339()),
            Some("2026-12-15T08:30:00+00:00".to_string())
        );
    }

    #[test]
    fn a_malformed_version_is_refused_before_any_write() {
        let error = expected_version(Some("yesterday")).unwrap_err();
        assert!(error.contains("expected_updated_at"), "{error}");
        assert!(error.contains("yesterday"), "{error}");
    }
}
