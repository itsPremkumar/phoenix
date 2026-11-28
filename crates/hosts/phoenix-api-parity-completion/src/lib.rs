//! `phoenix-api-parity-completion` - the completion parity route family
//! extracted from `phoenix-api`.
//!
//! The parent crate re-exports these modules under their historical
//! `routes::parity::completion` / `routes::parity::completion_engine` paths.
//! All `crate::` paths inside the moved files refer to kernel items, so they
//! are re-exported here to resolve locally without depending on `phoenix-api`.

#![allow(dead_code, unused_variables, unused_imports)]

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use phoenix_core::PhoenixError;
use phoenix_storage_surrealdb::capability_ledger::{
    CapabilityLedger, LedgerEvent, LedgerRecord, RecordWithEvents,
};
use serde_json::{json, Value};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Kernel re-exports: make the historical `crate::X` paths in the moved files
// resolve against this crate instead of `phoenix-api`.
// ---------------------------------------------------------------------------
pub use phoenix_api_kernel::{
    api_error, api_error_json, iso_now, kv_read, kv_write, memory_owner_for_principal,
    require_ledger, AppState, Principal,
};

/// Historical `crate::routes::*` path used by the moved files.
pub mod routes {
    pub use phoenix_api_kernel::{
        api_error, api_error_json, iso_now, kv_read, kv_write, require_ledger,
    };

    /// Local equivalent of `phoenix_api::routes::require_workflows_read` with
    /// the same observable behavior, built on the kernel permission primitive
    /// so this crate does not depend on the deeply-coupled `browser` family.
    pub fn require_workflows_read(
        state: &phoenix_api_kernel::AppState,
        principal: &phoenix_security::identity::Principal,
    ) -> Result<(), axum::response::Response> {
        phoenix_api_kernel::require_permission(
            state,
            principal,
            phoenix_security::identity::Resource::Workflows,
            phoenix_security::identity::Action::Read,
        )
    }
}

// ---------------------------------------------------------------------------
// Parity helpers used through `super::` by `completion.rs`.
//
// The kernel's `parity_helpers` already supplies the response/ledger helpers
// the family shares; re-export those here under the historical names. The
// remaining ledger helpers are still local to `routes::parity` in the parent
// crate and are copied verbatim below until they are promoted to the kernel.
// ---------------------------------------------------------------------------
pub use phoenix_api_kernel::parity_helpers::{
    bad, conflict, created, event_json, ledger_for, map_error, new_id, not_found, ok,
    unprocessable,
};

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

pub fn required_str(body: &Value, field: &str) -> Result<String, Response> {
    match body.get(field).and_then(Value::as_str) {
        Some(value) if !value.trim().is_empty() => Ok(value.trim().to_owned()),
        _ => Err(bad(format!(
            "`{field}` is required and must be a non-empty string"
        ))),
    }
}

// ---------------------------------------------------------------------------
// Moved modules.
// ---------------------------------------------------------------------------
pub mod completion;
pub mod completion_engine;

#[cfg(test)]
mod reexport_contract_tests {
    use super::*;

    /// The historical `super::event_json` path must still resolve to the one
    /// canonical implementation, with byte-identical keys and sentence.
    #[test]
    fn event_json_reexport_preserves_exact_shape() {
        let event = LedgerEvent {
            event_id: "ev_1".into(),
            collection: "goal".into(),
            record_id: "g_1".into(),
            seq: 7,
            kind: "created".into(),
            body: json!({"from": "draft", "to": "planning"}),
            at: "2026-11-28T00:00:00Z".into(),
        };
        let value = event_json(&event);
        assert_eq!(
            value,
            json!({
                "event_id": "ev_1",
                "seq": 7,
                "kind": "created",
                "body": {"from": "draft", "to": "planning"},
                "at": "2026-11-28T00:00:00Z"
            })
        );
        let mut keys = value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        keys.sort();
        assert_eq!(
            keys,
            vec!["at", "body", "event_id", "kind", "seq"],
            "no key may be added, renamed or merged"
        );
    }
}
