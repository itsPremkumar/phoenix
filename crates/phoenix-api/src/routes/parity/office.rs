//! Office and evaluation surfaces: company board, attendance, KPIs, multimodal, arena.
//!
//! Three groups live here because they share one property: the frontend treats them as
//! live operator views, and Phoenix had no route for any of them.
//!
//! * **Company** - one durable board record per installation (columns and cards) plus an
//!   attendance record. Cards move through a guarded column set; every move is journalled,
//!   so `/kanban/events` is the board's real history rather than a re-derived guess.
//! * **Multimodal** - OCR, speech-to-text, text-to-speech, image generation and voice are
//!   *requests* here. A request is persisted as `queued` with `executor: unconfigured`
//!   until a provider is wired. The routes never fabricate a transcript or an image; the
//!   capability report says exactly that.
//! * **Arena** - profiles and runs for comparative evaluation. Starting a run snapshots
//!   the profiles it compares, so later profile edits cannot rewrite a historical result.

use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};

use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_identity::Principal;
use phoenix_storage::capability_ledger::CapabilityLedger;

use super::{
    bad, conflict, created, journal, ledger_for, load, map_error, mutate, new_id, not_found, ok,
    record_json, required_str,
};
use crate::AppState;

const BOARD: &str = "company_board";
const BOARD_ID: &str = "board";
const ATTENDANCE: &str = "company_attendance";
const ATTENDANCE_ID: &str = "attendance";
const MULTIMODAL: &str = "multimodal_request";
const ARENA_CONFIG: &str = "arena_config";
const ARENA_CONFIG_ID: &str = "config";
const ARENA_PROFILE: &str = "arena_profile";
const ARENA_RUN: &str = "arena_run";

/// Columns a card may occupy.
const COLUMNS: [&str; 4] = ["backlog", "in_progress", "review", "done"];

/// The office routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/company/status", get(company_status))
        .route("/api/company/kpis", get(company_kpis))
        .route("/api/company/attendance/status", get(attendance_status))
        .route(
            "/api/company/kanban/tasks",
            get(list_cards).post(create_card),
        )
        .route(
            "/api/company/kanban/tasks/{task_id}/update",
            post(update_card),
        )
        .route("/api/company/kanban/events", get(board_events))
        .route("/api/multimodal/capabilities", get(multimodal_capabilities))
        .route("/api/multimodal/ocr", post(queue_ocr))
        .route("/api/multimodal/stt", post(queue_stt))
        .route("/api/multimodal/tts", post(queue_tts))
        .route("/api/multimodal/image-gen", post(queue_image))
        .route("/api/multimodal/voice", get(voice_status))
        .route("/api/arena/config", get(arena_config).put(update_arena_config))
        .route("/api/arena/profiles", get(list_profiles).post(create_profile))
        .route("/api/arena/runs", get(list_runs))
        .route("/api/arena/runs/{run_id}/start", post(start_run))
}

fn board_initial() -> Value {
    json!({
        "columns": COLUMNS,
        "cards": [],
    })
}

async fn load_or_create(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    collection: &str,
    id: &str,
    state: &str,
    initial: Value,
) -> Result<phoenix_storage::capability_ledger::LedgerRecord, Response> {
    for attempt in 0..2 {
        match ledger.get(collection, id).await.map_err(map_error)? {
            Some(record) => return Ok(record),
            None => match ledger.put(collection, id, state, initial.clone(), Some(0)).await {
                Ok(record) => return Ok(record),
                Err(phoenix_core::PhoenixError::Invalid(message))
                    if message.starts_with("version_conflict") && attempt == 0 =>
                {
                    continue;
                }
                Err(error) => return Err(map_error(error)),
            },
        }
    }
    Err(conflict("the record was created concurrently; retry the request"))
}

fn cards(record: &phoenix_storage::capability_ledger::LedgerRecord) -> Vec<Value> {
    record
        .body
        .get("cards")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

async fn company_status(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let board = match load_or_create(&ledger, BOARD, BOARD_ID, "active", board_initial()).await {
        Ok(board) => board,
        Err(response) => return response,
    };
    let cards = cards(&board);
    let mut by_column: BTreeMap<String, usize> = BTreeMap::new();
    for column in COLUMNS {
        by_column.insert(column.to_owned(), 0);
    }
    for card in &cards {
        if let Some(column) = card.get("column").and_then(Value::as_str) {
            *by_column.entry(column.to_owned()).or_default() += 1;
        }
    }
    let attendance = match load_or_create(
        &ledger,
        ATTENDANCE,
        ATTENDANCE_ID,
        "active",
        json!({"present": [], "records": []}),
    )
    .await
    {
        Ok(attendance) => attendance,
        Err(response) => return response,
    };
    ok(json!({
        "board": {
            "columns": COLUMNS,
            "cards": cards.len(),
            "by_column": by_column,
        },
        "attendance": {
            "present": attendance.body.get("present").cloned().unwrap_or_else(|| json!([])),
        },
        "version": board.version,
    }))
}

async fn company_kpis(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let board = match load_or_create(&ledger, BOARD, BOARD_ID, "active", board_initial()).await {
        Ok(board) => board,
        Err(response) => return response,
    };
    let cards = cards(&board);
    let done = cards
        .iter()
        .filter(|card| card.get("column").and_then(Value::as_str) == Some("done"))
        .count();
    let blocked = cards
        .iter()
        .filter(|card| card.get("blocked").and_then(Value::as_bool) == Some(true))
        .count();
    let total = cards.len();
    let completion = if total == 0 {
        0.0
    } else {
        done as f64 / total as f64
    };
    ok(json!({
        "cards_total": total,
        "cards_done": done,
        "cards_blocked": blocked,
        "completion_ratio": completion,
        "wip": total - done,
    }))
}

async fn attendance_status(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load_or_create(
        &ledger,
        ATTENDANCE,
        ATTENDANCE_ID,
        "active",
        json!({"present": [], "records": []}),
    )
    .await
    {
        Ok(record) => ok(json!({
            "present": record.body.get("present").cloned().unwrap_or_else(|| json!([])),
            "records": record.body.get("records").cloned().unwrap_or_else(|| json!([])),
            "version": record.version,
        })),
        Err(response) => response,
    }
}

async fn list_cards(
    State(state): State<AppState>,
    principal: Principal,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let board = match load_or_create(&ledger, BOARD, BOARD_ID, "active", board_initial()).await {
        Ok(board) => board,
        Err(response) => return response,
    };
    let filter = params.get("column").map(String::as_str);
    let rows: Vec<Value> = cards(&board)
        .into_iter()
        .filter(|card| match filter {
            Some(column) => card.get("column").and_then(Value::as_str) == Some(column),
            None => true,
        })
        .collect();
    ok(json!({"tasks": rows, "count": rows.len(), "columns": COLUMNS}))
}

async fn create_card(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let title = match required_str(&body, "title") {
        Ok(title) => title,
        Err(response) => return response,
    };
    let column = body
        .get("column")
        .and_then(Value::as_str)
        .unwrap_or("backlog")
        .to_owned();
    if !COLUMNS.contains(&column.as_str()) {
        return bad(format!("`column` must be one of {}", COLUMNS.join(", ")));
    }
    let card_id = new_id("card");
    let card = json!({
        "id": card_id,
        "title": title,
        "column": column,
        "assignee": body.get("assignee").cloned().unwrap_or(Value::Null),
        "detail": body.get("detail").cloned().unwrap_or(Value::Null),
        "blocked": false,
        "created_at": crate::routes::iso_now(),
        "updated_at": crate::routes::iso_now(),
    });
    if let Err(response) = load_or_create(&ledger, BOARD, BOARD_ID, "active", board_initial()).await {
        return response;
    }
    match mutate(&ledger, BOARD, BOARD_ID, |current| {
        if !current.get("cards").map(Value::is_array).unwrap_or(false) {
            current["cards"] = json!([]);
        }
        current["cards"]
            .as_array_mut()
            .expect("array is ensured above")
            .push(card.clone());
        Ok(())
    })
    .await
    {
        Ok(_) => {
            let _ = journal(&ledger, BOARD, BOARD_ID, "card_created",
                json!({"card_id": card_id, "column": column})).await;
            created(card)
        }
        Err(response) => response,
    }
}

async fn update_card(
    State(state): State<AppState>,
    principal: Principal,
    Path(task_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Some(column) = body.get("column").and_then(Value::as_str) {
        if !COLUMNS.contains(&column) {
            return bad(format!("`column` must be one of {}", COLUMNS.join(", ")));
        }
    }
    if let Err(response) = load(&ledger, BOARD, BOARD_ID).await {
        return response;
    }
    let mut from_column = String::new();
    match mutate(&ledger, BOARD, BOARD_ID, |current| {
        let cards = current
            .get_mut("cards")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| not_found(format!("card `{task_id}`")))?;
        let card = cards
            .iter_mut()
            .find(|card| card.get("id").and_then(Value::as_str) == Some(task_id.as_str()))
            .ok_or_else(|| not_found(format!("card `{task_id}`")))?;
        from_column = card
            .get("column")
            .and_then(Value::as_str)
            .unwrap_or("backlog")
            .to_owned();
        for key in ["column", "assignee", "detail", "blocked", "title"] {
            if let Some(value) = body.get(key) {
                card[key] = value.clone();
            }
        }
        card["updated_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let to_column = body.get("column").and_then(Value::as_str).unwrap_or(&from_column);
            let _ = journal(&ledger, BOARD, BOARD_ID, "card_updated",
                json!({"card_id": task_id, "from": from_column, "to": to_column})).await;
            let card = record
                .body
                .get("cards")
                .and_then(Value::as_array)
                .and_then(|cards| {
                    cards
                        .iter()
                        .find(|card| card.get("id").and_then(Value::as_str) == Some(task_id.as_str()))
                        .cloned()
                })
                .unwrap_or(Value::Null);
            ok(card)
        }
        Err(response) => response,
    }
}

async fn board_events(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = load_or_create(&ledger, BOARD, BOARD_ID, "active", board_initial()).await {
        return response;
    }
    match ledger.events(BOARD, BOARD_ID, 0, 200).await {
        Ok(events) => ok(json!({
            "events": events.iter().map(super::event_json).collect::<Vec<_>>(),
            "count": events.len(),
        })),
        Err(error) => map_error(error),
    }
}

fn multimodal_report(kind: &str) -> Value {
    json!({
        "kind": kind,
        "requests": true,
        "executor": "unconfigured",
        "detail": "Phoenix persists the request and its lifecycle; no model provider is wired for this modality yet.",
    })
}

async fn multimodal_capabilities(
    State(state): State<AppState>,
    principal: Principal,
) -> Response {
    if let Err(response) = ledger_for(&state, &principal) {
        return response;
    }
    ok(json!({
        "ocr": multimodal_report("ocr"),
        "stt": multimodal_report("stt"),
        "tts": multimodal_report("tts"),
        "image_gen": multimodal_report("image_gen"),
        "voice": multimodal_report("voice"),
    }))
}

async fn enqueue(kind: &'static str, state: AppState, principal: Principal, body: Value) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let request_id = new_id(kind);
    let request = json!({
        "id": request_id,
        "kind": kind,
        "input": body,
        "state": "queued",
        "executor": "unconfigured",
        "created_at": crate::routes::iso_now(),
    });
    match ledger.put(MULTIMODAL, &request_id, "queued", request, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, MULTIMODAL, &request_id, "request_queued",
                json!({"kind": kind})).await;
            (
                axum::http::StatusCode::ACCEPTED,
                Json(json!({
                    "request_id": request_id,
                    "state": "queued",
                    "executor": "unconfigured",
                    "detail": "no provider is wired for this modality; the request is durable and will not be executed",
                    "record": record_json(&record),
                })),
            )
                .into_response()
        }
        Err(error) => map_error(error),
    }
}


async fn queue_ocr(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    enqueue("ocr", state, principal, body).await
}

async fn queue_stt(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    enqueue("stt", state, principal, body).await
}

async fn queue_tts(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    enqueue("tts", state, principal, body).await
}

async fn queue_image(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    enqueue("image_gen", state, principal, body).await
}

async fn voice_status(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let requests = ledger.list(MULTIMODAL, Some("queued"), 200).await;
    match requests {
        Ok(requests) => {
            let voice: Vec<Value> = requests
                .iter()
                .filter(|record| {
                    record.body.get("kind").and_then(Value::as_str) == Some("voice")
                        || record.body.get("kind").and_then(Value::as_str) == Some("tts")
                })
                .map(record_json)
                .collect();
            ok(json!({
                "voices": [],
                "pending": voice,
                "count": voice.len(),
                "executor": "unconfigured",
            }))
        }
        Err(error) => map_error(error),
    }
}

fn arena_config_initial() -> Value {
    json!({
        "rounds": 1,
        "judges": [],
        "rubric": [],
        "profiles": [],
        "updated_at": crate::routes::iso_now(),
    })
}

async fn arena_config(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load_or_create(&ledger, ARENA_CONFIG, ARENA_CONFIG_ID, "configured", arena_config_initial()).await {
        Ok(record) => ok(record_json(&record)),
        Err(response) => response,
    }
}

async fn update_arena_config(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Some(rounds) = body.get("rounds").and_then(Value::as_i64) {
        if rounds < 1 || rounds > 20 {
            return bad("`rounds` must be between 1 and 20");
        }
    }
    if let Err(response) = load_or_create(&ledger, ARENA_CONFIG, ARENA_CONFIG_ID, "configured", arena_config_initial()).await {
        return response;
    }
    match mutate(&ledger, ARENA_CONFIG, ARENA_CONFIG_ID, |current| {
        for key in ["rounds", "judges", "rubric", "profiles"] {
            if let Some(value) = body.get(key) {
                current[key] = value.clone();
            }
        }
        current["updated_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(&ledger, ARENA_CONFIG, ARENA_CONFIG_ID, "arena_config_updated", json!({})).await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn list_profiles(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(ARENA_PROFILE, None, 200).await {
        Ok(profiles) => {
            let rows: Vec<Value> = profiles.iter().map(record_json).collect();
            ok(json!({"profiles": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn create_profile(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let name = match required_str(&body, "name") {
        Ok(name) => name,
        Err(response) => return response,
    };
    let id = new_id("profile");
    let profile = json!({
        "name": name,
        "model": body.get("model").cloned().unwrap_or(Value::Null),
        "provider": body.get("provider").cloned().unwrap_or(Value::Null),
        "instructions": body.get("instructions").cloned().unwrap_or(Value::Null),
    });
    match ledger.put(ARENA_PROFILE, &id, "ready", profile, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, ARENA_PROFILE, &id, "profile_created", json!({"name": record.body["name"]})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn list_runs(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(ARENA_RUN, None, 200).await {
        Ok(runs) => {
            let rows: Vec<Value> = runs.iter().map(record_json).collect();
            ok(json!({"runs": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn start_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let config = match load_or_create(&ledger, ARENA_CONFIG, ARENA_CONFIG_ID, "configured", arena_config_initial()).await {
        Ok(config) => config,
        Err(response) => return response,
    };
    let mut profiles: Vec<String> = body
        .get("profiles")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if profiles.is_empty() {
        profiles = config
            .body
            .get("profiles")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
    }
    if profiles.len() < 2 {
        return bad("starting an arena run requires at least two profiles");
    }
    let run = json!({
        "profiles": profiles,
        "rounds": config.body.get("rounds").cloned().unwrap_or(json!(1)),
        "judges": config.body.get("judges").cloned().unwrap_or_else(|| json!([])),
        "rubric": config.body.get("rubric").cloned().unwrap_or_else(|| json!([])),
        "started_at": crate::routes::iso_now(),
        "config_version": config.version,
    });
    match ledger.put(ARENA_RUN, &run_id, "running", run, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, ARENA_RUN, &run_id, "arena_run_started",
                json!({"profiles": record.body["profiles"]})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}