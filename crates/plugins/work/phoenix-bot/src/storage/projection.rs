//! Bot projections for API consumers.
//!
//! The declared surface - `capabilities`, `toolsets`, `skills` - is the stored
//! profile verbatim, so an empty declaration stays empty. The role preset is
//! advice, never a declaration: it is only reported under the separate
//! `suggested_*` keys. A UI must render those as suggestions and must never
//! baseline an editor or a save on them (H4-3).

use serde_json::{json, Value};

use crate::presets::get_role_preset;

/// Read one stored string list exactly as the row holds it.
///
/// The store wrote these lists, so an unreadable value is a data defect worth
/// naming - never a reason to substitute the role preset. It is projected as
/// empty and the field is logged so the defect stays diagnosable.
pub(crate) fn stored_string_list(field: &str, raw: &str) -> Vec<String> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    match serde_json::from_str(raw) {
        Ok(values) => values,
        Err(error) => {
            tracing::warn!(
                field,
                %error,
                "a stored bot list is unreadable; projecting it as empty"
            );
            Vec::new()
        }
    }
}

pub fn bot_json(row: &phoenix_storage_surrealdb::BotRow) -> Value {
    let capabilities = stored_string_list("capabilities", &row.capabilities);
    let toolsets = stored_string_list("toolsets", &row.toolsets);
    let skills = stored_string_list("skills", &row.skills);

    let preset = get_role_preset(&row.role);
    // The preset's toolsets plus the shared work surface: what the role would
    // offer a bot that declared nothing. Advisory only - never saved as a
    // declaration.
    let suggested_toolsets = crate::presets::effective_toolsets(&[], preset);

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
        "suggested_capabilities": preset.capabilities,
        "suggested_toolsets": suggested_toolsets,
        "suggested_skills": preset.skills,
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
