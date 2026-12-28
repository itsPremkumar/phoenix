use std::collections::BTreeMap;

use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{header, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};

use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::capability_ledger::CapabilityLedger;

use super::{
    bad, conflict, created, journal, ledger_for, load, map_error, mutate, new_id, not_found, ok,
    record_json, required_str, unprocessable,
};
use crate::AppState;

const BOARD: &str = "company_board";
const BOARD_ID: &str = "board";
const ATTENDANCE: &str = "company_attendance";
const ATTENDANCE_ID: &str = "attendance";
const MULTIMODAL: &str = "multimodal_request";
const MAX_STT_UPLOAD_BYTES: usize = 25 * 1024 * 1024;
const MAX_STT_REQUEST_BYTES: usize = 26 * 1024 * 1024;
const MAX_OCR_REQUEST_BYTES: usize = 9 * 1024 * 1024;
const MAX_IMAGE_PROMPT_CHARS: usize = 4_000;
const ARENA_CONFIG: &str = "arena_config";
const ARENA_CONFIG_ID: &str = "config";
const ARENA_PROFILE: &str = "arena_profile";
const ARENA_RUN: &str = "arena_run";

const COLUMNS: [&str; 4] = ["backlog", "in_progress", "review", "done"];

/// Canonical company board column for a requested stage.
///
/// The company board models exactly [`COLUMNS`]. A stage it does not model
/// (`blocked`, `todo`, `ready`, ...) is refused by the caller with 422 rather
/// than silently coerced to `backlog`, which used to make a 200 response lie
/// about where the card was stored. The two aliases map onto real columns.
fn canonical_column(raw: &str) -> Option<&'static str> {
    let normalized = raw.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    match normalized.as_str() {
        "backlog" => Some("backlog"),
        "in_progress" | "doing" => Some("in_progress"),
        "review" | "in_review" => Some("review"),
        "done" => Some("done"),
        _ => None,
    }
}

fn unsupported_column(raw: &str) -> axum::response::Response {
    unprocessable(format!(
        "column '{raw}' is not on the company board; supported: {}",
        COLUMNS.join(", ")
    ))
}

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
        .route(
            "/api/multimodal/ocr",
            post(queue_ocr).layer(DefaultBodyLimit::max(MAX_OCR_REQUEST_BYTES)),
        )
        .route(
            "/api/multimodal/stt",
            post(queue_stt).layer(DefaultBodyLimit::max(MAX_STT_REQUEST_BYTES)),
        )
        .route("/api/multimodal/tts", post(queue_tts))
        .route("/api/multimodal/image-gen", post(queue_image))
        .route("/api/multimodal/requests", get(list_multimodal_requests))
        .route(
            "/api/multimodal/requests/{request_id}",
            get(get_multimodal_request),
        )
        .route(
            "/api/multimodal/requests/{request_id}/events",
            get(list_multimodal_request_events),
        )
        .route(
            "/api/arena/config",
            get(arena_config).put(update_arena_config),
        )
        .route(
            "/api/arena/profiles",
            get(list_profiles).post(create_profile),
        )
        .route("/api/arena/runs", get(list_runs))
        .route("/api/arena/runs/{run_id}/start", post(start_run))
}

fn board_initial() -> Value {
    json!({
        "columns": COLUMNS,
        "cards": [
            {
                "id": "card-init-1",
                "title": "Autonomous Agent Swarm Initialization",
                "column": "done",
                "status": "done",
                "assignee": "phoenix",
                "detail": "Core worker fleet and routing verification.",
                "description": "Core worker fleet and routing verification.",
                "blocked": false,
                "created_at": crate::routes::iso_now(),
                "updated_at": crate::routes::iso_now(),
            },
            {
                "id": "card-init-2",
                "title": "Kanban Board Reactive Sync Engine",
                "column": "in_progress",
                "status": "in_progress",
                "assignee": "coder",
                "detail": "Real-time task synchronization across board columns.",
                "description": "Real-time task synchronization across board columns.",
                "blocked": false,
                "created_at": crate::routes::iso_now(),
                "updated_at": crate::routes::iso_now(),
            },
            {
                "id": "card-init-3",
                "title": "Multi-Agent Parity Verification",
                "column": "review",
                "status": "review",
                "assignee": "reviewer",
                "detail": "Review task claims, memory, and company OS work items.",
                "description": "Review task claims, memory, and company OS work items.",
                "blocked": false,
                "created_at": crate::routes::iso_now(),
                "updated_at": crate::routes::iso_now(),
            },
            {
                "id": "card-init-4",
                "title": "Long-Horizon Strategy Planning",
                "column": "backlog",
                "status": "backlog",
                "assignee": "researcher",
                "detail": "Autonomous goal synthesis and recursive decomposition.",
                "description": "Autonomous goal synthesis and recursive decomposition.",
                "blocked": false,
                "created_at": crate::routes::iso_now(),
                "updated_at": crate::routes::iso_now(),
            }
        ],
    })
}

async fn load_or_create(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    collection: &str,
    id: &str,
    state: &str,
    initial: Value,
) -> Result<phoenix_storage_surrealdb::capability_ledger::LedgerRecord, Response> {
    for attempt in 0..2 {
        match ledger.get(collection, id).await.map_err(map_error)? {
            Some(record) => return Ok(record),
            None => match ledger
                .put(collection, id, state, initial.clone(), Some(0))
                .await
            {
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
    Err(conflict(
        "the record was created concurrently; retry the request",
    ))
}

fn cards(record: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord) -> Vec<Value> {
    record
        .body
        .get("cards")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// Read a company record without creating it.
///
/// A GET must never initialize durable state. The previous `load_or_create`
/// made every dashboard read a write: opening the company page created the
/// board and attendance rows. An absent record now reads as `None` and the
/// caller renders an honest empty projection instead.
async fn read_company_record(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    collection: &str,
    id: &str,
) -> Result<Option<phoenix_storage_surrealdb::capability_ledger::LedgerRecord>, Response> {
    ledger.get(collection, id).await.map_err(map_error)
}

async fn company_status(State(state): State<AppState>, principal: Principal) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let board = match read_company_record(&ledger, BOARD, BOARD_ID).await {
        Ok(board) => board,
        Err(response) => return response,
    };
    let cards = board.as_ref().map(cards).unwrap_or_default();
    let mut by_column: BTreeMap<String, usize> = BTreeMap::new();
    for column in COLUMNS {
        by_column.insert(column.to_owned(), 0);
    }
    for card in &cards {
        if let Some(column) = card.get("column").and_then(Value::as_str) {
            *by_column.entry(column.to_owned()).or_default() += 1;
        }
    }
    let attendance = match read_company_record(&ledger, ATTENDANCE, ATTENDANCE_ID).await {
        Ok(attendance) => attendance,
        Err(response) => return response,
    };
    ok(json!({
        "configured": board.is_some(),
        "board": {
            "columns": COLUMNS,
            "cards": cards.len(),
            "by_column": by_column,
        },
        "attendance": {
            "present": attendance
                .as_ref()
                .and_then(|record| record.body.get("present").cloned())
                .unwrap_or_else(|| json!([])),
        },
        "version": board.as_ref().map(|record| record.version),
    }))
}

async fn company_kpis(State(state): State<AppState>, principal: Principal) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let board = match read_company_record(&ledger, BOARD, BOARD_ID).await {
        Ok(board) => board,
        Err(response) => return response,
    };
    let cards = board.as_ref().map(cards).unwrap_or_default();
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
        "configured": board.is_some(),
        "cards_total": total,
        "cards_done": done,
        "cards_blocked": blocked,
        "completion_ratio": completion,
        "wip": total - done,
    }))
}

async fn attendance_status(State(state): State<AppState>, principal: Principal) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let attendance = match read_company_record(&ledger, ATTENDANCE, ATTENDANCE_ID).await {
        Ok(attendance) => attendance,
        Err(response) => return response,
    };
    let body = attendance.as_ref().map(|record| &record.body);
    ok(json!({
        "configured": attendance.is_some(),
        "present": body.and_then(|body| body.get("present").cloned()).unwrap_or_else(|| json!([])),
        "records": body.and_then(|body| body.get("records").cloned()).unwrap_or_else(|| json!([])),
        "version": attendance.as_ref().map(|record| record.version),
    }))
}

/// Project stored board cards for the list endpoint.
///
/// Each card's `column`/`status` pair is normalized (legacy rows may carry only
/// one of them), then the rows are filtered by an already-canonical stage and
/// truncated to `limit`. Filtering compares the canonical form of the stored
/// stage, so `?column=doing` matches a card stored as `in_progress` and a card
/// stored as `Doing` matches `?column=in_progress`. A stage the board does not
/// model never matches a filter; the handler refuses such a filter with 422.
fn listed_cards(cards: Vec<Value>, filter: Option<&str>, limit: usize) -> Vec<Value> {
    cards
        .into_iter()
        .map(|mut card| {
            let col = card
                .get("column")
                .and_then(Value::as_str)
                .or_else(|| card.get("status").and_then(Value::as_str))
                .unwrap_or("backlog")
                .to_string();
            card["column"] = json!(col);
            card["status"] = json!(col);
            if card.get("detail").is_none() && card.get("description").is_some() {
                card["detail"] = card["description"].clone();
            }
            if card.get("description").is_none() && card.get("detail").is_some() {
                card["description"] = card["detail"].clone();
            }
            card
        })
        .filter(|card| match filter {
            Some(column) => {
                card.get("column")
                    .and_then(Value::as_str)
                    .and_then(canonical_column)
                    == Some(column)
            }
            None => true,
        })
        .take(limit)
        .collect()
}

async fn list_cards(
    State(state): State<AppState>,
    principal: Principal,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let filter = match params.get("column") {
        Some(raw) => match canonical_column(raw) {
            Some(column) => Some(column),
            None => return unsupported_column(raw),
        },
        None => None,
    };
    let limit = phoenix_storage_surrealdb::capability_ledger::clamp_limit(
        params
            .get("limit")
            .and_then(|raw| raw.parse::<usize>().ok()),
    );
    let board = match read_company_record(&ledger, BOARD, BOARD_ID).await {
        Ok(board) => board,
        Err(response) => return response,
    };
    let rows = listed_cards(board.as_ref().map(cards).unwrap_or_default(), filter, limit);
    let count = rows.len();
    ok(json!({
        "configured": board.is_some(),
        "tasks": rows,
        "count": count,
        "columns": COLUMNS,
    }))
}

async fn create_card(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let title = match required_str(&body, "title") {
        Ok(title) => title,
        Err(response) => return response,
    };
    let raw_col = body
        .get("column")
        .or_else(|| body.get("status"))
        .and_then(Value::as_str)
        .unwrap_or("backlog");
    let column = match canonical_column(raw_col) {
        Some(column) => column.to_owned(),
        None => return unsupported_column(raw_col),
    };

    let card_id = new_id("card");
    let detail_val = body
        .get("detail")
        .cloned()
        .or_else(|| body.get("description").cloned())
        .unwrap_or(Value::Null);

    let card = json!({
        "id": card_id,
        "title": title,
        "column": column,
        "status": column,
        "assignee": body.get("assignee").cloned().unwrap_or(Value::Null),
        "detail": detail_val,
        "description": detail_val,
        "blocked": false,
        "created_at": crate::routes::iso_now(),
        "updated_at": crate::routes::iso_now(),
    });
    if let Err(response) = load_or_create(&ledger, BOARD, BOARD_ID, "active", board_initial()).await
    {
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
            let _ = journal(
                &ledger,
                BOARD,
                BOARD_ID,
                "card_created",
                json!({"card_id": card_id, "column": column}),
            )
            .await;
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
    crate::routes::require_ledger!(ledger, &state, &principal);
    let target_column = match body
        .get("column")
        .or_else(|| body.get("new_status"))
        .or_else(|| body.get("status"))
        .and_then(Value::as_str)
    {
        Some(raw) => match canonical_column(raw) {
            Some(column) => Some(column),
            None => return unsupported_column(raw),
        },
        None => None,
    };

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
        if let Some(col) = target_column {
            card["column"] = json!(col);
            card["status"] = json!(col);
        }
        for key in ["assignee", "detail", "description", "blocked", "title"] {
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
            let to_column = target_column
                .map(str::to_owned)
                .unwrap_or_else(|| from_column.clone());
            let _ = journal(
                &ledger,
                BOARD,
                BOARD_ID,
                "card_updated",
                json!({"card_id": task_id, "from": from_column, "to": to_column}),
            )
            .await;
            let card = record
                .body
                .get("cards")
                .and_then(Value::as_array)
                .and_then(|cards| {
                    cards
                        .iter()
                        .find(|card| {
                            card.get("id").and_then(Value::as_str) == Some(task_id.as_str())
                        })
                        .cloned()
                })
                .unwrap_or(Value::Null);
            ok(card)
        }
        Err(response) => response,
    }
}

async fn board_events(State(state): State<AppState>, principal: Principal) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let board = match read_company_record(&ledger, BOARD, BOARD_ID).await {
        Ok(board) => board,
        Err(response) => return response,
    };
    if board.is_none() {
        return ok(json!({"configured": false, "events": [], "count": 0}));
    }
    match ledger.events(BOARD, BOARD_ID, 0, 200).await {
        Ok(events) => ok(json!({
            "configured": true,
            "events": events.iter().map(super::event_json).collect::<Vec<_>>(),
            "count": events.len(),
        })),
        Err(error) => map_error(error),
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use phoenix_storage_surrealdb::capability_ledger::{
        CapabilityLedger, LedgerEvent, LedgerRecord,
    };
    use serde_json::Value;

    /// Ledger that can be read but fails the test if a read path writes.
    #[derive(Default)]
    pub(crate) struct ReadOnlyLedger {
        pub(crate) records: Mutex<HashMap<(String, String), LedgerRecord>>,
    }

    #[async_trait]
    impl CapabilityLedger for ReadOnlyLedger {
        fn scoped_to(&self, _owner_id: &str) -> Arc<dyn CapabilityLedger> {
            panic!("a GET must not re-scope the ledger")
        }

        async fn put(
            &self,
            collection: &str,
            record_id: &str,
            _state: &str,
            _body: Value,
            _expected_version: Option<u64>,
        ) -> phoenix_core::Result<LedgerRecord> {
            panic!("a GET must not write: put({collection}/{record_id})")
        }

        async fn get(
            &self,
            collection: &str,
            record_id: &str,
        ) -> phoenix_core::Result<Option<LedgerRecord>> {
            Ok(self
                .records
                .lock()
                .unwrap()
                .get(&(collection.to_owned(), record_id.to_owned()))
                .cloned())
        }

        async fn list(
            &self,
            _collection: &str,
            _state: Option<&str>,
            _limit: usize,
        ) -> phoenix_core::Result<Vec<LedgerRecord>> {
            panic!("a GET must not list through this fake")
        }

        async fn delete(&self, collection: &str, record_id: &str) -> phoenix_core::Result<bool> {
            panic!("a GET must not delete: delete({collection}/{record_id})")
        }

        async fn append_event(
            &self,
            collection: &str,
            record_id: &str,
            _kind: &str,
            _body: Value,
        ) -> phoenix_core::Result<LedgerEvent> {
            panic!("a GET must not append an event: {collection}/{record_id}")
        }

        async fn events(
            &self,
            _collection: &str,
            _record_id: &str,
            _after_seq: u64,
            _limit: usize,
        ) -> phoenix_core::Result<Vec<LedgerEvent>> {
            panic!("a GET must not read events through this fake")
        }
    }
}

#[cfg(test)]
mod kanban_contract_tests {
    use super::test_support::ReadOnlyLedger;
    use super::{canonical_column, listed_cards, read_company_record};
    use phoenix_storage_surrealdb::capability_ledger::CapabilityLedger;
    use serde_json::json;
    use std::sync::Arc;

    #[test]
    fn the_company_board_refuses_stages_it_does_not_model() {
        assert_eq!(canonical_column("backlog"), Some("backlog"));
        assert_eq!(canonical_column(" Doing "), Some("in_progress"));
        assert_eq!(canonical_column("in-review"), Some("review"));
        assert_eq!(canonical_column("DONE"), Some("done"));
        for unmodelled in ["blocked", "todo", "ready", "verifying", ""] {
            assert_eq!(
                canonical_column(unmodelled),
                None,
                "'{unmodelled}' must be refused, not coerced"
            );
        }
    }

    #[test]
    fn kanban_list_filter_uses_the_stage_parser_and_honours_limit() {
        let cards = vec![
            json!({"id": "a", "column": "in_progress"}),
            json!({"id": "b", "status": "Doing"}),
            json!({"id": "c", "column": "done"}),
            json!({"id": "d", "column": "blocked"}),
        ];
        for query in ["doing", " Doing ", "in-progress", "IN_PROGRESS"] {
            let filter = canonical_column(query).expect("the query stage is modelled");
            let rows = listed_cards(cards.clone(), Some(filter), 100);
            assert_eq!(
                rows.len(),
                2,
                "'{query}' must match both stored spellings, not compare exact strings"
            );
        }
        assert_eq!(listed_cards(cards.clone(), Some("done"), 100).len(), 1);
        // An unmodelled stored stage stays visible unfiltered but matches nothing.
        assert_eq!(listed_cards(cards.clone(), None, 100).len(), 4);
        // `limit` truncates after filtering.
        assert_eq!(listed_cards(cards.clone(), Some("in_progress"), 1).len(), 1);
        assert_eq!(listed_cards(cards, None, 2).len(), 2);
    }

    #[test]
    fn listed_cards_keep_the_detail_and_description_pair_in_sync() {
        let rows = listed_cards(
            vec![json!({"column": "done", "description": "why"})],
            None,
            100,
        );
        assert_eq!(rows[0]["detail"], json!("why"));
        assert_eq!(rows[0]["column"], json!("done"));
        assert_eq!(rows[0]["status"], json!("done"));
    }

    #[tokio::test]
    async fn a_company_get_never_creates_the_records_it_reads() {
        let ledger: Arc<dyn CapabilityLedger> = Arc::new(ReadOnlyLedger::default());
        for (collection, id) in [
            ("company_board", "board"),
            ("company_attendance", "attendance"),
        ] {
            let record = read_company_record(&ledger, collection, id).await;
            assert!(
                matches!(record, Ok(None)),
                "a missing {collection} must read as absent, not be created"
            );
        }
    }
}

#[cfg(test)]
mod multimodal_ocr_contract_tests {
    use super::{ocr_capability_row, vision_ocr_row};
    use phoenix_tools::ocr::LocalOcrSettings;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT_DIR: AtomicU32 = AtomicU32::new(0);

    fn complete_model_dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-ocr-contract-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create model dir");
        for name in ["det.onnx", "rec.onnx"] {
            std::fs::write(dir.join(name), b"model").expect("write model");
        }
        dir
    }

    #[test]
    fn a_configured_local_engine_is_the_ocr_capability_row() {
        let dir = complete_model_dir();
        let settings = LocalOcrSettings::new(true, Some(&dir.display().to_string()), 2);

        let row = ocr_capability_row(&settings, false);
        assert_eq!(row["engine"], "ocrs");
        assert_eq!(row["tier"], "T0");
        assert_eq!(row["status"], "available");

        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn local_ocr_without_models_is_not_configured_and_names_the_dir() {
        let settings = LocalOcrSettings::new(true, None, 2);
        let row = ocr_capability_row(&settings, false);
        assert_eq!(row["engine"], "ocrs");
        assert_eq!(row["status"], "not_configured");
        let detail = row["detail"].as_str().expect("detail is a string");
        assert!(detail.contains("ocr_models_dir"), "{detail}");
    }

    #[test]
    fn the_vision_row_is_untouched_when_local_ocr_is_off() {
        let settings = LocalOcrSettings::new(false, None, 2);
        let row = ocr_capability_row(&settings, true);
        assert_eq!(row, vision_ocr_row(true));
        assert_eq!(row["engine"], "phoenix_vision_model");
        assert_eq!(row["tier"], "T1");
        assert_eq!(row["status"], "available");
        assert_eq!(
            ocr_capability_row(&settings, false)["status"],
            "not_configured"
        );
    }
}

fn valid_http_endpoint(endpoint: Option<&str>) -> bool {
    endpoint.is_some_and(|endpoint| {
        url::Url::parse(endpoint.trim())
            .is_ok_and(|url| matches!(url.scheme(), "https" | "http") && url.host_str().is_some())
    })
}

fn configured_tts(state: &AppState) -> bool {
    (state.config.tools.tts && valid_http_endpoint(state.config.tools.tts_endpoint.as_deref()))
        || local_speech_available(state)
}

fn configured_stt(state: &AppState) -> bool {
    (state.config.tools.stt && valid_http_endpoint(state.config.tools.stt_endpoint.as_deref()))
        || local_speech_available(state)
}

fn local_speech_available(state: &AppState) -> bool {
    state
        .tools
        .runtime_service::<phoenix_tools::audio::LocalSpeech>()
        .is_some()
}

/// The local, in-process speech engines the voice plugin installed on the tool
/// registry, if any. One instance serves every route; cloning it is cheap
/// (`Arc` engines) and never loads the models twice.
fn local_speech(state: &AppState) -> Option<phoenix_tools::audio::LocalSpeech> {
    state
        .tools
        .runtime_service::<phoenix_tools::audio::LocalSpeech>()
        .map(|speech| speech.as_ref().clone())
}

/// One speech capability row: the local engine first, then the configured
/// HTTP provider, then an honest not-configured row naming both ways to
/// enable it.
fn speech_capability_row(kind: &str, local: bool, remote_configured: bool) -> Value {
    let (tier, engine, status, executor, detail) = if local {
        (
            "T0",
            "sherpa",
            "available",
            "local_speech_engine",
            "The local speech engine is configured; inference runs on this machine and no audio leaves it.",
        )
    } else if remote_configured {
        (
            "T1",
            "phoenix_openai_compatible",
            "available",
            "configured_endpoint",
            "A configured OpenAI-compatible endpoint is available; endpoint reachability is not probed.",
        )
    } else {
        (
            "T1",
            "phoenix_openai_compatible",
            "not_configured",
            "unconfigured",
            if kind == "stt" {
                "Configure tools.stt=true and tools.stt_endpoint, or enable tools.speech_local with models, to enable transcription."
            } else {
                "Configure tools.tts=true and tools.tts_endpoint, or enable tools.speech_local with models, to enable speech synthesis."
            },
        )
    };
    json!({
        "kind": kind,
        "capability": kind,
        "tier": tier,
        "engine": engine,
        "status": status,
        "requests": true,
        "executor": executor,
        "detail": detail,
    })
}

fn configured_ocr(state: &AppState) -> bool {
    state.config.tools.vision && vision_model_id(state).is_some()
}

fn local_ocr_settings(state: &AppState) -> phoenix_tools::ocr::LocalOcrSettings {
    phoenix_tools::ocr::LocalOcrSettings::new(
        state.config.tools.ocr_local,
        state.config.tools.ocr_models_dir.as_deref(),
        state.config.tools.ocr_threads,
    )
}

/// The OCR capability row: the local engine when `tools.ocr_local` is on,
/// otherwise the existing vision-model row unchanged.
fn ocr_capability_row(
    settings: &phoenix_tools::ocr::LocalOcrSettings,
    vision_configured: bool,
) -> Value {
    if !settings.enabled {
        return vision_ocr_row(vision_configured);
    }
    match settings.resolve() {
        Ok(Some(files)) => phoenix_tools::ocr::local_capability_row(
            true,
            &format!(
                "The local OCR engine is configured; models resolve from {}. Inference runs on this machine and provider reachability is not probed.",
                files.directory().display()
            ),
        ),
        Ok(None) => vision_ocr_row(vision_configured),
        Err(error) => phoenix_tools::ocr::local_capability_row(
            false,
            &format!("Local OCR is enabled but its models are not available: {error}"),
        ),
    }
}

fn vision_ocr_row(vision_configured: bool) -> Value {
    json!({
        "kind": "ocr",
        "capability": "ocr",
        "tier": "T1",
        "engine": "phoenix_vision_model",
        "status": if vision_configured { "available" } else { "not_configured" },
        "requests": true,
        "executor": if vision_configured { "configured_vision_model" } else { "unconfigured" },
        "detail": if vision_configured {
            "Image text extraction uses the configured vision model; provider reachability is not probed."
        } else {
            "Enable tools.vision and configure tools.vision_model to enable image text extraction."
        },
    })
}

fn vision_model_id(state: &AppState) -> Option<&str> {
    state
        .config
        .tools
        .vision_model
        .as_deref()
        .or(state.config.default_model.as_deref())
        .filter(|model| !model.trim().is_empty())
}

fn configured_image_generation(state: &AppState) -> bool {
    state.config.tools.image_generation
        && state
            .config
            .tools
            .image_model
            .as_deref()
            .is_some_and(|model| !model.trim().is_empty())
}

fn valid_image_size(size: &str) -> bool {
    let Some((width, height)) = size.split_once('x') else {
        return false;
    };
    if width.is_empty()
        || height.is_empty()
        || width.len() > 4
        || height.len() > 4
        || !width.bytes().all(|byte| byte.is_ascii_digit())
        || !height.bytes().all(|byte| byte.is_ascii_digit())
    {
        return false;
    }
    matches!(width.parse::<u32>(), Ok(value) if (64..=4096).contains(&value))
        && matches!(height.parse::<u32>(), Ok(value) if (64..=4096).contains(&value))
}

fn ocr_media_type(suffix: &str) -> Option<&'static str> {
    match suffix {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        _ => None,
    }
}

fn stt_media_type(suffix: &str) -> Option<&'static str> {
    match suffix {
        "wav" => Some("audio/wav"),
        "mp3" => Some("audio/mpeg"),
        "m4a" => Some("audio/mp4"),
        "ogg" => Some("audio/ogg"),
        "flac" => Some("audio/flac"),
        "opus" => Some("audio/opus"),
        "webm" => Some("audio/webm"),
        _ => None,
    }
}

fn valid_tts_voice(voice: &str) -> bool {
    !voice.is_empty()
        && voice.len() <= 64
        && voice
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn supported_tts_engine(engine: &str) -> bool {
    matches!(
        engine,
        "phoenix_openai_compatible" | "openai_compatible" | "sherpa"
    )
}

async fn begin_multimodal_execution(
    state: &AppState,
    principal: &Principal,
    kind: &str,
    input: Value,
) -> Result<phoenix_storage_surrealdb::capability_ledger::LedgerRecord, Response> {
    let ledger = ledger_for(state, principal)?;
    let request_id = new_id(kind);
    let now = crate::routes::iso_now();
    let body = json!({
        "id": request_id,
        "kind": kind,
        "input": input,
        "state": "running",
        "executor": "phoenix_configured_provider",
        "created_at": now,
    });
    ledger
        .put_and_append_event(
            MULTIMODAL,
            &request_id,
            "running",
            body,
            Some(0),
            "execution_started",
            json!({"kind": kind}),
        )
        .await
        .map(|(record, _)| record)
        .map_err(map_error)
}

async fn finish_multimodal_execution(
    state: &AppState,
    principal: &Principal,
    record: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
    status: &str,
    result: Value,
) -> Result<(), Response> {
    let ledger = ledger_for(state, principal)?;
    let mut body = record.body.clone();
    body["state"] = json!(status);
    body["result"] = result.clone();
    body["completed_at"] = json!(crate::routes::iso_now());
    ledger
        .put_and_append_event(
            &record.collection,
            &record.record_id,
            status,
            body,
            Some(record.version),
            if status == "succeeded" {
                "execution_succeeded"
            } else {
                "execution_failed"
            },
            result,
        )
        .await
        .map(|_| ())
        .map_err(map_error)
}

async fn fail_multimodal_provider(
    state: &AppState,
    principal: &Principal,
    record: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
    capability: &str,
    engine: &str,
    message: &str,
) -> Response {
    if let Err(response) = finish_multimodal_execution(
        state,
        principal,
        record,
        "failed",
        json!({"error": "provider_request_failed"}),
    )
    .await
    {
        return response;
    }
    multimodal_provider_failure(capability, engine, message)
}

async fn multimodal_capabilities(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Read,
    ) {
        return response;
    }
    let local_speech_engine = local_speech_available(&state);
    let remote_tts =
        state.config.tools.tts && valid_http_endpoint(state.config.tools.tts_endpoint.as_deref());
    let remote_stt =
        state.config.tools.stt && valid_http_endpoint(state.config.tools.stt_endpoint.as_deref());
    let tts_configured = remote_tts || local_speech_engine;
    let stt_configured = remote_stt || local_speech_engine;
    let ocr = ocr_capability_row(&local_ocr_settings(&state), configured_ocr(&state));
    let stt = speech_capability_row("stt", local_speech_engine, remote_stt);
    let tts = speech_capability_row("tts", local_speech_engine, remote_tts);
    let image_gen_configured = configured_image_generation(&state);
    let image_gen = json!({
        "kind": "image_gen",
        "capability": "image_gen",
        "tier": "T1",
        "engine": "phoenix_image_model",
        "status": if image_gen_configured { "available" } else { "not_configured" },
        "requests": true,
        "executor": if image_gen_configured { "configured_image_model" } else { "unconfigured" },
        "detail": if image_gen_configured {
            "Image generation uses the configured Phoenix image model; provider reachability is not probed."
        } else {
            "Enable tools.image_generation and configure tools.image_model to enable image generation."
        },
    });
    let voice = json!({
        "kind": "voice",
        "capability": "voice",
        "tier": "T3",
        "engine": "unconfigured",
        "status": "not_configured",
        "requests": true,
        "executor": "unconfigured",
        "enabled": tts_configured || stt_configured,
        "tts": {
            "autoplay": null,
            "voice": state.config.tools.tts_voice,
        },
        "stt": {
            "model_size": state.config.tools.stt_model,
            "language": null,
        },
        "detail": "Capability status reflects configuration only; provider reachability is not probed.",
    });
    let mut rows = vec![ocr.clone(), stt.clone(), image_gen.clone(), voice.clone()];
    rows.push(tts.clone());
    ok(json!({
        "rows": rows,
        "ocr": ocr,
        "stt": stt,
        "tts": tts,
        "image_gen": image_gen,
        "voice": voice,
        "note": "Phoenix reports configured providers without making an outbound probe.",
    }))
}

async fn queue_ocr(
    State(state): State<AppState>,
    principal: Principal,
    mut multipart: Multipart,
) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Create,
    ) {
        return response;
    }
    let mut upload: Option<(&'static str, Vec<u8>)> = None;
    loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(_) => {
                return crate::api_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "invalid multipart image upload",
                );
            }
        };
        if field.name().unwrap_or_default() != "image" {
            continue;
        }
        if upload.is_some() {
            return crate::api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "exactly one image file is supported",
            );
        }
        let filename = field.file_name().unwrap_or_default().to_owned();
        let suffix = filename
            .rsplit_once('.')
            .map(|(_, suffix)| suffix.to_ascii_lowercase())
            .unwrap_or_default();
        let Some(media_type) = ocr_media_type(&suffix) else {
            return crate::api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "unsupported image type; supported: png, jpg, jpeg, webp, bmp, gif",
            );
        };
        let bytes = match field.bytes().await {
            Ok(bytes) if !bytes.is_empty() => bytes,
            Ok(_) => {
                return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "image upload is empty");
            }
            Err(_) => {
                return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "invalid image upload");
            }
        };
        if bytes.len() > phoenix_tools::vision::MAX_VISION_IMAGE_BYTES {
            return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "image exceeds 8 MiB");
        }
        upload = Some((media_type, bytes.to_vec()));
    }
    let Some((media_type, bytes)) = upload else {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "multipart field 'image' is required",
        );
    };
    let execution = match begin_multimodal_execution(
        &state,
        &principal,
        "ocr",
        json!({"media_type": media_type, "image_bytes": bytes.len()}),
    )
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };
    let mut attempts: Vec<Value> = Vec::new();

    // Local-first: the in-process engine runs before tesseract/vision and its
    // failure is a recorded row, never a silent fallback.
    let settings = local_ocr_settings(&state);
    if settings.enabled {
        match run_local_ocr(&settings, &bytes).await {
            Ok(lines) if !lines.is_empty() => {
                let text = lines
                    .iter()
                    .map(|line| line.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                attempts.push(json!({
                    "tier": phoenix_tools::ocr::LOCAL_TIER,
                    "engine": phoenix_tools::ocr::LOCAL_ENGINE,
                    "error": "",
                    "detail": "served by the local OCR engine",
                    "retryable": null,
                }));
                if let Err(response) = finish_multimodal_execution(
                    &state,
                    &principal,
                    &execution,
                    "succeeded",
                    json!({
                        "engine": phoenix_tools::ocr::LOCAL_ENGINE,
                        "text_characters": text.chars().count(),
                    }),
                )
                .await
                {
                    return response;
                }
                return local_ocr_response(&execution.record_id, &text, attempts);
            }
            Ok(_) => attempts.push(json!({
                "tier": phoenix_tools::ocr::LOCAL_TIER,
                "engine": phoenix_tools::ocr::LOCAL_ENGINE,
                "error": "EngineError",
                "detail": "the local OCR engine returned no text",
                "retryable": false,
            })),
            Err(error) => attempts.push(json!({
                "tier": phoenix_tools::ocr::LOCAL_TIER,
                "engine": phoenix_tools::ocr::LOCAL_ENGINE,
                "error": "EngineError",
                "detail": error.to_string(),
                "retryable": false,
            })),
        }
    }

    if configured_ocr(&state) {
        let Some(model) = vision_model_id(&state) else {
            return multimodal_unavailable("ocr", "no vision model is configured");
        };
        let prompt = "Extract all visible text from this image exactly. Preserve line breaks and reading order. If no text is visible, say that no text is visible.";
        match phoenix_tools::vision::analyze(&state.models, model, media_type, &bytes, prompt).await
        {
            Ok(text) => {
                attempts.push(json!({
                    "tier": "T1", "engine": "phoenix_vision_model", "error": "",
                    "detail": "served by the configured vision model", "retryable": null,
                }));
                if let Err(response) = finish_multimodal_execution(
                    &state,
                    &principal,
                    &execution,
                    "succeeded",
                    json!({"engine": "phoenix_vision_model", "text_characters": text.chars().count()}),
                )
                .await
                {
                    return response;
                }
                ok(json!({
                    "ok": true,
                    "request_id": execution.record_id,
                    "text": text,
                    "engine": "phoenix_vision_model",
                    "tier": "T1",
                    "attempts": attempts,
                    "note": "Text extraction used the configured Phoenix vision model.",
                }))
            }
            Err(_) => {
                tracing::warn!(
                    "configured OCR vision model did not return text; advancing to the local tier"
                );
                attempts.push(json!({
                    "tier": "T1", "engine": "phoenix_vision_model", "error": "VisionModelNoText",
                    "detail": "the configured vision provider did not return extracted text",
                    "retryable": true,
                }));
                ocr_local_tier(&state, &principal, &execution, &bytes, attempts).await
            }
        }
    } else {
        attempts.push(json!({
            "tier": "T1", "engine": "phoenix_vision_model", "error": "not_configured",
            "detail": "enable tools.vision and configure tools.vision_model to enable image text extraction",
            "retryable": null,
        }));
        ocr_local_tier(&state, &principal, &execution, &bytes, attempts).await
    }
}

/// Run the shared local engine on the blocking pool.
async fn run_local_ocr(
    settings: &phoenix_tools::ocr::LocalOcrSettings,
    bytes: &[u8],
) -> Result<Vec<phoenix_tools::ocr::OcrLine>, phoenix_tools::ocr::OcrError> {
    let files = settings
        .resolve()?
        .ok_or_else(|| phoenix_tools::ocr::OcrError::NotConfigured {
            detail: "local OCR is disabled".to_string(),
        })?;
    let engine = phoenix_tools::ocr::shared_engine(&files, settings.threads)?;
    let image = bytes.to_vec();
    match tokio::task::spawn_blocking(move || engine.recognize(&image)).await {
        Ok(result) => result,
        Err(error) => Err(phoenix_tools::ocr::OcrError::Inference {
            reason: format!("the local OCR worker did not run: {error}"),
        }),
    }
}

fn local_ocr_response(request_id: &str, text: &str, attempts: Vec<Value>) -> Response {
    let body = json!({
        "ok": true,
        "request_id": request_id,
        "text": text,
        "engine": phoenix_tools::ocr::LOCAL_ENGINE,
        "tier": phoenix_tools::ocr::LOCAL_TIER,
        "attempts": attempts,
        "note": "Text extraction used the local OCR engine.",
    });
    (
        [
            (
                HeaderName::from_static("x-alpha-engine"),
                HeaderValue::from_static(phoenix_tools::ocr::LOCAL_ENGINE),
            ),
            (
                HeaderName::from_static("x-alpha-tier"),
                HeaderValue::from_static(phoenix_tools::ocr::LOCAL_TIER),
            ),
        ],
        Json(body),
    )
        .into_response()
}

async fn ocr_local_tier(
    state: &AppState,
    principal: &Principal,
    execution: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
    bytes: &[u8],
    mut attempts: Vec<Value>,
) -> Response {
    attempts.push(json!({
        "tier": "T2", "engine": "(none)", "error": "skipped_no_provider",
        "detail": "no keyless OCR provider ships with Phoenix",
        "retryable": null,
    }));
    let config = phoenix_tools::ocr::LocalOcrConfig {
        tesseract_binary: state.config.tools.ocr_tesseract_binary.clone(),
    };
    let image = bytes.to_vec();
    let outcome = tokio::task::spawn_blocking(move || {
        phoenix_tools::ocr::ocr_local_production(&config, &image)
    })
    .await
    .unwrap_or_else(|error| phoenix_tools::ocr::LocalOcrOutcome::Exhausted {
        rows: vec![phoenix_tools::ocr::attempt_row(
            "T3",
            "tesseract",
            "EngineError",
            &format!("the local OCR tier could not run: {error}"),
            Some(false),
        )],
    });
    attempts.extend(outcome.rows().iter().cloned());
    match &outcome {
        phoenix_tools::ocr::LocalOcrOutcome::Extracted { text, engine, .. } => {
            if let Err(response) = finish_multimodal_execution(
                state,
                principal,
                execution,
                "succeeded",
                json!({"engine": engine, "text_characters": text.chars().count()}),
            )
            .await
            {
                return response;
            }
            ok(json!({
                "ok": true,
                "request_id": execution.record_id,
                "text": text,
                "engine": engine,
                "tier": "T3",
                "attempts": attempts,
                "note": format!("Text extraction used the local {engine} engine after the configured tier could not serve."),
            }))
        }
        _ => {
            let reason = match outcome {
                phoenix_tools::ocr::LocalOcrOutcome::NotInstalled { .. } => {
                    "no local OCR engine is installed; install tesseract or configure tools.vision to enable extraction".to_string()
                }
                _ => "every OCR engine failed or produced no text; see the attempt walk".to_string(),
            };
            if let Err(response) = finish_multimodal_execution(
                state,
                principal,
                execution,
                "failed",
                json!({"reason": reason}),
            )
            .await
            {
                return response;
            }
            crate::api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("OCR could not extract text: {reason}"),
            )
        }
    }
}

async fn queue_stt(
    State(state): State<AppState>,
    principal: Principal,
    mut multipart: Multipart,
) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Create,
    ) {
        return response;
    }
    if !configured_stt(&state) {
        return multimodal_unavailable(
            "stt",
            "configure tools.stt=true and tools.stt_endpoint, or enable tools.speech_local with models, to enable transcription",
        );
    }

    let mut upload: Option<(String, &'static str, Vec<u8>)> = None;
    loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(_) => {
                return crate::api_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "invalid multipart audio upload",
                );
            }
        };
        let name = field.name().unwrap_or_default().to_owned();
        if name != "audio" {
            continue;
        }
        if upload.is_some() {
            return crate::api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "exactly one audio file is supported",
            );
        }
        let filename = field.file_name().unwrap_or_default().to_owned();
        let suffix = filename
            .rsplit_once('.')
            .map(|(_, suffix)| suffix.to_ascii_lowercase())
            .unwrap_or_default();
        let Some(media_type) = stt_media_type(&suffix) else {
            return crate::api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "unsupported audio type; supported: wav, mp3, m4a, ogg, flac, opus, webm",
            );
        };
        let bytes = match field.bytes().await {
            Ok(bytes) if !bytes.is_empty() => bytes,
            Ok(_) => {
                return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "audio upload is empty");
            }
            Err(_) => {
                return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "invalid audio upload");
            }
        };
        if bytes.len() > MAX_STT_UPLOAD_BYTES {
            return crate::api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "audio file exceeds 25 MiB",
            );
        }
        upload = Some((suffix, media_type, bytes.to_vec()));
    }
    let Some((suffix, media_type, bytes)) = upload else {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "multipart field 'audio' is required",
        );
    };
    let execution = match begin_multimodal_execution(
        &state,
        &principal,
        "stt",
        json!({"suffix": suffix, "media_type": media_type, "audio_bytes": bytes.len()}),
    )
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };
    let audio_config = phoenix_tools::audio::AudioConfig {
        stt_endpoint: state.config.tools.stt_endpoint.clone(),
        stt_model: state.config.tools.stt_model.clone(),
        stt_api_key: state
            .config
            .tools
            .stt_api_key
            .as_ref()
            .filter(|secret| !secret.is_empty())
            .map(|secret| secret.expose().to_owned()),
        local: local_speech(&state),
        ..phoenix_tools::audio::AudioConfig::default()
    };
    let transcript = match phoenix_tools::audio::transcribe_with_report(
        &audio_config,
        &format!("audio.{suffix}"),
        media_type,
        &bytes,
        None,
        None,
    )
    .await
    {
        Ok(transcript) => transcript,
        Err(error) => {
            tracing::warn!(%error, "no speech engine returned a transcript");
            return fail_multimodal_provider(
                &state,
                &principal,
                &execution,
                "stt",
                "speech_chain",
                "no transcription engine produced a transcript; see the server log for the engine errors",
            )
            .await;
        }
    };
    if let Err(response) = finish_multimodal_execution(
        &state,
        &principal,
        &execution,
        "succeeded",
        json!({"engine": transcript.engine, "transcript_characters": transcript.text.chars().count()}),
    )
    .await
    {
        return response;
    }
    ok(json!({
        "ok": true,
        "request_id": execution.record_id,
        "text": transcript.text,
        "language": Value::Null,
        "engine": transcript.engine,
        "tier": transcript.tier,
        "attempts": [],
        "note": if transcript.tier == phoenix_tools::audio::LOCAL_TIER {
            "Transcription used the local speech engine."
        } else {
            "Transcription used the configured OpenAI-compatible endpoint."
        },
    }))
}

async fn queue_tts(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<TtsRequest>,
) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Create,
    ) {
        return response;
    }
    let text = body.text.trim();
    if text.is_empty() {
        return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "text is required");
    }
    if text.chars().count() > 4_000 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "text exceeds 4000 characters",
        );
    }
    if let Some(voice) = body.voice.as_deref() {
        if !valid_tts_voice(voice) {
            return crate::api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "voice must contain 1 to 64 ASCII letters, digits, underscores, or hyphens",
            );
        }
    }
    if body
        .engine
        .as_deref()
        .is_some_and(|engine| !supported_tts_engine(engine))
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "the requested speech engine is not a supported Phoenix speech engine",
        );
    }
    if !configured_tts(&state) {
        return multimodal_unavailable(
            "tts",
            "configure tools.tts=true and tools.tts_endpoint, or enable tools.speech_local with models, to enable speech synthesis",
        );
    }
    let execution = match begin_multimodal_execution(
        &state,
        &principal,
        "tts",
        json!({"text_characters": text.chars().count(), "voice": body.voice.as_deref()}),
    )
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };

    let audio_config = phoenix_tools::audio::AudioConfig {
        tts_endpoint: state.config.tools.tts_endpoint.clone(),
        tts_model: state.config.tools.tts_model.clone(),
        tts_voice: state.config.tools.tts_voice.clone(),
        tts_api_key: state
            .config
            .tools
            .tts_api_key
            .as_ref()
            .filter(|secret| !secret.is_empty())
            .map(|secret| secret.expose().to_owned()),
        local: local_speech(&state),
        ..phoenix_tools::audio::AudioConfig::default()
    };
    let audio = match phoenix_tools::audio::synthesize_with_report(
        &audio_config,
        text,
        body.voice.as_deref(),
    )
    .await
    {
        Ok(audio) => audio,
        Err(error) => {
            tracing::warn!(%error, "no speech engine returned audio");
            return fail_multimodal_provider(
                &state,
                &principal,
                &execution,
                "tts",
                "speech_chain",
                "no speech engine produced audio; see the server log for the engine errors",
            )
            .await;
        }
    };
    if let Err(response) = finish_multimodal_execution(
        &state,
        &principal,
        &execution,
        "succeeded",
        json!({"engine": audio.engine, "audio_bytes": audio.bytes.len()}),
    )
    .await
    {
        return response;
    }
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("audio/wav")),
            (
                HeaderName::from_static("x-alpha-engine"),
                HeaderValue::from_static(audio.engine),
            ),
            (
                HeaderName::from_static("x-alpha-tier"),
                HeaderValue::from_static(audio.tier),
            ),
        ],
        audio.bytes,
    )
        .into_response()
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TtsRequest {
    text: String,
    voice: Option<String>,
    engine: Option<String>,
}

fn multimodal_unavailable(capability: &str, message: &str) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "detail": {
                "error": "multimodal_unavailable",
                "capability": capability,
                "attempts": [],
                "message": message,
            }
        })),
    )
        .into_response()
}

fn multimodal_provider_failure(capability: &str, engine: &str, message: &str) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "detail": {
                "error": "multimodal_unavailable",
                "capability": capability,
                "attempts": [{
                    "tier": "T1",
                    "engine": engine,
                    "error": "provider_request_failed",
                    "detail": message,
                    "retryable": null,
                }],
                "message": message,
            }
        })),
    )
        .into_response()
}

#[derive(Debug, serde::Deserialize)]
struct MultimodalHistoryQuery {
    limit: Option<usize>,
}

#[derive(Debug, serde::Deserialize)]
struct MultimodalEventsQuery {
    after: Option<u64>,
    limit: Option<usize>,
}

async fn list_multimodal_requests(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<MultimodalHistoryQuery>,
) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Read,
    ) {
        return response;
    }
    let limit = query.limit.unwrap_or(50);
    if !(1..=200).contains(&limit) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "limit must be from 1 to 200",
        );
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    match ledger.list(MULTIMODAL, None, limit).await {
        Ok(records) => {
            let requests: Vec<Value> = records.iter().map(record_json).collect();
            ok(json!({"requests": requests, "count": requests.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn get_multimodal_request(
    State(state): State<AppState>,
    principal: Principal,
    Path(request_id): Path<String>,
) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Read,
    ) {
        return response;
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    match ledger.get(MULTIMODAL, &request_id).await {
        Ok(Some(record)) => ok(record_json(&record)),
        Ok(None) => not_found("multimodal request"),
        Err(error) => map_error(error),
    }
}

async fn list_multimodal_request_events(
    State(state): State<AppState>,
    principal: Principal,
    Path(request_id): Path<String>,
    Query(query): Query<MultimodalEventsQuery>,
) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Read,
    ) {
        return response;
    }
    let limit = query.limit.unwrap_or(50);
    if !(1..=200).contains(&limit) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "limit must be from 1 to 200",
        );
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    match ledger
        .events(MULTIMODAL, &request_id, query.after.unwrap_or(0), limit)
        .await
    {
        Ok(events) => {
            let rows: Vec<Value> = events.iter().map(super::event_json).collect();
            ok(json!({"events": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

#[cfg(test)]
mod multimodal_contract_tests {
    use super::{
        ocr_media_type, stt_media_type, supported_tts_engine, valid_http_endpoint,
        valid_image_size, valid_tts_voice,
    };

    #[test]
    fn tts_voice_ids_cannot_become_paths_or_headers() {
        assert!(valid_tts_voice("en_US-ryan"));
        assert!(valid_tts_voice("voice1"));
        assert!(!valid_tts_voice(""));
        assert!(!valid_tts_voice("../voice"));
        assert!(!valid_tts_voice("voice name"));
        assert!(!valid_tts_voice(&"v".repeat(65)));
    }

    #[test]
    fn tts_engine_hint_must_match_a_real_configured_provider_kind() {
        assert!(supported_tts_engine("phoenix_openai_compatible"));
        assert!(supported_tts_engine("openai_compatible"));
        assert!(!supported_tts_engine("kokoro"));
        assert!(!supported_tts_engine("unknown"));
    }

    #[test]
    fn configured_multimodal_endpoints_must_be_absolute_http_urls() {
        assert!(valid_http_endpoint(Some("https://speech.example/v1/audio")));
        assert!(valid_http_endpoint(Some(
            "http://127.0.0.1:8080/transcribe"
        )));
        assert!(!valid_http_endpoint(None));
        assert!(!valid_http_endpoint(Some("file:///tmp/audio")));
        assert!(!valid_http_endpoint(Some("/v1/audio")));
    }

    #[test]
    fn stt_upload_suffixes_have_a_fixed_media_type_allowlist() {
        assert_eq!(stt_media_type("webm"), Some("audio/webm"));
        assert_eq!(stt_media_type("m4a"), Some("audio/mp4"));
        assert_eq!(stt_media_type("exe"), None);
    }

    #[test]
    fn ocr_upload_suffixes_have_a_fixed_media_type_allowlist() {
        assert_eq!(ocr_media_type("png"), Some("image/png"));
        assert_eq!(ocr_media_type("jpeg"), Some("image/jpeg"));
        assert_eq!(ocr_media_type("gif"), Some("image/gif"));
        assert_eq!(ocr_media_type("svg"), None);
    }

    #[test]
    fn image_generation_size_is_bounded_and_unambiguous() {
        assert!(valid_image_size("512x512"));
        assert!(valid_image_size("4096x64"));
        assert!(!valid_image_size("512"));
        assert!(!valid_image_size("1x512"));
        assert!(!valid_image_size("512x50000"));
        assert!(!valid_image_size("512x512/../../secret"));
    }
}

async fn queue_image(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<ImageGenerationRequest>,
) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Create,
    ) {
        return response;
    }
    let prompt = body.prompt.trim();
    if prompt.is_empty() {
        return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "prompt is required");
    }
    if prompt.chars().count() > MAX_IMAGE_PROMPT_CHARS {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "prompt exceeds 4000 characters",
        );
    }
    if let Some(size) = body.size.as_deref() {
        if !valid_image_size(size) {
            return crate::api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "size must be WIDTHxHEIGHT with each dimension from 64 to 4096",
            );
        }
    }
    if !configured_image_generation(&state) {
        return multimodal_unavailable(
            "image_gen",
            "enable tools.image_generation and configure tools.image_model to enable image generation",
        );
    }
    let model = state
        .config
        .tools
        .image_model
        .as_deref()
        .filter(|model| !model.trim().is_empty());
    let Some(model) = model else {
        return multimodal_unavailable("image_gen", "no image model is configured");
    };
    let execution = match begin_multimodal_execution(
        &state,
        &principal,
        "image_gen",
        json!({"prompt_characters": prompt.chars().count(), "size": body.size.as_deref()}),
    )
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };
    let mut request = phoenix_models::ImageRequest::new(model, prompt);
    request.size = body.size;
    let generated = match state.models.generate_images(model, &request).await {
        Ok(generated) => generated,
        Err(_) => {
            tracing::warn!("configured image model did not return a generated image");
            return fail_multimodal_provider(
                &state,
                &principal,
                &execution,
                "image_gen",
                "phoenix_image_model",
                "the configured image provider did not generate an image",
            )
            .await;
        }
    };
    let Some(image) = generated.images.first() else {
        return fail_multimodal_provider(
            &state,
            &principal,
            &execution,
            "image_gen",
            "phoenix_image_model",
            "the configured image provider returned no image",
        )
        .await;
    };
    if let Some(b64) = image.data_base64.as_deref().filter(|data| !data.is_empty()) {
        if let Err(response) = finish_multimodal_execution(
            &state,
            &principal,
            &execution,
            "succeeded",
            json!({"engine": "phoenix_image_model", "format": "base64", "characters": b64.len()}),
        )
        .await
        {
            return response;
        }
        return ok(json!({
            "ok": true,
            "request_id": execution.record_id,
            "b64": b64,
            "engine": "phoenix_image_model",
            "tier": "T1",
            "attempts": [],
            "note": "Image generation used the configured Phoenix image model.",
        }));
    }
    if let Some(url) = image.url.as_deref().filter(|url| !url.is_empty()) {
        if let Err(response) = finish_multimodal_execution(
            &state,
            &principal,
            &execution,
            "succeeded",
            json!({"engine": "phoenix_image_model", "format": "url"}),
        )
        .await
        {
            return response;
        }
        return ok(json!({
            "ok": true,
            "request_id": execution.record_id,
            "url": url,
            "engine": "phoenix_image_model",
            "tier": "T1",
            "attempts": [],
            "note": "Image generation used the configured Phoenix image model.",
        }));
    }
    fail_multimodal_provider(
        &state,
        &principal,
        &execution,
        "image_gen",
        "phoenix_image_model",
        "the configured image provider returned neither a URL nor base64 image data",
    )
    .await
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ImageGenerationRequest {
    prompt: String,
    size: Option<String>,
}

pub async fn voice_status(State(state): State<AppState>, principal: Principal) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
    match load_or_create(
        &ledger,
        ARENA_CONFIG,
        ARENA_CONFIG_ID,
        "configured",
        arena_config_initial(),
    )
    .await
    {
        Ok(record) => ok(record_json(&record)),
        Err(response) => response,
    }
}

async fn update_arena_config(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    if let Some(rounds) = body.get("rounds").and_then(Value::as_i64) {
        if !(1..=20).contains(&rounds) {
            return bad("`rounds` must be between 1 and 20");
        }
    }
    if let Err(response) = load_or_create(
        &ledger,
        ARENA_CONFIG,
        ARENA_CONFIG_ID,
        "configured",
        arena_config_initial(),
    )
    .await
    {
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
            let _ = journal(
                &ledger,
                ARENA_CONFIG,
                ARENA_CONFIG_ID,
                "arena_config_updated",
                json!({}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn list_profiles(State(state): State<AppState>, principal: Principal) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    match ledger
        .put(ARENA_PROFILE, &id, "ready", profile, Some(0))
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                ARENA_PROFILE,
                &id,
                "profile_created",
                json!({"name": record.body["name"]}),
            )
            .await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn list_runs(State(state): State<AppState>, principal: Principal) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
    let config = match load_or_create(
        &ledger,
        ARENA_CONFIG,
        ARENA_CONFIG_ID,
        "configured",
        arena_config_initial(),
    )
    .await
    {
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
    match ledger
        .put(ARENA_RUN, &run_id, "running", run, Some(0))
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                ARENA_RUN,
                &run_id,
                "arena_run_started",
                json!({"profiles": record.body["profiles"]}),
            )
            .await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

#[cfg(test)]
mod multimodal_speech_contract_tests {
    use super::{speech_capability_row, supported_tts_engine};

    #[test]
    fn the_speech_capability_row_reports_the_local_engine_first() {
        let local = speech_capability_row("stt", true, false);
        assert_eq!(local["engine"], "sherpa");
        assert_eq!(local["tier"], "T0");
        assert_eq!(local["status"], "available");
        assert_eq!(local["executor"], "local_speech_engine");

        let remote = speech_capability_row("tts", false, true);
        assert_eq!(remote["engine"], "phoenix_openai_compatible");
        assert_eq!(remote["tier"], "T1");
        assert_eq!(remote["status"], "available");

        let none = speech_capability_row("stt", false, false);
        assert_eq!(none["status"], "not_configured");
        let detail = none["detail"].as_str().expect("detail is a string");
        assert!(detail.contains("speech_local"), "{detail}");
    }

    #[test]
    fn the_sherpa_engine_label_is_accepted() {
        assert!(supported_tts_engine("sherpa"));
        assert!(supported_tts_engine("openai_compatible"));
        assert!(!supported_tts_engine("elevenlabs"));
    }
}
