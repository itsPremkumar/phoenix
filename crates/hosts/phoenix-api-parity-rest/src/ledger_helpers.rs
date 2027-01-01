use std::sync::Arc;

use axum::response::Response;
use phoenix_core::PhoenixError;
use phoenix_storage_surrealdb::capability_ledger::{CapabilityLedger, LedgerRecord};
use serde_json::Value;

use crate::{conflict, map_error};

pub(crate) async fn load_or_create(
    ledger: &Arc<dyn CapabilityLedger>,
    collection: &str,
    id: &str,
    state: &str,
    initial: Value,
    conflict_message: &str,
) -> Result<LedgerRecord, Response> {
    for attempt in 0..2 {
        match ledger.get(collection, id).await.map_err(map_error)? {
            Some(record) => return Ok(record),
            None => match ledger
                .put(collection, id, state, initial.clone(), Some(0))
                .await
            {
                Ok(record) => return Ok(record),
                Err(PhoenixError::Invalid(message))
                    if message.starts_with("version_conflict") && attempt == 0 =>
                {
                    continue;
                }
                Err(error) => return Err(map_error(error)),
            },
        }
    }
    Err(conflict(conflict_message))
}
