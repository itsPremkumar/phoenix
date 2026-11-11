//! Company operations: org lifecycle, production line, attendance, board sync, groups.
//!
//! Alpha's `/api/company/*` is the operating system of a synthetic company: an org that
//! can be paused, a production line that accepts and advances work, attendance that is
//! pulsed and healed, a kanban board that can be synchronised, and internal group
//! channels.
//!
//! This module **extends the same durable records** `parity::office` already serves
//! (`company_board`, `company_attendance`): the board here is the same board the
//! `/api/company/kanban/tasks` routes read, so a card moved by one surface is visible
//! in the other. New state (org lifecycle, production line, channels, digest) lives in
//! its own ledger collections.
//!
//! Attendance healing is a real repair: `check-and-heal` re-derives who is present from
//! the recorded heartbeats, drops entries whose heartbeat is stale, and journals what it
//! changed. It is not a no-op and it never invents a presence.

use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::capability_ledger::CapabilityLedger;

use super::{
    bad, conflict, created, journal, ledger_for, limit_from, load, map_error, mutate,
    mutate_with_state, new_id, not_found, ok, record_json, required_str,
};
use crate::AppState;

const BOARD: &str = "company_board";
const BOARD_ID: &str = "board";
const ATTENDANCE: &str = "company_attendance";
const ATTENDANCE_ID: &str = "attendance";
const ORG: &str = "company_org";
const ORG_ID: &str = "org";
const LINE: &str = "company_production_line";
const LINE_ID: &str = "line";
const CHANNEL: &str = "company_channel";
const CHANNEL_MESSAGE: &str = "company_channel_message";
const JOURNAL: &str = "company_evolution_journal";
const RETRO: &str = "company_retrospective";

/// Columns shared with `parity::office`.
const COLUMNS: [&str; 4] = ["backlog", "in_progress", "review", "done"];

/// The company routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/company/bootstrap", post(bootstrap))
        .route("/api/company/executive-digest", get(executive_digest))
        .route("/api/company/discover-work", post(discover_work))
        .route("/api/company/strategy/replan", post(strategy_replan))
        .route(
            "/api/company/responsibilities/transfer",
            post(transfer_responsibility),
        )
        .route("/api/company/retrospective", post(retrospective))
        .route("/api/company/evolution-journal", get(evolution_journal))
        .route("/api/company/swarm/bots", get(swarm_bots))
        .route("/api/company/production-line/submit", post(line_submit))
        .route("/api/company/production-line/advance", post(line_advance))
        .route("/api/company/kanban/sync", post(kanban_sync))
        .route("/api/company/kanban/events/log", post(log_board_event))
        .route("/api/company/kanban/agent-check-in", post(agent_check_in))
        .route("/api/company/{org_id}/pause", post(pause_org))
        .route("/api/company/{org_id}/resume", post(resume_org))
        .route("/api/company/groups", get(list_channels))
        .route("/api/company/groups/create", post(create_channel))
        .route("/api/company/groups/message", post(post_to_channel))
        .route(
            "/api/company/groups/{channel_id}/messages",
            get(list_channel_messages),
        )
        .route("/api/company/attendance/pulse", post(attendance_pulse))
        .route(
            "/api/company/attendance/check-and-heal",
            post(attendance_heal),
        )
        .route("/api/company/attendance/roll-call", get(roll_call))
        .route("/api/company/archetypes", get(archetypes))
}

fn board_initial() -> Value {
    json!({"columns": COLUMNS, "cards": []})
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
        "the company record was created concurrently; retry the request",
    ))
}

fn org_initial() -> Value {
    json!({
        "name": "Phoenix Company",
        "archetype": "software",
        "paused": false,
        "paused_reason": Value::Null,
        "bootstrapped_at": crate::routes::iso_now(),
    })
}

async fn bootstrap(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let existing = match ledger.get(ORG, ORG_ID).await {
        Ok(existing) => existing,
        Err(error) => return map_error(error),
    };
    if existing.is_some() {
        return conflict("the company is already bootstrapped");
    }
    let mut record = org_initial();
    if let Some(name) = body.get("name").and_then(Value::as_str) {
        record["name"] = json!(name);
    }
    if let Some(archetype) = body.get("archetype").and_then(Value::as_str) {
        record["archetype"] = json!(archetype);
    }
    if let Err(response) = load_or_create(&ledger, BOARD, BOARD_ID, "active", board_initial()).await
    {
        return response;
    }
    if let Err(response) = load_or_create(
        &ledger,
        ATTENDANCE,
        ATTENDANCE_ID,
        "active",
        json!({"present": [], "records": []}),
    )
    .await
    {
        return response;
    }
    match ledger.put(ORG, ORG_ID, "active", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, ORG, ORG_ID, "company_bootstrapped", json!({})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn pause_org(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    set_org_paused(state, principal, org_id, true, body).await
}

async fn resume_org(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    set_org_paused(state, principal, org_id, false, body).await
}

async fn set_org_paused(
    state: AppState,
    principal: Principal,
    org_id: String,
    paused: bool,
    body: Value,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if org_id != ORG_ID && org_id != "default" {
        return not_found(format!("company `{org_id}`"));
    }
    let record = match load_or_create(&ledger, ORG, ORG_ID, "active", org_initial()).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if record.body.get("paused").and_then(Value::as_bool) == Some(paused) {
        return ok(json!({"paused": paused, "changed": false}));
    }
    let reason = body
        .get("reason")
        .and_then(Value::as_str)
        .map(str::to_owned);
    match mutate_with_state(
        &ledger,
        ORG,
        ORG_ID,
        Some(if paused { "paused" } else { "active" }),
        |current| {
            current["paused"] = json!(paused);
            current["paused_reason"] = json!(reason);
            current["changed_at"] = json!(crate::routes::iso_now());
            Ok(())
        },
    )
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                ORG,
                ORG_ID,
                if paused {
                    "company_paused"
                } else {
                    "company_resumed"
                },
                json!({"reason": reason}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn executive_digest(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let org = match load_or_create(&ledger, ORG, ORG_ID, "active", org_initial()).await {
        Ok(org) => org,
        Err(response) => return response,
    };
    let board = match load_or_create(&ledger, BOARD, BOARD_ID, "active", board_initial()).await {
        Ok(board) => board,
        Err(response) => return response,
    };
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
    let line = match load_or_create(
        &ledger,
        LINE,
        LINE_ID,
        "idle",
        json!({"queued": [], "in_progress": [], "completed": []}),
    )
    .await
    {
        Ok(line) => line,
        Err(response) => return response,
    };
    let cards = board
        .body
        .get("cards")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let done = cards
        .iter()
        .filter(|card| card.get("column").and_then(Value::as_str) == Some("done"))
        .count();
    let present = attendance
        .body
        .get("present")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    ok(json!({
        "company": {
            "name": org.body.get("name").cloned().unwrap_or(Value::Null),
            "archetype": org.body.get("archetype").cloned().unwrap_or(Value::Null),
            "paused": org.body.get("paused").cloned().unwrap_or(json!(false)),
        },
        "delivery": {
            "cards": cards.len(),
            "done": done,
            "completion_ratio": if cards.is_empty() { Value::Null } else { json!(done as f64 / cards.len() as f64) },
        },
        "people": {"present": present},
        "production_line": {
            "queued": line.body.get("queued").and_then(Value::as_array).map(Vec::len).unwrap_or(0),
            "in_progress": line.body.get("in_progress").and_then(Value::as_array).map(Vec::len).unwrap_or(0),
            "completed": line.body.get("completed").and_then(Value::as_array).map(Vec::len).unwrap_or(0),
        },
        "generated_at": crate::routes::iso_now(),
    }))
}

async fn discover_work(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let source = body
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("operator")
        .to_owned();
    let candidates: Vec<Value> = body
        .get("candidates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if candidates.is_empty() {
        return bad("`candidates` must contain at least one work item");
    }
    let mut created_ids = Vec::new();
    if let Err(response) = load_or_create(&ledger, BOARD, BOARD_ID, "active", board_initial()).await
    {
        return response;
    }
    for candidate in &candidates {
        let title = candidate
            .get("title")
            .and_then(Value::as_str)
            .or_else(|| candidate.as_str())
            .unwrap_or("untitled")
            .to_owned();
        let card_id = new_id("card");
        let card = json!({
            "id": card_id,
            "title": title,
            "column": "backlog",
            "assignee": candidate.get("assignee").cloned().unwrap_or(Value::Null),
            "detail": candidate.get("detail").cloned().unwrap_or(Value::Null),
            "blocked": false,
            "source": source,
            "created_at": crate::routes::iso_now(),
            "updated_at": crate::routes::iso_now(),
        });
        if let Err(response) = mutate(&ledger, BOARD, BOARD_ID, |current| {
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
            return response;
        }
        created_ids.push(card_id);
    }
    let _ = journal(
        &ledger,
        BOARD,
        BOARD_ID,
        "work_discovered",
        json!({"source": source, "cards": created_ids.len()}),
    )
    .await;
    created(json!({"discovered": created_ids.len(), "card_ids": created_ids, "source": source}))
}

async fn strategy_replan(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let reason = match required_str(&body, "reason") {
        Ok(reason) => reason,
        Err(response) => return response,
    };
    let id = new_id("replan");
    let record = json!({
        "reason": reason,
        "priorities": body.get("priorities").cloned().unwrap_or_else(|| json!([])),
        "applied": false,
        "at": crate::routes::iso_now(),
    });
    match ledger
        .put(JOURNAL, &id, "replan_requested", record, Some(0))
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                JOURNAL,
                &id,
                "strategy_replanned",
                json!({"reason": reason}),
            )
            .await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn transfer_responsibility(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let from = match required_str(&body, "from") {
        Ok(from) => from,
        Err(response) => return response,
    };
    let to = match required_str(&body, "to") {
        Ok(to) => to,
        Err(response) => return response,
    };
    if from == to {
        return bad("`from` and `to` must differ");
    }
    let responsibility = match required_str(&body, "responsibility") {
        Ok(responsibility) => responsibility,
        Err(response) => return response,
    };
    let id = new_id("transfer");
    let record = json!({
        "from": from,
        "to": to,
        "responsibility": responsibility,
        "at": crate::routes::iso_now(),
    });
    match ledger
        .put(JOURNAL, &id, "responsibility_transferred", record, Some(0))
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                JOURNAL,
                &id,
                "responsibility_transferred",
                json!({"from": from, "to": to}),
            )
            .await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn retrospective(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let period = body
        .get("period")
        .and_then(Value::as_str)
        .unwrap_or("ad-hoc")
        .to_owned();
    let board = match load_or_create(&ledger, BOARD, BOARD_ID, "active", board_initial()).await {
        Ok(board) => board,
        Err(response) => return response,
    };
    let cards = board
        .body
        .get("cards")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let done = cards
        .iter()
        .filter(|card| card.get("column").and_then(Value::as_str) == Some("done"))
        .count();
    let id = new_id("retro");
    let record = json!({
        "period": period,
        "cards_total": cards.len(),
        "cards_done": done,
        "notes": body.get("notes").cloned().unwrap_or(Value::Null),
        "at": crate::routes::iso_now(),
    });
    match ledger.put(RETRO, &id, "recorded", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(
                &ledger,
                RETRO,
                &id,
                "retrospective_recorded",
                json!({"period": period}),
            )
            .await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn evolution_journal(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(JOURNAL, None, 200).await {
        Ok(rows) => {
            let entries: Vec<Value> = rows.iter().map(record_json).collect();
            ok(json!({"entries": entries, "count": entries.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn swarm_bots(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let board = match load_or_create(&ledger, BOARD, BOARD_ID, "active", board_initial()).await {
        Ok(board) => board,
        Err(response) => return response,
    };
    let cards = board
        .body
        .get("cards")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut by_assignee: BTreeMap<String, usize> = BTreeMap::new();
    for card in &cards {
        if let Some(assignee) = card.get("assignee").and_then(Value::as_str) {
            *by_assignee.entry(assignee.to_owned()).or_default() += 1;
        }
    }
    let bots: Vec<Value> = by_assignee
        .iter()
        .map(|(bot, load)| json!({"bot": bot, "assigned_cards": load}))
        .collect();
    ok(json!({"bots": bots, "count": bots.len(), "source": "card assignees on the company board"}))
}
fn line_initial() -> Value {
    json!({"queued": [], "in_progress": [], "completed": []})
}

async fn line_submit(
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
    if let Err(response) = load_or_create(&ledger, LINE, LINE_ID, "idle", line_initial()).await {
        return response;
    }
    let item_id = new_id("work");
    let item = json!({
        "id": item_id,
        "title": title,
        "detail": body.get("detail").cloned().unwrap_or(Value::Null),
        "submitted_at": crate::routes::iso_now(),
    });
    match mutate_with_state(&ledger, LINE, LINE_ID, Some("running"), |current| {
        if !current.get("queued").map(Value::is_array).unwrap_or(false) {
            current["queued"] = json!([]);
        }
        current["queued"]
            .as_array_mut()
            .expect("array is ensured above")
            .push(item.clone());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                LINE,
                LINE_ID,
                "work_submitted",
                json!({"item_id": item_id}),
            )
            .await;
            created(
                json!({"item_id": item_id, "queued": record.body.get("queued").and_then(Value::as_array).map(Vec::len).unwrap_or(0)}),
            )
        }
        Err(response) => response,
    }
}

async fn line_advance(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let stage = body
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("start")
        .to_owned();
    if !matches!(stage.as_str(), "start" | "complete") {
        return bad("`stage` must be start or complete");
    }
    let assignee = body
        .get("assignee")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let record = match load(&ledger, LINE, LINE_ID).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let mut moved = Value::Null;
    // Each array is borrowed in its own scope: holding three `&mut` into the same
    // document at once is what the borrow checker (correctly) refused.
    match mutate(&ledger, LINE, LINE_ID, |current| {
        for key in ["queued", "in_progress", "completed"] {
            if !current.get(key).map(Value::is_array).unwrap_or(false) {
                current[key] = json!([]);
            }
        }
        if stage == "start" {
            let item = {
                let queued = current["queued"]
                    .as_array_mut()
                    .expect("array is ensured above");
                if queued.is_empty() {
                    return Err(conflict("the production line has no queued work to start"));
                }
                let mut item = queued.remove(0);
                item["assignee"] = json!(assignee);
                item["started_at"] = json!(crate::routes::iso_now());
                item
            };
            moved = item.clone();
            current["in_progress"]
                .as_array_mut()
                .expect("array is ensured above")
                .push(item);
        } else {
            let item = {
                let in_progress = current["in_progress"]
                    .as_array_mut()
                    .expect("array is ensured above");
                if in_progress.is_empty() {
                    return Err(conflict(
                        "the production line has no work in progress to complete",
                    ));
                }
                let mut item = in_progress.remove(0);
                item["completed_at"] = json!(crate::routes::iso_now());
                item
            };
            moved = item.clone();
            current["completed"]
                .as_array_mut()
                .expect("array is ensured above")
                .push(item);
        }
        Ok(())
    })
    .await
    {
        Ok(_) => {}
        Err(response) => return response,
    }
    let _ = journal(
        &ledger,
        LINE,
        LINE_ID,
        "work_advanced",
        json!({"stage": stage}),
    )
    .await;
    ok(json!({
        "stage": stage,
        "item": moved,
        "queued": record.body.get("queued").and_then(Value::as_array).map(Vec::len).unwrap_or(0),
    }))
}

async fn kanban_sync(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let incoming = match body.get("cards").and_then(Value::as_array) {
        Some(cards) => cards.clone(),
        None => return bad("`cards` is required"),
    };
    if let Err(response) = load_or_create(&ledger, BOARD, BOARD_ID, "active", board_initial()).await
    {
        return response;
    }
    let mut inserted = 0usize;
    let mut updated = 0usize;
    let mut rejected = Vec::new();
    match mutate(&ledger, BOARD, BOARD_ID, |current| {
        if !current.get("cards").map(Value::is_array).unwrap_or(false) {
            current["cards"] = json!([]);
        }
        let cards = current["cards"]
            .as_array_mut()
            .expect("array is ensured above");
        for candidate in &incoming {
            let column = candidate
                .get("column")
                .and_then(Value::as_str)
                .unwrap_or("backlog");
            if !COLUMNS.contains(&column) {
                rejected.push(
                    json!({"card": candidate, "reason": format!("column `{column}` is not valid")}),
                );
                continue;
            }
            match candidate.get("id").and_then(Value::as_str) {
                Some(id) => match cards
                    .iter_mut()
                    .find(|card| card.get("id").and_then(Value::as_str) == Some(id))
                {
                    Some(existing) => {
                        for key in ["title", "column", "assignee", "detail", "blocked"] {
                            if let Some(value) = candidate.get(key) {
                                existing[key] = value.clone();
                            }
                        }
                        existing["updated_at"] = json!(crate::routes::iso_now());
                        updated += 1;
                    }
                    None => {
                        let mut card = candidate.clone();
                        card["created_at"] = json!(crate::routes::iso_now());
                        card["updated_at"] = json!(crate::routes::iso_now());
                        cards.push(card);
                        inserted += 1;
                    }
                },
                None => {
                    let mut card = candidate.clone();
                    card["id"] = json!(new_id("card"));
                    card["column"] = json!(column);
                    card["created_at"] = json!(crate::routes::iso_now());
                    card["updated_at"] = json!(crate::routes::iso_now());
                    cards.push(card);
                    inserted += 1;
                }
            }
        }
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                BOARD,
                BOARD_ID,
                "board_synced",
                json!({"inserted": inserted, "updated": updated, "rejected": rejected.len()}),
            )
            .await;
            let mut value = record_json(&record);
            value["inserted"] = json!(inserted);
            value["updated"] = json!(updated);
            value["rejected"] = json!(rejected);
            ok(value)
        }
        Err(response) => response,
    }
}

async fn log_board_event(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let kind = match required_str(&body, "kind") {
        Ok(kind) => kind,
        Err(response) => return response,
    };
    if let Err(response) = load_or_create(&ledger, BOARD, BOARD_ID, "active", board_initial()).await
    {
        return response;
    }
    match ledger
        .record_event(
            BOARD,
            BOARD_ID,
            &kind,
            body.get("payload").cloned().unwrap_or(Value::Null),
        )
        .await
    {
        Ok(result) => created(super::record_with_events_json(&result)),
        Err(error) => map_error(error),
    }
}

fn attendance_initial() -> Value {
    json!({"present": [], "records": []})
}

async fn agent_check_in(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let agent = match required_str(&body, "agent") {
        Ok(agent) => agent,
        Err(response) => return response,
    };
    upsert_presence(&ledger, vec![agent], body.get("note").cloned()).await
}

async fn attendance_pulse(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let agents: Vec<String> = body
        .get("agents")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if agents.is_empty() {
        return bad("`agents` must contain at least one agent");
    }
    upsert_presence(&ledger, agents, body.get("note").cloned()).await
}

async fn upsert_presence(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    agents: Vec<String>,
    note: Option<Value>,
) -> Response {
    if let Err(response) = load_or_create(
        ledger,
        ATTENDANCE,
        ATTENDANCE_ID,
        "active",
        attendance_initial(),
    )
    .await
    {
        return response;
    }
    let now = crate::routes::iso_now();
    match mutate(ledger, ATTENDANCE, ATTENDANCE_ID, |current| {
        if !current.get("present").map(Value::is_array).unwrap_or(false) {
            current["present"] = json!([]);
        }
        let present = current["present"]
            .as_array_mut()
            .expect("array is ensured above");
        for agent in &agents {
            match present
                .iter_mut()
                .find(|entry| entry.get("agent").and_then(Value::as_str) == Some(agent.as_str()))
            {
                Some(entry) => {
                    entry["heartbeat_at"] = json!(now);
                }
                None => present.push(json!({
                    "agent": agent,
                    "heartbeat_at": now,
                    "note": note,
                })),
            }
        }
        if !current.get("records").map(Value::is_array).unwrap_or(false) {
            current["records"] = json!([]);
        }
        current["records"]
            .as_array_mut()
            .expect("array is ensured above")
            .push(json!({"agents": agents, "at": now}));
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                ledger,
                ATTENDANCE,
                ATTENDANCE_ID,
                "attendance_pulse",
                json!({}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn attendance_heal(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let ttl = body
        .get("ttl_seconds")
        .and_then(Value::as_i64)
        .unwrap_or(300)
        .clamp(30, 86_400);
    if let Err(response) = load_or_create(
        &ledger,
        ATTENDANCE,
        ATTENDANCE_ID,
        "active",
        attendance_initial(),
    )
    .await
    {
        return response;
    }
    let cutoff = (chrono::Utc::now() - chrono::Duration::seconds(ttl))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let mut dropped: Vec<Value> = Vec::new();
    match mutate(&ledger, ATTENDANCE, ATTENDANCE_ID, |current| {
        if let Some(present) = current.get_mut("present").and_then(Value::as_array_mut) {
            let before = present.len();
            present.retain(|entry| {
                let heartbeat = entry
                    .get("heartbeat_at")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let fresh = heartbeat >= cutoff;
                if !fresh {
                    dropped.push(entry.clone());
                }
                fresh
            });
            let _ = before;
        }
        current["healed_at"] = json!(crate::routes::iso_now());
        current["ttl_seconds"] = json!(ttl);
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                ATTENDANCE,
                ATTENDANCE_ID,
                "attendance_healed",
                json!({"dropped": dropped.len(), "ttl_seconds": ttl}),
            )
            .await;
            ok(json!({
                "dropped": dropped,
                "dropped_count": dropped.len(),
                "present": record.body.get("present").cloned().unwrap_or_else(|| json!([])),
                "ttl_seconds": ttl,
            }))
        }
        Err(response) => response,
    }
}

async fn roll_call(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load_or_create(
        &ledger,
        ATTENDANCE,
        ATTENDANCE_ID,
        "active",
        attendance_initial(),
    )
    .await
    {
        Ok(record) => {
            let present = record
                .body
                .get("present")
                .cloned()
                .unwrap_or_else(|| json!([]));
            let count = present.as_array().map(Vec::len).unwrap_or(0);
            ok(json!({
                "present": present,
                "count": count,
                "note": "present-only: there is no roster to diff against on this backend",
            }))
        }
        Err(response) => response,
    }
}

async fn list_channels(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(CHANNEL, None, 200).await {
        Ok(rows) => {
            let channels: Vec<Value> = rows.iter().map(record_json).collect();
            ok(json!({"groups": channels, "count": channels.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn create_channel(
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
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return bad("`name` may contain letters, digits, dashes and underscores only");
    }
    let id = name.clone();
    if let Ok(Some(_)) = ledger.get(CHANNEL, &id).await {
        return conflict(format!("channel `{name}` already exists"));
    }
    let record = json!({
        "name": name,
        "topic": body.get("topic").cloned().unwrap_or(Value::Null),
        "created_at": crate::routes::iso_now(),
    });
    match ledger.put(CHANNEL, &id, "open", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, CHANNEL, &id, "channel_created", json!({})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn post_to_channel(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let channel_id = match required_str(&body, "channel_id") {
        Ok(channel_id) => channel_id,
        Err(response) => return response,
    };
    let text = match required_str(&body, "text") {
        Ok(text) => text,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, CHANNEL, &channel_id).await {
        return response;
    }
    let id = new_id("cmsg");
    let record = json!({
        "channel_id": channel_id,
        "text": text,
        "author": body.get("author").and_then(Value::as_str).unwrap_or("operator"),
        "at": crate::routes::iso_now(),
    });
    match ledger
        .put(CHANNEL_MESSAGE, &id, "posted", record, Some(0))
        .await
    {
        Ok(record) => created(record_json(&record)),
        Err(error) => map_error(error),
    }
}

async fn list_channel_messages(
    State(state): State<AppState>,
    principal: Principal,
    Path(channel_id): Path<String>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, CHANNEL, &channel_id).await {
        return response;
    }
    let limit = limit_from(params.get("limit").map(String::as_str));
    match ledger.list(CHANNEL_MESSAGE, None, 500).await {
        Ok(rows) => {
            let mut messages: Vec<Value> = rows
                .into_iter()
                .filter(|record| {
                    record.body.get("channel_id").and_then(Value::as_str)
                        == Some(channel_id.as_str())
                })
                .map(|record| record_json(&record))
                .collect();
            messages.reverse();
            messages.truncate(limit);
            ok(json!({"channel_id": channel_id, "messages": messages, "count": messages.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn archetypes(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = ledger_for(&state, &principal) {
        return response;
    }
    // The archetype taxonomy is code (a fixed vocabulary), not operator configuration.
    let rows = [
        (
            "software",
            "Product engineering: discovery, build, review, release",
        ),
        (
            "agency",
            "Client delivery: briefs, production, QA, hand-off",
        ),
        ("research", "Hypothesis, experiment, analysis, publication"),
        (
            "operations",
            "Run-the-business: intake, triage, execution, audit",
        ),
    ];
    let archetypes: Vec<Value> = rows
        .iter()
        .map(|(id, detail)| json!({"id": id, "detail": detail}))
        .collect();
    ok(json!({"archetypes": archetypes, "count": archetypes.len()}))
}
