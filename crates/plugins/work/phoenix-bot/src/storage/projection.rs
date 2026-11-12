//! The bot's JSON projection.
//!
//! The host had this. So did the enterprise routes, in a slightly different
//! shape. Two projections of one bot is how a panel shows two different
//! fleets.
//!
//! So the projection lives with the bot, and the host asks for it. The JSON is
//! exactly what it was — same keys, same nulls — because a projection that
//! changes shape is a broken client, not a refactor.

use serde_json::{json, Value};

use crate::presets::get_role_preset;

/// The bot as the fleet sees it.
pub fn bot_json(row: &phoenix_storage_surrealdb::BotRow) -> Value {
    let capabilities: Value = serde_json::from_str(&row.capabilities).unwrap_or_else(|_| json!([]));
    let toolsets: Value = serde_json::from_str(&row.toolsets).unwrap_or_else(|_| json!([]));
    let skills: Value = serde_json::from_str(&row.skills).unwrap_or_else(|_| json!([]));

    let preset = get_role_preset(&row.role);
    let capabilities = if capabilities.as_array().map_or(true, |a| a.is_empty()) {
        serde_json::to_value(preset.capabilities).unwrap_or_default()
    } else {
        capabilities
    };
    let toolsets = if toolsets.as_array().map_or(true, |a| a.is_empty()) {
        serde_json::to_value(preset.toolsets).unwrap_or_default()
    } else {
        toolsets
    };
    let skills = if skills.as_array().map_or(true, |a| a.is_empty()) {
        serde_json::to_value(preset.skills).unwrap_or_default()
    } else {
        skills
    };

    let metadata: Value = row
        .metadata
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or(Value::Null);
    let budget: Value = row
        .budget
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or(Value::Null);
    let dispatchable = phoenix_core::BotState::parse(&row.state)
        .is_some_and(|state| state.is_dispatchable())
        && row.paused_reason.is_none();
    json!({
        "id": row.id,
        "name": row.name,
        "display_name": row.display_name,
        "role": row.role,
        "state": row.state,
        "status": row.state,
        "alive": row.state == "active" || dispatchable,
        "model": row.model,
        "soul": row.soul,
        "department": row.department,
        "capabilities": capabilities,
        "toolsets": toolsets,
        "skills": skills,
        "budget": budget,
        "max_concurrency": row.max_concurrency,
        "paused": row.paused_reason.is_some(),
        "paused_reason": row.paused_reason,
        "paused_at": row.paused_at,
        "dispatchable": dispatchable,
        "last_heartbeat_at": row.last_heartbeat_at,
        "heartbeat_task_id": row.heartbeat_task_id,
        "heartbeat_details": row.heartbeat_details,
        "version": row.version,
        "metadata": metadata,
        "created_at": row.created_at,
        "updated_at": row.updated_at,
        "last_active": row.updated_at,
        "archived_at": row.archived_at,
    })
}

/// One workforce event, as the audit trail shows it.
pub fn event_json(row: &phoenix_storage_surrealdb::WorkforceEventRow) -> Value {
    let payload: Value = serde_json::from_str(&row.payload).unwrap_or(Value::Null);
    json!({
        "id": row.id,
        "entity_kind": row.entity_kind,
        "entity_id": row.entity_id,
        "seq": row.seq,
        "sequence": row.seq,
        "kind": row.kind,
        "event_type": row.kind,
        "from_state": row.from_state,
        "to_state": row.to_state,
        "actor": row.actor,
        "message": row.message,
        "payload": payload,
        "created_at": row.created_at,
        "timestamp": row.created_at,
    })
}
