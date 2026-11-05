//! SurrealDB-backed admission control for unauthenticated peer pairing ingress.
//!
//! Every admitted attempt consumes an installation-wide budget and a second
//! budget keyed by a one-way digest of the claimed agent ID. Compare-and-swap
//! ledger writes fail closed under contention or storage errors. Caller slots
//! are fixed and bounded; evicting a caller slot never resets the global tier.

use phoenix_config::PeerPairingThrottleConfig;
use phoenix_storage_surrealdb::capability_ledger::{CapabilityLedger, LedgerRecord};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const COLLECTION: &str = "peer_pairing_throttle";
const GLOBAL_RECORD: &str = "global";
const MAX_LEDGER_SCAN: usize = 500;

#[derive(Debug, Clone)]
pub(crate) enum Admission {
    Allowed,
    Refused {
        reason: String,
        retry_after_seconds: u64,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct WindowRecord {
    #[serde(default)]
    identity_hash: Option<String>,
    #[serde(default)]
    window_started_ms: u64,
    #[serde(default)]
    attempts: u64,
    #[serde(default)]
    failures: u64,
    #[serde(default)]
    locked_until_ms: u64,
    #[serde(default)]
    trips: u64,
    #[serde(default)]
    last_touched_ms: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u64::MAX as u128) as u64
}

fn caller_hash(agent_id: &str) -> String {
    hex::encode(Sha256::digest(agent_id.as_bytes()))
}

fn state_from(
    record: Option<&LedgerRecord>,
    identity_hash: Option<&str>,
    now: u64,
    window: u64,
) -> WindowRecord {
    let mut state = record
        .and_then(|record| serde_json::from_value::<WindowRecord>(record.body.clone()).ok())
        .unwrap_or_default();
    if state.window_started_ms == 0 {
        state.window_started_ms = now;
    }
    let window_ms = window.saturating_mul(1000);
    if now.saturating_sub(state.window_started_ms) >= window_ms {
        state.window_started_ms = now;
        state.attempts = 0;
        state.failures = 0;
    }
    if let Some(identity_hash) = identity_hash {
        state.identity_hash = Some(identity_hash.to_owned());
    }
    state.last_touched_ms = now;
    state
}

fn evaluate(state: &WindowRecord, now: u64, attempts: u32, window: u64) -> Option<(String, u64)> {
    if state.locked_until_ms > now {
        return Some((
            "too many failed pairing attempts".into(),
            state.locked_until_ms.saturating_sub(now).div_ceil(1000),
        ));
    }
    if state.attempts >= u64::from(attempts) {
        let window_end = state
            .window_started_ms
            .saturating_add(window.saturating_mul(1000));
        return Some((
            "pairing attempt budget exhausted for this window".into(),
            window_end.saturating_sub(now).div_ceil(1000),
        ));
    }
    None
}

fn body(state: &WindowRecord) -> Value {
    serde_json::to_value(state).unwrap_or_else(|_| json!({}))
}

async fn put_state(
    ledger: &Arc<dyn CapabilityLedger>,
    record_id: &str,
    state: &WindowRecord,
    expected_version: Option<u64>,
) -> Result<LedgerRecord, String> {
    ledger
        .put(
            COLLECTION,
            record_id,
            "active",
            body(state),
            Some(expected_version.unwrap_or(0)),
        )
        .await
        .map_err(|error| error.public_message())
}

async fn caller_slot(
    ledger: &Arc<dyn CapabilityLedger>,
    identity_hash: &str,
    max_tracked: usize,
    window_seconds: u64,
) -> Result<(String, Option<LedgerRecord>), String> {
    let scan_limit = max_tracked.saturating_add(1).min(MAX_LEDGER_SCAN);
    let rows = ledger
        .list(COLLECTION, None, scan_limit)
        .await
        .map_err(|error| error.public_message())?;
    if let Some(record) = rows.iter().find(|record| {
        record.record_id.starts_with("caller_")
            && record.body.get("identity_hash").and_then(Value::as_str) == Some(identity_hash)
    }) {
        return Ok((record.record_id.clone(), Some(record.clone())));
    }
    let caller_rows: Vec<LedgerRecord> = rows
        .into_iter()
        .filter(|record| record.record_id.starts_with("caller_"))
        .collect();
    let occupied: std::collections::HashSet<&str> = caller_rows
        .iter()
        .map(|record| record.record_id.as_str())
        .collect();
    if let Some(slot) =
        (0..max_tracked).find(|slot| !occupied.contains(format!("caller_{slot:05}").as_str()))
    {
        return Ok((format!("caller_{slot:05}"), None));
    }
    let candidate = caller_rows
        .into_iter()
        .min_by_key(|record| {
            serde_json::from_value::<WindowRecord>(record.body.clone())
                .map(|state| {
                    state.locked_until_ms.max(
                        state
                            .window_started_ms
                            .saturating_add(window_seconds.saturating_mul(1000)),
                    )
                })
                .unwrap_or(0)
        })
        .ok_or_else(|| "pairing throttle could not allocate a bounded caller slot".to_owned())?;
    Ok((candidate.record_id.clone(), Some(candidate)))
}

/// Atomically reserve budget from the installation and caller tiers. A CAS
/// conflict refuses the request instead of letting concurrent guesses through.
pub(crate) async fn admit(
    ledger: &Arc<dyn CapabilityLedger>,
    agent_id: &str,
    config: &PeerPairingThrottleConfig,
) -> Result<Admission, String> {
    let now = now_ms();
    let identity_hash = caller_hash(agent_id);
    let global_record = ledger
        .get(COLLECTION, GLOBAL_RECORD)
        .await
        .map_err(|error| error.public_message())?;
    let global = state_from(
        global_record.as_ref(),
        None,
        now,
        config.global_window_seconds,
    );
    if let Some((reason, retry_after_seconds)) = evaluate(
        &global,
        now,
        config.global_max_attempts,
        config.global_window_seconds,
    ) {
        return Ok(Admission::Refused {
            reason,
            retry_after_seconds,
        });
    }

    let (slot_id, caller_record) = caller_slot(
        ledger,
        &identity_hash,
        config.max_tracked_keys,
        config.window_seconds,
    )
    .await?;
    let caller = state_from(
        caller_record.as_ref(),
        Some(&identity_hash),
        now,
        config.window_seconds,
    );
    if let Some((reason, retry_after_seconds)) = evaluate(
        &caller,
        now,
        config.max_attempts_per_identity,
        config.window_seconds,
    ) {
        return Ok(Admission::Refused {
            reason,
            retry_after_seconds,
        });
    }

    let mut global = global;
    global.attempts = global.attempts.saturating_add(1);
    put_state(
        ledger,
        GLOBAL_RECORD,
        &global,
        global_record.map(|row| row.version),
    )
    .await?;

    let mut caller = caller;
    caller.attempts = caller.attempts.saturating_add(1);
    put_state(
        ledger,
        &slot_id,
        &caller,
        caller_record.map(|row| row.version),
    )
    .await?;
    Ok(Admission::Allowed)
}

/// Record an unsuccessful admitted attempt. Failure to write is returned so the
/// ingress can surface the durable-control failure rather than silently weaken it.
pub(crate) async fn record_failure(
    ledger: &Arc<dyn CapabilityLedger>,
    agent_id: &str,
    config: &PeerPairingThrottleConfig,
) -> Result<(), String> {
    let now = now_ms();
    let identity_hash = caller_hash(agent_id);
    let global_record = ledger
        .get(COLLECTION, GLOBAL_RECORD)
        .await
        .map_err(|error| error.public_message())?;
    let mut global = state_from(
        global_record.as_ref(),
        None,
        now,
        config.global_window_seconds,
    );
    global.failures = global.failures.saturating_add(1);
    if global.failures >= u64::from(config.breaker_failures) {
        let exponent = global.trips.min(20) as u32;
        let cooldown = config
            .breaker_cooldown_seconds
            .saturating_mul(1_u64.checked_shl(exponent).unwrap_or(u64::MAX))
            .min(config.max_lockout_seconds);
        global.trips = global.trips.saturating_add(1);
        global.failures = 0;
        global.locked_until_ms = global
            .locked_until_ms
            .max(now.saturating_add(cooldown.saturating_mul(1000)));
    }
    put_state(
        ledger,
        GLOBAL_RECORD,
        &global,
        global_record.map(|row| row.version),
    )
    .await?;

    let (slot_id, caller_record) = caller_slot(
        ledger,
        &identity_hash,
        config.max_tracked_keys,
        config.window_seconds,
    )
    .await?;
    let Some(caller_record) = caller_record else {
        return Ok(());
    };
    let mut caller = state_from(
        Some(&caller_record),
        Some(&identity_hash),
        now,
        config.window_seconds,
    );
    caller.failures = caller.failures.saturating_add(1);
    if caller.failures >= u64::from(config.max_failures) {
        let exponent = caller
            .failures
            .saturating_sub(u64::from(config.max_failures))
            .min(20) as u32;
        let lockout = config
            .base_lockout_seconds
            .saturating_mul(1_u64.checked_shl(exponent).unwrap_or(u64::MAX))
            .min(config.max_lockout_seconds);
        caller.locked_until_ms = caller
            .locked_until_ms
            .max(now.saturating_add(lockout.saturating_mul(1000)));
    }
    put_state(ledger, &slot_id, &caller, Some(caller_record.version)).await?;
    Ok(())
}

/// A valid code clears the failure streak, but preserves the admitted-attempt
/// count for the current window, matching Alpha's behavior.
pub(crate) async fn record_success(
    ledger: &Arc<dyn CapabilityLedger>,
    agent_id: &str,
    config: &PeerPairingThrottleConfig,
) -> Result<(), String> {
    let now = now_ms();
    let identity_hash = caller_hash(agent_id);
    if let Some(global_record) = ledger
        .get(COLLECTION, GLOBAL_RECORD)
        .await
        .map_err(|error| error.public_message())?
    {
        let mut global = state_from(
            Some(&global_record),
            None,
            now,
            config.global_window_seconds,
        );
        global.failures = 0;
        global.locked_until_ms = 0;
        put_state(ledger, GLOBAL_RECORD, &global, Some(global_record.version)).await?;
    }
    let (slot_id, caller_record) = caller_slot(
        ledger,
        &identity_hash,
        config.max_tracked_keys,
        config.window_seconds,
    )
    .await?;
    if let Some(caller_record) = caller_record {
        let mut caller = state_from(
            Some(&caller_record),
            Some(&identity_hash),
            now,
            config.window_seconds,
        );
        caller.failures = 0;
        caller.locked_until_ms = 0;
        put_state(ledger, &slot_id, &caller, Some(caller_record.version)).await?;
    }
    Ok(())
}

/// Credential-free throttle status projection.
pub(crate) async fn status(
    ledger: &Arc<dyn CapabilityLedger>,
    config: &PeerPairingThrottleConfig,
) -> Result<Value, String> {
    let now = now_ms();
    let global_record = ledger
        .get(COLLECTION, GLOBAL_RECORD)
        .await
        .map_err(|error| error.public_message())?;
    let global = state_from(
        global_record.as_ref(),
        None,
        now,
        config.global_window_seconds,
    );
    let open = evaluate(
        &global,
        now,
        config.global_max_attempts,
        config.global_window_seconds,
    )
    .is_some();
    let rows = ledger
        .list(
            COLLECTION,
            None,
            config
                .max_tracked_keys
                .saturating_add(1)
                .min(MAX_LEDGER_SCAN),
        )
        .await
        .map_err(|error| error.public_message())?;
    let caller_rows = rows
        .iter()
        .filter(|row| row.record_id.starts_with("caller_"))
        .collect::<Vec<_>>();
    let active_cutoff = now.saturating_sub(config.window_seconds.saturating_mul(1000));
    let tracked = caller_rows
        .iter()
        .filter(|row| {
            row.body
                .get("last_touched_ms")
                .and_then(Value::as_u64)
                .is_some_and(|last_touched| last_touched >= active_cutoff)
                || row
                    .body
                    .get("locked_until_ms")
                    .and_then(Value::as_u64)
                    .is_some_and(|locked_until| locked_until > now)
        })
        .count();
    let caller_locked = caller_rows
        .iter()
        .filter(|row| {
            row.body
                .get("locked_until_ms")
                .and_then(Value::as_u64)
                .is_some_and(|locked_until| locked_until > now)
        })
        .count();
    Ok(json!({
        "enabled": true,
        "persistent": true,
        "max_attempts_per_identity": config.max_attempts_per_identity,
        "window_seconds": config.window_seconds,
        "max_failures": config.max_failures,
        "global_max_attempts": config.global_max_attempts,
        "global_window_seconds": config.global_window_seconds,
        "breaker_failures": config.breaker_failures,
        "breaker_cooldown_seconds": config.breaker_cooldown_seconds,
        "max_lockout_seconds": config.max_lockout_seconds,
        "max_tracked_keys": config.max_tracked_keys,
        "tracked_keys": tracked,
        "caller_locked_keys": caller_locked,
        "global_attempts_in_window": global.attempts,
        "global_failures_in_streak": global.failures,
        "global_locked": global.locked_until_ms > now,
        "open": open,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caller_keys_are_hashed_and_not_reversible() {
        let digest = caller_hash("alpha-agent-42");
        assert_eq!(digest.len(), 64);
        assert!(!digest.contains("alpha-agent-42"));
        assert_eq!(digest, caller_hash("alpha-agent-42"));
    }

    #[test]
    fn windows_reset_attempts_and_failures_but_keep_lockouts() {
        let previous = WindowRecord {
            identity_hash: Some("hashed-id".into()),
            window_started_ms: 1_000,
            attempts: 5,
            failures: 3,
            locked_until_ms: 20_000,
            trips: 2,
            last_touched_ms: 2_000,
        };
        let persisted = LedgerRecord {
            collection: COLLECTION.into(),
            record_id: "caller_00000".into(),
            owner_id: "owner".into(),
            state: "active".into(),
            version: 1,
            body: body(&previous),
            created_at: String::new(),
            updated_at: String::new(),
        };
        let refreshed = state_from(Some(&persisted), Some("hashed-id"), 400_000, 300);
        assert_eq!(refreshed.attempts, 0);
        assert_eq!(refreshed.failures, 0);
        assert_eq!(refreshed.locked_until_ms, previous.locked_until_ms);
        assert_eq!(refreshed.trips, previous.trips);
    }

    #[test]
    fn admission_refuses_locked_and_exhausted_windows() {
        let locked = WindowRecord {
            locked_until_ms: 5_000,
            ..WindowRecord::default()
        };
        assert_eq!(
            evaluate(&locked, 1_000, 5, 300),
            Some(("too many failed pairing attempts".into(), 4))
        );
        let exhausted = WindowRecord {
            window_started_ms: 1_000,
            attempts: 5,
            ..WindowRecord::default()
        };
        assert_eq!(
            evaluate(&exhausted, 2_000, 5, 300),
            Some((
                "pairing attempt budget exhausted for this window".into(),
                299
            ))
        );
    }
}
