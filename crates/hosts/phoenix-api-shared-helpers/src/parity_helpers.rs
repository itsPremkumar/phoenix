use std::sync::Arc;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use phoenix_core::PhoenixError;
use phoenix_security::identity::{Principal, Role};
use phoenix_storage_surrealdb::capability_ledger::{
    CapabilityLedger, LedgerEvent, LedgerRecord, RecordWithEvents,
};
use serde_json::{json, Value};

use phoenix_api_kernel::{memory_owner_for_principal, AppState};

pub fn owner(principal: &Principal) -> String {
    memory_owner_for_principal(principal)
}

pub fn ledger_for(
    state: &AppState,
    principal: &Principal,
) -> Result<Arc<dyn CapabilityLedger>, Response> {
    match state.capability_ledger.as_ref() {
        Some(ledger) => Ok(ledger.scoped_to(&owner(principal))),
        None => Err(unavailable(
            "the durable capability ledger is not configured; select SurrealDB as the primary engine",
        )),
    }
}

pub fn mcp_ledger_for(
    state: &AppState,
    principal: &Principal,
) -> Result<Arc<dyn CapabilityLedger>, Response> {
    if !principal.has_role(Role::Owner) && !principal.has_role(Role::Admin) {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"error": "administrator role required for MCP configuration"})),
        )
            .into_response());
    }
    ledger_for(state, principal)
}

pub async fn validate_credential_reference(
    ledger: &Arc<dyn CapabilityLedger>,
    credential_ref: &str,
) -> Result<(), Response> {
    let raw_reference = credential_ref;
    let credential_ref = raw_reference.trim();
    if !credential_ref.starts_with("credref_") {
        return Ok(());
    }
    if credential_ref != raw_reference {
        return Err(bad(
            "credential references must not contain surrounding whitespace",
        ));
    }
    match ledger.get("credential_vault", credential_ref).await {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(not_found(format!(
            "credential reference `{credential_ref}`"
        ))),
        Err(error) => Err(map_error(error)),
    }
}

pub fn unavailable(message: impl AsRef<str>) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({"error": message.as_ref(), "backend": "surrealdb", "durable": false})),
    )
        .into_response()
}

pub fn ok(value: Value) -> Response {
    Json(value).into_response()
}

pub fn created(value: Value) -> Response {
    (StatusCode::CREATED, Json(value)).into_response()
}

pub fn bad(message: impl Into<String>) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"error": message.into()})),
    )
        .into_response()
}

pub fn not_found(what: impl std::fmt::Display) -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error": format!("{what} not found")})),
    )
        .into_response()
}

pub fn conflict(message: impl Into<String>) -> Response {
    (StatusCode::CONFLICT, Json(json!({"error": message.into()}))).into_response()
}

pub fn unprocessable(message: impl Into<String>) -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({"error": message.into()})),
    )
        .into_response()
}

pub fn map_error(error: PhoenixError) -> Response {
    match &error {
        PhoenixError::Invalid(message) if message.starts_with("version_conflict") => {
            conflict(message.clone())
        }
        PhoenixError::Invalid(message) => bad(message.clone()),
        PhoenixError::NotFound { entity, id } => not_found(format!("{entity} `{id}`")),
        PhoenixError::PermissionDenied(message) => (
            StatusCode::FORBIDDEN,
            Json(json!({"error": message.clone()})),
        )
            .into_response(),
        other => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": other.to_string()})),
        )
            .into_response(),
    }
}

pub fn new_id(prefix: &str) -> String {
    format!("{prefix}_{}", uuid::Uuid::now_v7().simple())
}

pub fn record_json(record: &LedgerRecord) -> Value {
    json!({
        "id": record.record_id,
        "collection": record.collection,
        "state": record.state,
        "version": record.version,
        "body": record.body,
        "created_at": record.created_at,
        "updated_at": record.updated_at,
    })
}

pub fn record_with_events_json(value: &RecordWithEvents) -> Value {
    let mut body = record_json(&value.record);
    body["events"] = json!(value.events.iter().map(event_json).collect::<Vec<_>>());
    body
}

pub fn event_json(event: &LedgerEvent) -> Value {
    json!({
        "event_id": event.event_id,
        "seq": event.seq,
        "kind": event.kind,
        "body": event.body,
        "at": event.at,
    })
}

pub async fn load(
    ledger: &Arc<dyn CapabilityLedger>,
    collection: &str,
    id: &str,
) -> Result<LedgerRecord, Response> {
    ledger
        .get(collection, id)
        .await
        .map_err(map_error)?
        .ok_or_else(|| not_found(format!("{collection} `{id}`")))
}

pub fn require_state(record: &LedgerRecord, allowed: &[&str]) -> Result<(), Response> {
    if allowed.iter().any(|state| *state == record.state) {
        Ok(())
    } else {
        Err(conflict(format!(
            "`{}` is in state `{}`; this operation requires one of: {}",
            record.record_id,
            record.state,
            allowed.join(", ")
        )))
    }
}

pub async fn mutate_with_state<F>(
    ledger: &Arc<dyn CapabilityLedger>,
    collection: &str,
    id: &str,
    next_state: Option<&str>,
    mut apply: F,
) -> Result<LedgerRecord, Response>
where
    F: FnMut(&mut Value) -> Result<(), Response>,
{
    for attempt in 0..2 {
        let record = load(ledger, collection, id).await?;
        let mut body = record.body.clone();
        apply(&mut body)?;
        let state = next_state.unwrap_or(&record.state).to_owned();
        match ledger
            .put(collection, id, &state, body, Some(record.version))
            .await
        {
            Ok(updated) => return Ok(updated),
            Err(PhoenixError::Invalid(message))
                if message.starts_with("version_conflict") && attempt == 0 =>
            {
                continue;
            }
            Err(error) => return Err(map_error(error)),
        }
    }
    Err(conflict(format!(
        "`{id}` changed while it was being updated; retry the request"
    )))
}

pub async fn mutate<F>(
    ledger: &Arc<dyn CapabilityLedger>,
    collection: &str,
    id: &str,
    apply: F,
) -> Result<LedgerRecord, Response>
where
    F: FnMut(&mut Value) -> Result<(), Response>,
{
    mutate_with_state(ledger, collection, id, None, apply).await
}

pub async fn transition<F>(
    ledger: &Arc<dyn CapabilityLedger>,
    collection: &str,
    id: &str,
    allowed: &[&str],
    next_state: &str,
    kind: &str,
    mut apply: F,
) -> Result<RecordWithEvents, Response>
where
    F: FnMut(&mut Value) -> Result<(), Response>,
{
    let current = load(ledger, collection, id).await?;
    require_state(&current, allowed)?;
    let updated = mutate_with_state(ledger, collection, id, Some(next_state), &mut apply).await?;
    let events = ledger
        .record_event(
            collection,
            id,
            kind,
            json!({"from": current.state, "to": next_state}),
        )
        .await
        .map_err(map_error)?;
    let _ = updated;
    Ok(events)
}

pub async fn journal(
    ledger: &Arc<dyn CapabilityLedger>,
    collection: &str,
    id: &str,
    kind: &str,
    body: Value,
) -> Result<RecordWithEvents, Response> {
    ledger
        .record_event(collection, id, kind, body)
        .await
        .map_err(map_error)
}

pub async fn mutate_and_journal<F, E>(
    ledger: &Arc<dyn CapabilityLedger>,
    collection: &str,
    id: &str,
    next_state: Option<&str>,
    allowed_states: Option<&[&str]>,
    event_kind: &str,
    mut event_body: E,
    mut apply: F,
) -> Result<LedgerRecord, Response>
where
    F: FnMut(&mut Value) -> Result<(), Response>,
    E: FnMut(&Value) -> Value,
{
    for attempt in 0..2 {
        let record = load(ledger, collection, id).await?;
        if let Some(allowed) = allowed_states {
            if !allowed.iter().any(|state| *state == record.state) {
                return Err(conflict(format!(
                    "`{id}` is in state `{}`; this operation requires one of: {}",
                    record.state,
                    allowed.join(", ")
                )));
            }
        }
        let mut body = record.body.clone();
        apply(&mut body)?;
        let state = next_state.unwrap_or(&record.state);
        let event_payload = event_body(&body);
        match ledger
            .put_and_append_event(
                collection,
                id,
                state,
                body,
                Some(record.version),
                event_kind,
                event_payload,
            )
            .await
        {
            Ok((updated, _event)) => return Ok(updated),
            Err(PhoenixError::Invalid(message))
                if message.starts_with("version_conflict") && attempt == 0 =>
            {
                continue
            }
            Err(error) => return Err(map_error(error)),
        }
    }
    Err(conflict(format!(
        "`{id}` changed while it was being updated; retry the request"
    )))
}

pub fn limit_from(raw: Option<&str>) -> usize {
    raw.and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(phoenix_storage_surrealdb::capability_ledger::DEFAULT_LIST_LIMIT)
}

pub fn required_str(body: &Value, field: &str) -> Result<String, Response> {
    match body.get(field).and_then(Value::as_str) {
        Some(value) if !value.trim().is_empty() => Ok(value.trim().to_owned()),
        _ => Err(bad(format!(
            "`{field}` is required and must be a non-empty string"
        ))),
    }
}
