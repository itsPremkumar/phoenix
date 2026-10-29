//! Workforce persistence: bot profiles, the kill switch, swarms, task assignment and the
//! agent-to-agent message plane.
//!
//! `tasks.assigned_bot` selects the execution-time model/profile; `task_swarm_assignments` records
//! exact swarm ownership for budget, concurrency, and settlement accounting. Neither relation
//! grants tools or permissions.

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::str::FromStr;

use phoenix_core::{
    normalize_bot_name, AgentId, AgentMessageId, AgentMessageKind, BotState, Budget, EventId,
    GoalId, PhoenixError, Result, SpecialistRole, SwarmId, SwarmState, TaskId, TaskState,
    MAX_MESSAGE_CHARS,
};

use crate::store::{append_task_event_in_conn, task_from_row, Store, TaskRow};

const MAX_SOUL_BYTES: usize = 32 * 1024;
const MAX_PROFILE_NOTE_BYTES: usize = 8 * 1024;
const MAX_PROFILE_EVIDENCE_BYTES: usize = 32 * 1024;
const MAX_BUDGET_JSON_BYTES: usize = 8 * 1024;
const MAX_METADATA_JSON_BYTES: usize = 8 * 1024;
const MAX_PAYLOAD_JSON_BYTES: usize = 16 * 1024;
const MAX_DECLARED_ITEMS: usize = 32;
const MAX_DECLARED_ITEM_CHARS: usize = 64;
const MAX_LIST_LIMIT: usize = 500;
pub const MAX_SWARM_MEMBERS: usize = 4_096;
pub const MAX_SWARM_CONCURRENCY: u32 = 16;
const MAX_SWARM_RESULT_TASKS: usize = 64;

fn validate_swarm_task_checkpoint(actor: &str, summary: &str, artifacts: &Value) -> Result<()> {
    if actor.trim().is_empty() || actor.len() > 256 {
        return Err(PhoenixError::Invalid(
            "checkpoint actor must be 1 to 256 bytes".into(),
        ));
    }
    if summary.trim().is_empty() || summary.len() > 8 * 1024 {
        return Err(PhoenixError::Invalid(
            "checkpoint summary must be 1 to 8192 bytes".into(),
        ));
    }
    let Some(items) = artifacts.as_array() else {
        return Err(PhoenixError::Invalid(
            "checkpoint artifacts must be an array".into(),
        ));
    };
    if items.len() > MAX_DECLARED_ITEMS
        || items
            .iter()
            .any(|item| !item.is_string() && !item.is_object())
        || serde_json::to_vec(artifacts)
            .map(|encoded| encoded.len() > MAX_PAYLOAD_JSON_BYTES)
            .unwrap_or(true)
    {
        return Err(PhoenixError::Invalid(
            "checkpoint artifacts must contain at most 32 strings or objects and fit within 16 KiB"
                .into(),
        ));
    }
    Ok(())
}

const BOT_COLUMNS: &str = "id, name, display_name, role, state, model, soul, department, capabilities, toolsets, skills, budget, max_concurrency, paused_reason, paused_at, last_heartbeat_at, heartbeat_task_id, heartbeat_details, version, metadata, created_at, updated_at, archived_at";
const SWARM_COLUMNS: &str = "id, goal_id, name, state, strategy, max_concurrency, budget, plan_summary, result, error, terminal_reason, created_at, updated_at, started_at, ended_at";
const MESSAGE_COLUMNS: &str = "id, swarm_id, topic, from_bot, to_bot, kind, content, payload, correlation_id, status, read_at, acked_at, created_at";

/// A durable bot profile.
#[derive(Debug, Clone, Serialize)]
pub struct BotRow {
    pub id: String,
    pub name: String,
    pub display_name: Option<String>,
    pub role: String,
    pub state: String,
    pub model: Option<String>,
    pub soul: Option<String>,
    pub department: String,
    pub capabilities: String,
    pub toolsets: String,
    pub skills: String,
    pub budget: Option<String>,
    pub max_concurrency: i64,
    pub paused_reason: Option<String>,
    pub paused_at: Option<String>,
    pub last_heartbeat_at: Option<String>,
    pub heartbeat_task_id: Option<String>,
    pub heartbeat_details: Option<String>,
    pub version: i64,
    pub metadata: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub archived_at: Option<String>,
}

/// Operator patch. Absent fields are unchanged; for `model` and `soul` an empty string clears
/// the field.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BotPatch {
    pub display_name: Option<String>,
    pub role: Option<String>,
    pub soul: Option<String>,
    pub model: Option<String>,
    pub department: Option<String>,
    pub capabilities: Option<Vec<String>>,
    pub toolsets: Option<Vec<String>>,
    pub skills: Option<Vec<String>>,
    pub budget: Option<Budget>,
    pub max_concurrency: Option<u32>,
    pub metadata: Option<Value>,
}

/// Immutable snapshot of one bot prompt version. Permissions and capabilities are not stored in
/// the editable prompt revision stream.
#[derive(Debug, Clone, Serialize)]
pub struct BotProfileRevisionRow {
    pub bot_id: String,
    pub revision: i64,
    pub soul: Option<String>,
    pub source: String,
    pub author: String,
    pub note: Option<String>,
    pub created_at: String,
}

/// Reviewable prompt-only change proposed against a specific bot version.
#[derive(Debug, Clone, Serialize)]
pub struct BotProfileProposalRow {
    pub id: String,
    pub bot_id: String,
    pub base_version: i64,
    pub proposed_soul: Option<String>,
    pub rationale: String,
    pub evidence: Option<String>,
    pub proposer: String,
    pub state: String,
    pub reviewer: Option<String>,
    pub review_note: Option<String>,
    pub created_at: String,
    pub reviewed_at: Option<String>,
}

/// Execution shape selected for a persisted goal-bound swarm.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwarmStrategy {
    #[default]
    GoalDag,
    SequentialWorkflow,
    ConcurrentWorkflow,
    AgentRearrange,
}

impl SwarmStrategy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GoalDag => "goal_dag",
            Self::SequentialWorkflow => "sequential_workflow",
            Self::ConcurrentWorkflow => "concurrent_workflow",
            Self::AgentRearrange => "agent_rearrange",
        }
    }
}

/// A swarm bound to one goal's task graph.
#[derive(Debug, Clone, Serialize)]
pub struct SwarmRow {
    pub id: String,
    pub goal_id: String,
    pub name: Option<String>,
    pub state: String,
    pub strategy: String,
    pub max_concurrency: i64,
    pub budget: Option<String>,
    pub plan_summary: Option<String>,
    pub result: Option<String>,
    pub error: Option<String>,
    pub terminal_reason: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
}

/// A task scoped to a swarm's explicit assignment relation.
#[derive(Debug, Clone)]
pub struct SwarmTaskRow {
    pub task: TaskRow,
    pub assigned_bot: Option<String>,
}

/// Auditable task handoff between two members of one swarm.
#[derive(Debug, Clone, Serialize)]
pub struct SwarmTaskHandoffRow {
    pub swarm_id: String,
    pub task_id: String,
    pub from_bot: Option<String>,
    pub to_bot: String,
    pub previous_state: String,
    pub state: String,
    pub attempts: i64,
    pub reason: String,
    pub handed_off_at: String,
}

/// Immutable version of a shared swarm plan, with an explicit proposal review state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwarmPlanRevisionRow {
    pub id: String,
    pub swarm_id: String,
    pub version: i64,
    pub base_version: i64,
    pub state: String,
    pub plan_json: String,
    pub rationale: String,
    pub proposer: String,
    pub reviewer: Option<String>,
    pub review_note: Option<String>,
    pub created_at: String,
    pub reviewed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SwarmMemberRow {
    pub swarm_id: String,
    pub bot_id: String,
    pub role: Option<String>,
    pub state: String,
    pub joined_at: String,
}

/// Swarm budget: the shared run budget shape plus a dispatched-task ceiling.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SwarmBudget {
    pub max_tasks: Option<u32>,
    #[serde(flatten)]
    pub run: Budget,
}

/// Durable swarm budget and usage snapshot attached to an exact task assignment.
#[derive(Debug, Clone)]
pub struct SwarmBudgetState {
    pub swarm_id: String,
    pub budget: Budget,
    pub snapshot: phoenix_core::BudgetSnapshot,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkforceEventRow {
    pub id: String,
    pub entity_kind: String,
    pub entity_id: String,
    pub seq: i64,
    pub kind: String,
    pub from_state: Option<String>,
    pub to_state: Option<String>,
    pub actor: Option<String>,
    pub message: Option<String>,
    pub payload: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentMessageRow {
    pub id: String,
    pub swarm_id: Option<String>,
    pub topic: Option<String>,
    pub from_bot: String,
    pub to_bot: Option<String>,
    pub kind: String,
    pub content: String,
    pub payload: String,
    pub correlation_id: Option<String>,
    pub status: String,
    pub read_at: Option<String>,
    pub acked_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct KillSwitchRow {
    pub active: bool,
    pub reason: Option<String>,
    pub changed_at: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct BotUsageTotals {
    pub runs: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_micros: i64,
}

fn bot_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<BotRow> {
    Ok(BotRow {
        id: row.get(0)?,
        name: row.get(1)?,
        display_name: row.get(2)?,
        role: row.get(3)?,
        state: row.get(4)?,
        model: row.get(5)?,
        soul: row.get(6)?,
        department: row.get(7)?,
        capabilities: row.get(8)?,
        toolsets: row.get(9)?,
        skills: row.get(10)?,
        budget: row.get(11)?,
        max_concurrency: row.get(12)?,
        paused_reason: row.get(13)?,
        paused_at: row.get(14)?,
        last_heartbeat_at: row.get(15)?,
        heartbeat_task_id: row.get(16)?,
        heartbeat_details: row.get(17)?,
        version: row.get(18)?,
        metadata: row.get(19)?,
        created_at: row.get(20)?,
        updated_at: row.get(21)?,
        archived_at: row.get(22)?,
    })
}

fn profile_revision_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<BotProfileRevisionRow> {
    Ok(BotProfileRevisionRow {
        bot_id: row.get(0)?,
        revision: row.get(1)?,
        soul: row.get(2)?,
        source: row.get(3)?,
        author: row.get(4)?,
        note: row.get(5)?,
        created_at: row.get(6)?,
    })
}

fn profile_proposal_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<BotProfileProposalRow> {
    Ok(BotProfileProposalRow {
        id: row.get(0)?,
        bot_id: row.get(1)?,
        base_version: row.get(2)?,
        proposed_soul: row.get(3)?,
        rationale: row.get(4)?,
        evidence: row.get(5)?,
        proposer: row.get(6)?,
        state: row.get(7)?,
        reviewer: row.get(8)?,
        review_note: row.get(9)?,
        created_at: row.get(10)?,
        reviewed_at: row.get(11)?,
    })
}

const PROFILE_REVISION_COLUMNS: &str = "bot_id, revision, soul, source, author, note, created_at";
const PROFILE_PROPOSAL_COLUMNS: &str = "id, bot_id, base_version, proposed_soul, rationale, evidence, proposer, state, reviewer, review_note, created_at, reviewed_at";

fn append_profile_revision_in_conn(
    connection: &Connection,
    bot_id: &str,
    soul: Option<&str>,
    source: &str,
    author: &str,
    note: Option<&str>,
    created_at: &str,
) -> Result<i64> {
    let revision: i64 = connection
        .query_row(
            "SELECT COALESCE(MAX(revision), 0) + 1 FROM bot_profile_revisions WHERE bot_id = ?1",
            params![bot_id],
            |row| row.get(0),
        )
        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
    connection
        .execute(
            "INSERT INTO bot_profile_revisions(bot_id, revision, soul, source, author, note, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![bot_id, revision, soul, source, author, note, created_at],
        )
        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
    Ok(revision)
}

fn swarm_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SwarmRow> {
    Ok(SwarmRow {
        id: row.get(0)?,
        goal_id: row.get(1)?,
        name: row.get(2)?,
        state: row.get(3)?,
        strategy: row.get(4)?,
        max_concurrency: row.get(5)?,
        budget: row.get(6)?,
        plan_summary: row.get(7)?,
        result: row.get(8)?,
        error: row.get(9)?,
        terminal_reason: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
        started_at: row.get(13)?,
        ended_at: row.get(14)?,
    })
}

fn message_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AgentMessageRow> {
    Ok(AgentMessageRow {
        id: row.get(0)?,
        swarm_id: row.get(1)?,
        topic: row.get(2)?,
        from_bot: row.get(3)?,
        to_bot: row.get(4)?,
        kind: row.get(5)?,
        content: row.get(6)?,
        payload: row.get(7)?,
        correlation_id: row.get(8)?,
        status: row.get(9)?,
        read_at: row.get(10)?,
        acked_at: row.get(11)?,
        created_at: row.get(12)?,
    })
}

fn event_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorkforceEventRow> {
    Ok(WorkforceEventRow {
        id: row.get(0)?,
        entity_kind: row.get(1)?,
        entity_id: row.get(2)?,
        seq: row.get(3)?,
        kind: row.get(4)?,
        from_state: row.get(5)?,
        to_state: row.get(6)?,
        actor: row.get(7)?,
        message: row.get(8)?,
        payload: row.get(9)?,
        created_at: row.get(10)?,
    })
}

fn validate_role(role: &str) -> Result<String> {
    SpecialistRole::parse(role)
        .map(|role| role.as_str().to_string())
        .ok_or_else(|| {
            PhoenixError::Invalid(format!(
                "unknown specialist role `{role}`; query /api/agents for available roles"
            ))
        })
}

fn validate_department(department: &str) -> Result<String> {
    let department = department.trim().to_ascii_lowercase();
    if department.is_empty() || department.len() > 64 {
        return Err(PhoenixError::Invalid(
            "department must be 1 to 64 characters".into(),
        ));
    }
    if !department
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(PhoenixError::Invalid(
            "department may contain only a-z, 0-9, `_` and `-`".into(),
        ));
    }
    Ok(department)
}

fn validate_optional_text(value: Option<&str>, field: &str, max_bytes: usize) -> Result<()> {
    if let Some(value) = value {
        if value.len() > max_bytes {
            return Err(PhoenixError::Invalid(format!(
                "{field} must be at most {max_bytes} bytes"
            )));
        }
    }
    Ok(())
}

fn validate_declared(items: &[String], field: &str) -> Result<()> {
    if items.len() > MAX_DECLARED_ITEMS {
        return Err(PhoenixError::Invalid(format!(
            "{field} may list at most {MAX_DECLARED_ITEMS} entries"
        )));
    }
    for item in items {
        if item.trim().is_empty() || item.len() > MAX_DECLARED_ITEM_CHARS {
            return Err(PhoenixError::Invalid(format!(
                "{field} entries must be 1 to {MAX_DECLARED_ITEM_CHARS} characters"
            )));
        }
    }
    Ok(())
}

fn declared_json(items: &[String], field: &str) -> Result<String> {
    validate_declared(items, field)?;
    serde_json::to_string(items).map_err(|e| PhoenixError::Invalid(e.to_string()))
}

fn validate_json_size(value: Option<&str>, field: &str, max_bytes: usize) -> Result<()> {
    if let Some(value) = value {
        if value.len() > max_bytes {
            return Err(PhoenixError::Invalid(format!(
                "{field} must be at most {max_bytes} bytes"
            )));
        }
    }
    Ok(())
}

fn max_limit(limit: usize) -> i64 {
    limit.clamp(1, MAX_LIST_LIMIT) as i64
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    let mut chars = value.chars();
    let mut result: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        result.push_str("…[truncated]");
    }
    result
}

fn swarm_result_in_conn(connection: &Connection, goal_id: &str, swarm_id: &str) -> Result<String> {
    let mut stmt = connection
        .prepare(
            "SELECT t.id, t.title, t.state, t.assigned_bot, t.result, t.error FROM tasks t JOIN task_swarm_assignments a ON a.task_id = t.id WHERE t.goal_id = ?1 AND a.swarm_id = ?2 ORDER BY t.created_at ASC, t.id ASC LIMIT ?3",
        )
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
    let rows = stmt
        .query_map(
            params![goal_id, swarm_id, MAX_SWARM_RESULT_TASKS as i64 + 1],
            |row| {
                Ok(serde_json::json!({
                    "task_id": row.get::<_, String>(0)?,
                    "title": truncate_chars(&row.get::<_, String>(1)?, 128),
                    "state": row.get::<_, String>(2)?,
                    "bot_id": row.get::<_, Option<String>>(3)?,
                    "result": row.get::<_, Option<String>>(4)?.as_deref().map(|s| truncate_chars(s, 2048)),
                    "error": row.get::<_, Option<String>>(5)?.as_deref().map(|s| truncate_chars(s, 512)),
                }))
            },
        )
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
    let truncated = rows.len() > MAX_SWARM_RESULT_TASKS;
    let state_counts = {
        let mut statement = connection
            .prepare("SELECT t.state, COUNT(*), SUM(CASE WHEN t.result IS NOT NULL AND trim(t.result) != '' THEN 1 ELSE 0 END), SUM(CASE WHEN t.error IS NOT NULL AND trim(t.error) != '' THEN 1 ELSE 0 END) FROM tasks t JOIN task_swarm_assignments a ON a.task_id = t.id WHERE t.goal_id = ?1 AND a.swarm_id = ?2 GROUP BY t.state ORDER BY t.state")
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        let rows = statement
            .query_map(params![goal_id, swarm_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|error| PhoenixError::Storage(error.to_string()))?
    };
    let mut by_state = serde_json::Map::new();
    let (mut total, mut with_result, mut with_error) = (0i64, 0i64, 0i64);
    for (state, count, results, errors) in state_counts {
        total += count;
        with_result += results;
        with_error += errors;
        by_state.insert(state, serde_json::Value::from(count));
    }
    let mut result = serde_json::json!({
        "version": 1,
        "summary": {
            "total_tasks": total,
            "reported_tasks": rows.len().min(MAX_SWARM_RESULT_TASKS),
            "by_state": by_state,
            "tasks_with_result": with_result,
            "tasks_with_error": with_error,
            "truncated": truncated,
        },
        "tasks": rows.into_iter().take(MAX_SWARM_RESULT_TASKS).collect::<Vec<_>>(),
        "truncated": truncated,
    });
    let encoded =
        serde_json::to_string(&result).map_err(|e| PhoenixError::Storage(e.to_string()))?;
    if encoded.len() <= 256 * 1024 {
        return Ok(encoded);
    }
    // Keep the persisted record strictly bounded even if outputs contain many escaped control
    // characters. Retain the aggregate synthesis metadata and omit per-task detail in this rare case.
    result["tasks"] = serde_json::json!([]);
    result["truncated"] = serde_json::json!(true);
    result["summary"]["truncated"] = serde_json::json!(true);
    result["summary"]["reported_tasks"] = serde_json::json!(0);
    serde_json::to_string(&result).map_err(|e| PhoenixError::Storage(e.to_string()))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn append_workforce_event_in_conn(
    connection: &Connection,
    entity_kind: &str,
    entity_id: &str,
    kind: &str,
    from_state: Option<&str>,
    to_state: Option<&str>,
    actor: Option<&str>,
    message: Option<&str>,
    payload: &Value,
    created_at: &str,
) -> Result<i64> {
    let seq: i64 = connection
        .query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM workforce_events WHERE entity_kind = ?1 AND entity_id = ?2",
            params![entity_kind, entity_id],
            |row| row.get(0),
        )
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
    connection
        .execute(
            "INSERT INTO workforce_events(id, entity_kind, entity_id, seq, kind, from_state, to_state, actor, message, payload, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                EventId::new().to_string(),
                entity_kind,
                entity_id,
                seq,
                kind,
                from_state,
                to_state,
                actor,
                message,
                payload.to_string(),
                created_at,
            ],
        )
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
    Ok(seq)
}

pub(crate) fn kill_switch_active_in_conn(connection: &Connection) -> Result<bool> {
    let active: Option<i64> = connection
        .query_row(
            "SELECT active FROM kill_switch WHERE id = 'global'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
    Ok(active.unwrap_or(0) != 0)
}

/// Choose a healthy replacement bot for a recovered swarm task. If no member has
/// capacity, returning `None` for the replacement deliberately makes the task
/// available to the generic worker pool instead of pinning it to a dead bot.
pub(crate) fn task_recovery_assignment_in_conn(
    connection: &Connection,
    task_id: &str,
    now: &str,
    will_retry: bool,
) -> Result<(Option<String>, Option<String>, Option<String>)> {
    let assignment: Option<(Option<String>, Option<String>, Option<String>)> = connection
        .query_row(
            "SELECT t.assigned_bot, t.role, a.swarm_id FROM tasks t LEFT JOIN task_swarm_assignments a ON a.task_id = t.id WHERE t.id = ?1 ORDER BY a.assigned_at DESC LIMIT 1",
            params![task_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
    let (previous_bot, role, swarm_id) = assignment.unwrap_or((None, None, None));
    let replacement = if !will_retry {
        previous_bot.clone()
    } else if let Some(swarm_id) = swarm_id.as_deref() {
        connection
            .query_row(
                "SELECT m.bot_id FROM swarm_members m JOIN bots b ON b.id = m.bot_id LEFT JOIN tasks running ON running.assigned_bot = b.id AND running.state = 'running' AND running.lease_expires_at > ?4 WHERE m.swarm_id = ?1 AND m.state = 'active' AND m.bot_id != COALESCE(?2, '') AND b.state IN ('active','sleeping') AND b.paused_at IS NULL GROUP BY m.bot_id, COALESCE(m.role, b.role), b.max_concurrency HAVING COUNT(running.id) < b.max_concurrency ORDER BY CASE WHEN ?3 IS NOT NULL AND COALESCE(m.role, b.role) = ?3 THEN 0 ELSE 1 END, COUNT(running.id), m.bot_id LIMIT 1",
                params![swarm_id, previous_bot, role, now],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| PhoenixError::Storage(e.to_string()))?
    } else {
        previous_bot.clone()
    };
    Ok((previous_bot, replacement, swarm_id))
}

fn bot_dispatchable_in_conn(connection: &Connection, bot_id: &str) -> Result<Option<BotRow>> {
    let row = connection
        .query_row(
            &format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"),
            params![bot_id],
            bot_from_row,
        )
        .optional()
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
    Ok(row)
}

fn swarm_budget_from_json(raw: Option<&str>) -> Result<SwarmBudget> {
    match raw {
        Some(raw) => serde_json::from_str(raw).map_err(|e| {
            PhoenixError::Storage(format!("stored swarm budget is not valid JSON: {e}"))
        }),
        None => Ok(SwarmBudget::default()),
    }
}

/// Reasons that currently block dispatch of a task assigned to a bot. An empty list means the
/// task may be claimed. This is the single implementation used by the claim loop and by the
/// task executor so a claim that slipped through a race is refused for the same reasons.
pub(crate) fn task_dispatch_blockers_in_conn(
    connection: &Connection,
    task_id: TaskId,
) -> Result<Vec<String>> {
    let mut blockers = Vec::new();
    let task: Option<(String, Option<String>, Option<String>)> = connection
        .query_row(
            "SELECT goal_id, assigned_bot, (SELECT swarm_id FROM task_swarm_assignments WHERE task_id = tasks.id) FROM tasks WHERE id = ?1",
            params![task_id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
    let Some((goal_id, Some(bot_id), assigned_swarm)) = task else {
        return Ok(blockers);
    };
    if let Some(swarm_id) = assigned_swarm.as_deref() {
        let membership: bool = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM swarms s JOIN swarm_members m ON m.swarm_id = s.id WHERE s.id = ?1 AND s.goal_id = ?2 AND m.bot_id = ?3)",
                params![swarm_id, goal_id, bot_id],
                |row| row.get(0),
            )
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        if !membership {
            blockers.push(format!(
                "task is assigned to swarm `{swarm_id}`, but bot `{bot_id}` is no longer a member"
            ));
            return Ok(blockers);
        }
    }
    if kill_switch_active_in_conn(connection)? {
        blockers.push("global kill switch is engaged".into());
    }
    let bot = bot_dispatchable_in_conn(connection, &bot_id)?;
    let Some(bot) = bot else {
        blockers.push(format!("assigned bot `{bot_id}` no longer exists"));
        return Ok(blockers);
    };
    let state = BotState::parse(&bot.state).ok_or_else(|| {
        PhoenixError::Storage(format!("invalid persisted bot state: {}", bot.state))
    })?;
    if !state.is_dispatchable() {
        blockers.push(format!("bot `{}` is {}", bot.name, state.as_str()));
    }
    if let Some(reason) = bot.paused_reason.as_deref() {
        blockers.push(format!("bot `{}` is paused: {reason}", bot.name));
    }

    // New assignments use exact task-to-swarm ownership. The membership fallback supports
    // databases created before this relation existed without attributing a mapped task to every
    // swarm its bot happens to join.
    let mut stmt = connection
        .prepare(
            "SELECT s.id, s.state, s.max_concurrency, s.budget, s.started_at FROM swarms s JOIN swarm_members m ON m.swarm_id = s.id WHERE s.goal_id = ?1 AND m.bot_id = ?2 AND (?3 IS NULL OR s.id = ?3)",
        )
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
    let swarms = stmt
        .query_map(params![goal_id, bot_id, assigned_swarm], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
    let now = Utc::now();
    for (swarm_id, raw_state, max_concurrency, budget_json, started_at) in swarms {
        let state = SwarmState::parse(&raw_state).ok_or_else(|| {
            PhoenixError::Storage(format!("invalid persisted swarm state: {raw_state}"))
        })?;
        match state {
            SwarmState::Planning => {
                blockers.push(format!("swarm `{swarm_id}` has not started"));
                continue;
            }
            SwarmState::Paused => {
                blockers.push(format!("swarm `{swarm_id}` is paused"));
                continue;
            }
            SwarmState::Running | SwarmState::Aggregating => {}
            _ => {
                // A terminal swarm no longer gates tasks it assigned.
                continue;
            }
        }
        let running: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM tasks t JOIN task_swarm_assignments a ON a.task_id = t.id WHERE a.swarm_id = ?3 AND t.state = 'running' AND t.lease_expires_at > ?2 AND t.id != ?4",
                params![goal_id, now.to_rfc3339(), swarm_id, task_id.to_string()],
                |row| row.get(0),
            )
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        if running >= max_concurrency {
            blockers.push(format!(
                "swarm `{swarm_id}` concurrency cap reached ({running}/{max_concurrency})"
            ));
        }
        let budget = swarm_budget_from_json(budget_json.as_deref())?;
        if let Some(max_tasks) = budget.max_tasks {
            let claimed: i64 = connection
                .query_row(
                    "SELECT COUNT(*) FROM tasks t JOIN task_swarm_assignments a ON a.task_id = t.id WHERE t.goal_id = ?1 AND t.attempts > 0 AND a.swarm_id = ?2",
                    params![goal_id, swarm_id],
                    |row| row.get(0),
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            if claimed >= max_tasks as i64 {
                blockers.push(format!(
                    "swarm `{swarm_id}` task budget exhausted ({claimed}/{max_tasks})"
                ));
            }
        }
        if let Some(wall_secs) = budget.run.max_wall_clock_secs {
            if let Some(started_at) = started_at.as_deref() {
                if let Ok(started) = chrono::DateTime::parse_from_rfc3339(started_at) {
                    let elapsed = now.signed_duration_since(started.with_timezone(&Utc));
                    if elapsed.num_seconds() >= wall_secs as i64 {
                        blockers.push(format!("swarm `{swarm_id}` wall-clock budget exhausted"));
                    }
                }
            }
        }
        let (input, output, cost, steps): (i64, i64, i64, i64) = connection
            .query_row(
                "SELECT COALESCE(SUM(r.tokens_in), 0), COALESCE(SUM(r.tokens_out), 0), COALESCE(SUM(r.cost_micros), 0), COALESCE(SUM(r.steps), 0) FROM task_runs tr JOIN runs r ON r.id = tr.run_id JOIN task_swarm_assignments a ON a.task_id = tr.task_id WHERE a.swarm_id = ?2",
                params![goal_id, swarm_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let tool_calls: i64 = connection
            .query_row(
                "WITH RECURSIVE run_tree(root_id, run_id) AS (SELECT tr.run_id, tr.run_id FROM task_swarm_assignments a JOIN task_runs tr ON tr.task_id = a.task_id WHERE a.swarm_id = ?1 UNION ALL SELECT run_tree.root_id, child.id FROM runs child JOIN run_tree ON child.parent_run_id = run_tree.run_id) SELECT COUNT(*) FROM run_tree JOIN messages m ON m.run_id = run_tree.run_id WHERE m.role = 'tool' AND m.tool_call_id IS NOT NULL",
                params![swarm_id],
                |row| row.get(0),
            )
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        for (dimension, used, limit) in [
            ("input token", input, budget.run.max_input_tokens),
            ("output token", output, budget.run.max_output_tokens),
            ("step", steps, budget.run.max_steps),
            ("tool call", tool_calls, budget.run.max_tool_calls),
        ] {
            if let Some(limit) = limit {
                if used >= limit as i64 {
                    blockers.push(format!(
                        "swarm `{swarm_id}` {dimension} budget exhausted ({used}/{limit})"
                    ));
                }
            }
        }
        if let Some(max_tokens) = budget.run.max_total_tokens {
            let tokens = input.saturating_add(output);
            if tokens >= max_tokens as i64 {
                blockers.push(format!(
                    "swarm `{swarm_id}` token budget exhausted ({tokens}/{max_tokens})"
                ));
            }
        }
        if let Some(max_cost) = budget.run.max_cost_micros {
            if cost >= max_cost as i64 {
                blockers.push(format!(
                    "swarm `{swarm_id}` cost budget exhausted ({cost}/{max_cost} micros)"
                ));
            }
        }
    }
    Ok(blockers)
}

impl Store {
    // ------------------------------------------------------------------ bots

    /// List only tasks explicitly assigned to this swarm, together with their selected bot.
    pub async fn list_swarm_tasks(&self, swarm_id: &str) -> Result<Vec<SwarmTaskRow>> {
        let swarm_id = swarm_id.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare("SELECT t.id, t.goal_id, t.parent_id, t.title, t.description, t.role, t.state, t.priority, t.acceptance, t.result, t.error, t.attempts, t.max_attempts, t.model, t.created_at, t.updated_at, t.started_at, t.ended_at, t.tokens_in, t.tokens_out, t.cost_micros, t.owner_agent, t.assigned_bot FROM tasks t JOIN task_swarm_assignments a ON a.task_id = t.id WHERE a.swarm_id = ?1 ORDER BY t.created_at ASC, t.id ASC LIMIT 500")
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![swarm_id], |row| {
                        Ok(SwarmTaskRow {
                            task: task_from_row(row)?,
                            assigned_bot: row.get(22)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Append a bounded, immutable checkpoint for a task assigned to this swarm.
    pub async fn record_swarm_task_checkpoint(
        &self,
        swarm_id: &str,
        task_id: &str,
        actor: &str,
        summary: &str,
        artifacts: &Value,
    ) -> Result<()> {
        validate_swarm_task_checkpoint(actor, summary, artifacts)?;
        let swarm_id = swarm_id.to_owned();
        let task_id = task_id.to_owned();
        let actor = actor.to_owned();
        let summary = summary.trim().to_owned();
        let artifacts = artifacts.clone();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .unchecked_transaction()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let assigned_swarm: Option<String> = tx
                    .query_row(
                        "SELECT a.swarm_id FROM task_swarm_assignments a JOIN tasks t ON t.id = a.task_id WHERE a.task_id = ?1",
                        params![task_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if assigned_swarm.as_deref() != Some(swarm_id.as_str()) {
                    return Err(PhoenixError::Invalid(
                        "task is not assigned to this swarm".into(),
                    ));
                }
                let now = Utc::now().to_rfc3339();
                append_workforce_event_in_conn(
                    &tx,
                    "swarm",
                    &swarm_id,
                    "task.checkpoint",
                    None,
                    None,
                    Some(&actor),
                    Some(&summary),
                    &serde_json::json!({"task_id":task_id,"summary":summary,"artifacts":artifacts}),
                    &now,
                )?;
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Reassign a non-running task to another dispatchable member without losing its history.
    /// Failed work is made retryable only while its configured attempt allowance remains.
    pub async fn reassign_swarm_task(
        &self,
        swarm_id: &str,
        task_id: &str,
        bot_id: &str,
        actor: &str,
        reason: &str,
        salvage_exhausted: bool,
    ) -> Result<SwarmTaskHandoffRow> {
        let (swarm_id, task_id, bot_id, actor, reason) = (
            swarm_id.to_owned(),
            task_id.to_owned(),
            bot_id.to_owned(),
            actor.trim().to_owned(),
            reason.trim().to_owned(),
        );
        if actor.is_empty() || actor.len() > 256 || reason.is_empty() || reason.len() > 2048 {
            return Err(PhoenixError::Invalid(
                "handoff actor must be 1..256 bytes and reason must be 1..2048 bytes".into(),
            ));
        }
        TaskId::from_str(&task_id).map_err(|_| PhoenixError::Invalid("invalid task id".into()))?;
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || pool.with_conn(|connection| {
            let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let swarm_state: Option<String> = tx.query_row(
                "SELECT state FROM swarms WHERE id = ?1", params![swarm_id], |row| row.get(0),
            ).optional().map_err(|error| PhoenixError::Storage(error.to_string()))?;
            match swarm_state.as_deref() {
                Some("running" | "paused") => {}
                Some(_) => return Err(PhoenixError::Invalid("tasks can only be handed off in a running or paused swarm".into())),
                None => return Err(PhoenixError::NotFound { entity: "swarm", id: swarm_id.clone() }),
            }
            let target_member: Option<(String, String, Option<String>)> = tx.query_row(
                "SELECT m.state, b.state, b.paused_at FROM swarm_members m JOIN bots b ON b.id = m.bot_id WHERE m.swarm_id = ?1 AND m.bot_id = ?2",
                params![swarm_id, bot_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            ).optional().map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let Some((member_state, bot_state, paused_at)) = target_member else {
                return Err(PhoenixError::Invalid("target bot is not a member of this swarm".into()));
            };
            if member_state != "active" || BotState::parse(&bot_state).is_none_or(|state| !state.is_dispatchable()) || paused_at.is_some() {
                return Err(PhoenixError::Invalid("target bot is not dispatchable".into()));
            }
            let current: Option<(Option<String>, String, i64, i64, bool, bool)> = tx.query_row(
                "SELECT t.assigned_bot, t.state, t.attempts, t.max_attempts, (t.lease_expires_at IS NOT NULL AND julianday(t.lease_expires_at) > julianday('now')), t.cancel_requested FROM tasks t JOIN task_swarm_assignments a ON a.task_id = t.id WHERE a.swarm_id = ?1 AND t.id = ?2",
                params![swarm_id, task_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get::<_, i64>(4)? != 0, row.get::<_, i64>(5)? != 0)),
            ).optional().map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let Some((from_bot, previous_state, attempts, max_attempts, live_lease, cancel_requested)) = current else {
                return Err(PhoenixError::NotFound { entity: "swarm task", id: task_id.clone() });
            };
            if from_bot.as_deref() == Some(bot_id.as_str()) {
                return Err(PhoenixError::Invalid("task is already assigned to the target bot".into()));
            }
            if cancel_requested || live_lease {
                return Err(PhoenixError::Invalid("task has a cancellation request or a live worker lease".into()));
            }
            let salvaged = previous_state == "failed" && attempts >= max_attempts && salvage_exhausted;
            if salvaged {
                let already_salvaged: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM task_events WHERE task_id = ?1 AND kind = 'task.salvaged')",
                    params![task_id],
                    |row| row.get(0),
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if already_salvaged {
                    return Err(PhoenixError::Invalid("this task has already used its one-time salvage attempt".into()));
                }
            }
            let next_state = match previous_state.as_str() {
                "pending" | "ready" | "waiting_dependency" | "retrying" => previous_state.clone(),
                "failed" if attempts < max_attempts => "retrying".to_owned(),
                "failed" if salvaged => "retrying".to_owned(),
                "failed" => return Err(PhoenixError::Invalid("task exhausted its retry allowance; use explicit salvage to grant one more attempt".into())),
                "running" => return Err(PhoenixError::Invalid("a running task cannot be handed off; stop or recover its worker first".into())),
                _ => return Err(PhoenixError::Invalid("only non-running, non-verified tasks can be handed off".into())),
            };
            let now = Utc::now().to_rfc3339();
            let updated = tx.execute(
                "UPDATE tasks SET assigned_bot = ?1, state = ?2, max_attempts = CASE WHEN ?6 = 1 THEN max_attempts + 1 ELSE max_attempts END, error = CASE WHEN ?2 = 'retrying' THEN NULL ELSE error END, result = CASE WHEN ?2 = 'retrying' THEN NULL ELSE result END, updated_at = ?3 WHERE id = ?4 AND state = ?5 AND cancel_requested = 0",
                params![bot_id, next_state, now, task_id, previous_state, i64::from(salvaged)],
            ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            if updated != 1 {
                return Err(PhoenixError::Invalid("task changed while the handoff was being applied".into()));
            }
            if let (Ok(task_key), Some(from), Some(to)) = (
                TaskId::from_str(&task_id),
                TaskState::parse(&previous_state),
                TaskState::parse(&next_state),
            ) {
                append_task_event_in_conn(
                    &tx,
                    task_key,
                    if salvaged { "task.salvaged" } else { "task.handed_off" },
                    Some(from),
                    Some(to),
                    None,
                    serde_json::json!({"from_bot":from_bot,"to_bot":bot_id,"actor":actor,"reason":reason,"attempts":attempts,"salvaged":salvaged,"new_max_attempts":if salvaged { max_attempts + 1 } else { max_attempts }}),
                    &now,
                )?;
            }
            tx.execute("UPDATE task_swarm_assignments SET assigned_at = ?1 WHERE task_id = ?2 AND swarm_id = ?3", params![now, task_id, swarm_id])
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
            append_workforce_event_in_conn(
                &tx, "swarm", &swarm_id, if salvaged { "task.salvaged" } else { "task.handed_off" }, Some(&previous_state), Some(&next_state),
                Some(&actor), Some(&reason), &serde_json::json!({
                    "task_id": task_id, "from_bot": from_bot, "to_bot": bot_id,
                    "attempts": attempts, "reason": reason, "salvaged": salvaged,
                }), &now,
            )?;
            tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
            Ok(SwarmTaskHandoffRow { swarm_id, task_id, from_bot, to_bot: bot_id, previous_state, state: next_state, attempts, reason, handed_off_at: now })
        })).await.map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    pub async fn list_bot_profile_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<BotProfileRevisionRow>> {
        let bot_id = bot_id.to_string();
        let limit = limit.clamp(1, 100) as i64;
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!("SELECT {PROFILE_REVISION_COLUMNS} FROM bot_profile_revisions WHERE bot_id = ?1 ORDER BY revision DESC LIMIT ?2"))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![bot_id, limit], profile_revision_from_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    pub async fn list_bot_profile_proposals(
        &self,
        bot_id: &str,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BotProfileProposalRow>> {
        if let Some(state) = state {
            if !matches!(state, "pending" | "approved" | "rejected" | "superseded") {
                return Err(PhoenixError::Invalid(
                    "unknown bot profile proposal state".into(),
                ));
            }
        }
        let bot_id = bot_id.to_string();
        let state = state.map(str::to_string);
        let limit = limit.clamp(1, 100) as i64;
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection.prepare(&format!(
                    "SELECT {PROFILE_PROPOSAL_COLUMNS} FROM bot_profile_proposals WHERE bot_id = ?1 AND (?2 IS NULL OR state = ?2) ORDER BY created_at DESC, id DESC LIMIT ?3"
                )).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![bot_id, state, limit], profile_proposal_from_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    pub async fn create_bot_profile_proposal(
        &self,
        bot_id: &str,
        base_version: i64,
        proposed_soul: Option<&str>,
        rationale: &str,
        evidence: Option<&str>,
        proposer: &str,
    ) -> Result<BotProfileProposalRow> {
        validate_optional_text(proposed_soul, "proposed_soul", MAX_SOUL_BYTES)?;
        validate_optional_text(Some(rationale), "rationale", MAX_PROFILE_NOTE_BYTES)?;
        validate_optional_text(evidence, "evidence", MAX_PROFILE_EVIDENCE_BYTES)?;
        validate_optional_text(Some(proposer), "proposer", 128)?;
        if rationale.trim().is_empty() || proposer.trim().is_empty() || base_version < 1 {
            return Err(PhoenixError::Invalid(
                "profile proposal requires a rationale, proposer, and positive base version".into(),
            ));
        }
        let bot_id = bot_id.to_string();
        let proposed_soul = proposed_soul.map(str::to_string);
        let rationale = rationale.trim().to_string();
        let evidence = evidence.map(str::to_string);
        let proposer = proposer.trim().to_string();
        let proposal_id = EventId::new().to_string();
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let bot_version: Option<i64> = tx
                    .query_row(
                        "SELECT version FROM bots WHERE id = ?1",
                        params![bot_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let bot_version = bot_version.ok_or_else(|| PhoenixError::NotFound {
                    entity: "bot",
                    id: bot_id.clone(),
                })?;
                if bot_version != base_version {
                    return Err(PhoenixError::PermissionDenied(
                        "bot profile changed before this proposal was submitted".into(),
                    ));
                }
                let pending_count: i64 = tx
                    .query_row(
                        "SELECT COUNT(*) FROM bot_profile_proposals WHERE bot_id = ?1 AND state = 'pending'",
                        params![bot_id],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if pending_count >= 32 {
                    return Err(PhoenixError::Invalid(
                        "bot already has the maximum number of pending profile proposals".into(),
                    ));
                }
                tx.execute(
                    "INSERT INTO bot_profile_proposals(id, bot_id, base_version, proposed_soul, rationale, evidence, proposer, state, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', ?8)",
                    params![proposal_id, bot_id, base_version, proposed_soul, rationale, evidence, proposer, now],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                append_workforce_event_in_conn(
                    &tx,
                    "bot",
                    &bot_id,
                    "bot.profile.proposed",
                    None,
                    None,
                    Some(&proposer),
                    Some("A reusable bot prompt change awaits operator review"),
                    &serde_json::json!({"proposal_id":proposal_id,"base_version":base_version}),
                    &now,
                )?;
                let row = tx
                    .query_row(
                        &format!("SELECT {PROFILE_PROPOSAL_COLUMNS} FROM bot_profile_proposals WHERE id = ?1"),
                        params![proposal_id],
                        profile_proposal_from_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Review a prompt-only proposal. If the profile version has moved since submission, mark
    /// the proposal superseded instead of overwriting the newer profile.
    pub async fn review_bot_profile_proposal(
        &self,
        bot_id: &str,
        proposal_id: &str,
        approve: bool,
        reviewer: &str,
        review_note: Option<&str>,
    ) -> Result<BotProfileProposalRow> {
        validate_optional_text(Some(reviewer), "reviewer", 128)?;
        validate_optional_text(review_note, "review_note", MAX_PROFILE_NOTE_BYTES)?;
        if reviewer.trim().is_empty() {
            return Err(PhoenixError::Invalid("reviewer must be non-empty".into()));
        }
        let proposal_id = proposal_id.to_string();
        let bot_id = bot_id.to_string();
        let reviewer = reviewer.trim().to_string();
        let review_note = review_note.map(str::to_string);
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let proposal = tx
                    .query_row(
                        &format!("SELECT {PROFILE_PROPOSAL_COLUMNS} FROM bot_profile_proposals WHERE id = ?1"),
                        params![proposal_id],
                        profile_proposal_from_row,
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "bot profile proposal",
                        id: proposal_id.clone(),
                    })?;
                if proposal.bot_id != bot_id {
                    return Err(PhoenixError::NotFound {
                        entity: "bot profile proposal",
                        id: proposal_id.clone(),
                    });
                }
                if proposal.state != "pending" {
                    tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    return Ok(proposal);
                }
                let current_version: i64 = tx
                    .query_row(
                        "SELECT version FROM bots WHERE id = ?1",
                        params![proposal.bot_id],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let next_state = if current_version != proposal.base_version {
                    "superseded"
                } else if approve {
                    "approved"
                } else {
                    "rejected"
                };
                if next_state == "approved" {
                    tx.execute(
                        "UPDATE bots SET soul = ?1, version = version + 1, updated_at = ?2 WHERE id = ?3 AND version = ?4",
                        params![proposal.proposed_soul, now, proposal.bot_id, proposal.base_version],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let revision = append_profile_revision_in_conn(
                        &tx,
                        &proposal.bot_id,
                        proposal.proposed_soul.as_deref(),
                        "approved_proposal",
                        &reviewer,
                        Some(&format!("proposal {}: {}", proposal.id, proposal.rationale)),
                        &now,
                    )?;
                    append_workforce_event_in_conn(
                        &tx,
                        "bot",
                        &proposal.bot_id,
                        "bot.profile.approved",
                        None,
                        None,
                        Some(&reviewer),
                        review_note.as_deref(),
                        &serde_json::json!({"proposal_id":proposal.id,"revision":revision}),
                        &now,
                    )?;
                } else {
                    append_workforce_event_in_conn(
                        &tx,
                        "bot",
                        &proposal.bot_id,
                        if next_state == "rejected" { "bot.profile.rejected" } else { "bot.profile.superseded" },
                        None,
                        None,
                        Some(&reviewer),
                        review_note.as_deref(),
                        &serde_json::json!({"proposal_id":proposal.id,"base_version":proposal.base_version,"current_version":current_version}),
                        &now,
                    )?;
                }
                tx.execute(
                    "UPDATE bot_profile_proposals SET state = ?1, reviewer = ?2, review_note = ?3, reviewed_at = ?4 WHERE id = ?5 AND state = 'pending'",
                    params![next_state, reviewer, review_note, now, proposal.id],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let row = tx
                    .query_row(
                        &format!("SELECT {PROFILE_PROPOSAL_COLUMNS} FROM bot_profile_proposals WHERE id = ?1"),
                        params![proposal.id],
                        profile_proposal_from_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    pub async fn rollback_bot_profile(
        &self,
        bot_id: &str,
        target_revision: i64,
        actor: &str,
        reason: &str,
    ) -> Result<(BotRow, BotProfileRevisionRow)> {
        validate_optional_text(Some(actor), "actor", 128)?;
        validate_optional_text(Some(reason), "reason", MAX_PROFILE_NOTE_BYTES)?;
        if actor.trim().is_empty() || reason.trim().is_empty() || target_revision < 1 {
            return Err(PhoenixError::Invalid(
                "profile rollback requires a positive revision, actor, and reason".into(),
            ));
        }
        let bot_id = bot_id.to_string();
        let actor = actor.trim().to_string();
        let reason = reason.trim().to_string();
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let target = tx
                    .query_row(
                        &format!("SELECT {PROFILE_REVISION_COLUMNS} FROM bot_profile_revisions WHERE bot_id = ?1 AND revision = ?2"),
                        params![bot_id, target_revision],
                        profile_revision_from_row,
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "bot profile revision",
                        id: format!("{bot_id}:{target_revision}"),
                    })?;
                tx.execute(
                    "UPDATE bots SET soul = ?1, version = version + 1, updated_at = ?2 WHERE id = ?3",
                    params![target.soul, now, bot_id],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let revision = append_profile_revision_in_conn(
                    &tx,
                    &bot_id,
                    target.soul.as_deref(),
                    "rollback",
                    &actor,
                    Some(&format!("restored revision {}: {reason}", target.revision)),
                    &now,
                )?;
                append_workforce_event_in_conn(
                    &tx,
                    "bot",
                    &bot_id,
                    "bot.profile.rollback",
                    None,
                    None,
                    Some(&actor),
                    Some(&reason),
                    &serde_json::json!({"restored_revision":target.revision,"new_revision":revision}),
                    &now,
                )?;
                let bot = tx
                    .query_row(&format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"), params![bot_id], bot_from_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let snapshot = tx
                    .query_row(
                        &format!("SELECT {PROFILE_REVISION_COLUMNS} FROM bot_profile_revisions WHERE bot_id = ?1 AND revision = ?2"),
                        params![bot_id, revision],
                        profile_revision_from_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok((bot, snapshot))
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_bot(
        &self,
        name: &str,
        display_name: Option<&str>,
        role: &str,
        soul: Option<&str>,
        model: Option<&str>,
        department: Option<&str>,
        capabilities: &[String],
        toolsets: &[String],
        skills: &[String],
        budget: Option<Budget>,
        max_concurrency: u32,
        metadata: Option<&Value>,
        actor: &str,
    ) -> Result<BotRow> {
        let name = normalize_bot_name(name)?;
        let role = validate_role(role)?;
        let department = validate_department(department.unwrap_or("engineering"))?;
        validate_optional_text(display_name, "display_name", 128)?;
        validate_optional_text(soul, "soul", MAX_SOUL_BYTES)?;
        validate_optional_text(model, "model", 256)?;
        if !(1..=8).contains(&max_concurrency) {
            return Err(PhoenixError::Invalid(
                "bot max_concurrency must be 1..8".into(),
            ));
        }
        let display_name = display_name.map(str::to_string);
        let soul = soul.map(str::to_string);
        let model = model.map(str::to_string);
        let capabilities = declared_json(capabilities, "capabilities")?;
        let toolsets = declared_json(toolsets, "toolsets")?;
        let skills = declared_json(skills, "skills")?;
        let budget = budget
            .filter(|budget| !budget.is_unlimited())
            .map(|budget| serde_json::to_string(&budget).unwrap_or_default());
        validate_json_size(budget.as_deref(), "budget", MAX_BUDGET_JSON_BYTES)?;
        let metadata = metadata.map(|value| serde_json::to_string(value).unwrap_or_default());
        validate_json_size(metadata.as_deref(), "metadata", MAX_METADATA_JSON_BYTES)?;
        let id = AgentId::new().to_string();
        let now = Utc::now().to_rfc3339();
        let actor = actor.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let existing: Option<String> = tx
                    .query_row(
                        "SELECT id FROM bots WHERE name = ?1",
                        params![name],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if existing.is_some() {
                    return Err(PhoenixError::Invalid(format!(
                        "bot name `{name}` already exists"
                    )));
                }
                tx.execute(
                    &format!("INSERT INTO bots({BOT_COLUMNS}) VALUES (?1, ?2, ?3, ?4, 'active', ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, NULL, NULL, NULL, NULL, NULL, 1, ?13, ?14, NULL, NULL)"),
                    params![
                        id, name, display_name, role, model, soul, department,
                        capabilities, toolsets, skills, budget, max_concurrency as i64,
                        metadata, now,
                    ],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_profile_revision_in_conn(
                    &tx,
                    &id,
                    soul.as_deref(),
                    "created",
                    &actor,
                    Some("Initial bot prompt snapshot"),
                    &now,
                )?;
                append_workforce_event_in_conn(
                    &tx,
                    "bot",
                    &id,
                    "bot.created",
                    None,
                    Some("active"),
                    Some(&actor),
                    None,
                    &serde_json::json!({"name": name, "role": role, "department": department}),
                    &now,
                )?;
                let row = tx
                    .query_row(
                        &format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"),
                        params![id],
                        bot_from_row,
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn get_bot(&self, id: &str) -> Result<Option<BotRow>> {
        let id = id.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        &format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"),
                        params![id],
                        bot_from_row,
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Persist a fully-formed bot profile row. Repository port: validation happened
    /// upstream when the row was built. Rejects a duplicate bot name.
    pub async fn insert_bot(&self, bot: &BotRow) -> Result<()> {
        let bot = bot.clone();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let existing: Option<String> = connection
                    .query_row(
                        "SELECT id FROM bots WHERE name = ?1",
                        params![bot.name],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if existing.is_some() {
                    return Err(PhoenixError::Invalid(format!(
                        "bot name `{}` already exists",
                        bot.name
                    )));
                }
                connection
                    .execute(
                        &format!(
                            "INSERT INTO bots({BOT_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)"
                        ),
                        params![
                            bot.id,
                            bot.name,
                            bot.display_name,
                            bot.role,
                            bot.state,
                            bot.model,
                            bot.soul,
                            bot.department,
                            bot.capabilities,
                            bot.toolsets,
                            bot.skills,
                            bot.budget,
                            bot.max_concurrency,
                            bot.paused_reason,
                            bot.paused_at,
                            bot.last_heartbeat_at,
                            bot.heartbeat_task_id,
                            bot.heartbeat_details,
                            bot.version,
                            bot.metadata,
                            bot.created_at,
                            bot.updated_at,
                            bot.archived_at,
                        ],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn get_bot_by_name(&self, name: &str) -> Result<Option<BotRow>> {
        let name = normalize_bot_name(name)?;
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        &format!("SELECT {BOT_COLUMNS} FROM bots WHERE name = ?1"),
                        params![name],
                        bot_from_row,
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn list_bots(
        &self,
        state: Option<&str>,
        department: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BotRow>> {
        if let Some(state) = state {
            if BotState::parse(state).is_none() {
                return Err(PhoenixError::Invalid(format!(
                    "unknown bot state `{state}`"
                )));
            }
        }
        let state = state.map(str::to_string);
        let department = department.map(str::to_string);
        let limit = max_limit(limit);
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut stmt = connection
                    .prepare(&format!(
                        "SELECT {BOT_COLUMNS} FROM bots WHERE (?1 IS NULL OR state = ?1) AND (?2 IS NULL OR department = ?2) ORDER BY name ASC LIMIT ?3"
                    ))
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt
                    .query_map(params![state, department, limit], bot_from_row)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(rows)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn patch_bot(&self, id: &str, patch: BotPatch, actor: &str) -> Result<BotRow> {
        let id = id.to_string();
        let now = Utc::now().to_rfc3339();
        let actor = actor.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let current = tx
                    .query_row(
                        &format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"),
                        params![id],
                        bot_from_row,
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "bot",
                        id: id.clone(),
                    })?;
                let mut changed: Vec<&str> = Vec::new();
                let mut next_display = current.display_name.clone();
                let mut next_role = current.role.clone();
                let mut next_soul = current.soul.clone();
                let mut next_model = current.model.clone();
                let mut next_department = current.department.clone();
                let mut next_capabilities = current.capabilities.clone();
                let mut next_toolsets = current.toolsets.clone();
                let mut next_skills = current.skills.clone();
                let mut next_budget = current.budget.clone();
                let mut next_concurrency = current.max_concurrency;
                let mut next_metadata = current.metadata.clone();

                if let Some(value) = patch.display_name {
                    next_display = if value.trim().is_empty() {
                        validate_optional_text(Some(&value), "display_name", 128)?;
                        None
                    } else {
                        validate_optional_text(Some(&value), "display_name", 128)?;
                        Some(value)
                    };
                    changed.push("display_name");
                }
                if let Some(value) = patch.role {
                    next_role = validate_role(&value)?;
                    changed.push("role");
                }
                if let Some(value) = patch.soul {
                    if value.trim().is_empty() {
                        next_soul = None;
                    } else {
                        validate_optional_text(Some(&value), "soul", MAX_SOUL_BYTES)?;
                        next_soul = Some(value);
                    }
                    changed.push("soul");
                }
                if let Some(value) = patch.model {
                    if value.trim().is_empty() {
                        next_model = None;
                    } else {
                        validate_optional_text(Some(&value), "model", 256)?;
                        next_model = Some(value);
                    }
                    changed.push("model");
                }
                if let Some(value) = patch.department {
                    next_department = validate_department(&value)?;
                    changed.push("department");
                }
                if let Some(value) = patch.capabilities {
                    next_capabilities = declared_json(&value, "capabilities")?;
                    changed.push("capabilities");
                }
                if let Some(value) = patch.toolsets {
                    next_toolsets = declared_json(&value, "toolsets")?;
                    changed.push("toolsets");
                }
                if let Some(value) = patch.skills {
                    next_skills = declared_json(&value, "skills")?;
                    changed.push("skills");
                }
                if let Some(value) = patch.budget {
                    next_budget = if value.is_unlimited() {
                        None
                    } else {
                        let encoded = serde_json::to_string(&value)
                            .map_err(|e| PhoenixError::Invalid(e.to_string()))?;
                        validate_json_size(Some(&encoded), "budget", MAX_BUDGET_JSON_BYTES)?;
                        Some(encoded)
                    };
                    changed.push("budget");
                }
                if let Some(value) = patch.max_concurrency {
                    if !(1..=8).contains(&value) {
                        return Err(PhoenixError::Invalid(
                            "bot max_concurrency must be 1..8".into(),
                        ));
                    }
                    next_concurrency = value as i64;
                    changed.push("max_concurrency");
                }
                if let Some(value) = patch.metadata {
                    let encoded = serde_json::to_string(&value).unwrap_or_default();
                    validate_json_size(Some(&encoded), "metadata", MAX_METADATA_JSON_BYTES)?;
                    next_metadata = Some(encoded);
                    changed.push("metadata");
                }
                if changed.is_empty() {
                    tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    return Ok(current);
                }
                tx.execute(
                    "UPDATE bots SET display_name = ?1, role = ?2, soul = ?3, model = ?4, department = ?5, capabilities = ?6, toolsets = ?7, skills = ?8, budget = ?9, max_concurrency = ?10, metadata = ?11, version = version + 1, updated_at = ?12 WHERE id = ?13",
                    params![
                        next_display, next_role, next_soul, next_model, next_department,
                        next_capabilities, next_toolsets, next_skills, next_budget,
                        next_concurrency, next_metadata, now, id,
                    ],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if next_soul != current.soul {
                    append_profile_revision_in_conn(
                        &tx,
                        &id,
                        next_soul.as_deref(),
                        "operator_edit",
                        &actor,
                        Some("Operator updated the bot prompt"),
                        &now,
                    )?;
                }
                append_workforce_event_in_conn(
                    &tx,
                    "bot",
                    &id,
                    "bot.updated",
                    None,
                    None,
                    Some(&actor),
                    None,
                    &serde_json::json!({"fields": changed}),
                    &now,
                )?;
                let row = tx
                    .query_row(
                        &format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"),
                        params![id],
                        bot_from_row,
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn transition_bot_state(
        &self,
        id: &str,
        next: BotState,
        actor: &str,
        reason: Option<&str>,
    ) -> Result<BotRow> {
        let id = id.to_string();
        let now = Utc::now().to_rfc3339();
        let actor = actor.to_string();
        let reason = reason.map(str::to_string);
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let current = tx
                    .query_row(
                        &format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"),
                        params![id],
                        bot_from_row,
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "bot",
                        id: id.clone(),
                    })?;
                let from = BotState::parse(&current.state).ok_or_else(|| {
                    PhoenixError::Storage(format!("invalid persisted bot state: {}", current.state))
                })?;
                from.transition_to(next)?;
                tx.execute(
                    "UPDATE bots SET state = ?1, updated_at = ?2, archived_at = CASE WHEN ?1 = 'archived' THEN ?2 ELSE archived_at END WHERE id = ?3",
                    params![next.as_str(), now, id],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_workforce_event_in_conn(
                    &tx,
                    "bot",
                    &id,
                    "bot.state_changed",
                    Some(from.as_str()),
                    Some(next.as_str()),
                    Some(&actor),
                    reason.as_deref(),
                    &serde_json::json!({}),
                    &now,
                )?;
                let row = tx
                    .query_row(
                        &format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"),
                        params![id],
                        bot_from_row,
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Wake a sleeping bot without allowing a concurrent lifecycle change to be overwritten.
    /// The state update and its event are committed in the same SQLite transaction.
    pub async fn wake_bot(&self, id: &str, actor: &str) -> Result<BotRow> {
        let id = id.to_string();
        let actor = actor.to_string();
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let current = tx
                    .query_row(
                        &format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"),
                        params![id],
                        bot_from_row,
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "bot",
                        id: id.clone(),
                    })?;
                let state = BotState::parse(&current.state).ok_or_else(|| {
                    PhoenixError::Storage(format!("invalid persisted bot state: {}", current.state))
                })?;
                if state == BotState::Active {
                    tx.commit()
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    return Ok(current);
                }
                if state != BotState::Sleeping {
                    return Err(PhoenixError::Invalid(format!(
                        "cannot wake bot from state `{}`",
                        state.as_str()
                    )));
                }
                if current.paused_at.is_some() {
                    return Err(PhoenixError::Invalid(
                        "cannot wake a paused bot for task dispatch".into(),
                    ));
                }
                tx.execute(
                    "UPDATE bots SET state = 'active', updated_at = ?1 WHERE id = ?2 AND state = 'sleeping' AND paused_at IS NULL",
                    params![now, id],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                append_workforce_event_in_conn(
                    &tx,
                    "bot",
                    &id,
                    "bot.state_changed",
                    Some(BotState::Sleeping.as_str()),
                    Some(BotState::Active.as_str()),
                    Some(&actor),
                    Some("woken for an accepted task handoff"),
                    &serde_json::json!({}),
                    &now,
                )?;
                let row = tx
                    .query_row(
                        &format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"),
                        params![id],
                        bot_from_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Pause dispatch for one bot without changing its lifecycle state. Idempotent.
    pub async fn pause_bot(&self, id: &str, reason: &str, actor: &str) -> Result<BotRow> {
        let id = id.to_string();
        let now = Utc::now().to_rfc3339();
        let actor = actor.to_string();
        let reason = reason.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let current = tx
                    .query_row(
                        &format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"),
                        params![id],
                        bot_from_row,
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "bot",
                        id: id.clone(),
                    })?;
                let state = BotState::parse(&current.state).ok_or_else(|| {
                    PhoenixError::Storage(format!("invalid persisted bot state: {}", current.state))
                })?;
                if state.is_terminal() {
                    return Err(PhoenixError::Invalid(
                        "an archived bot cannot be paused".into(),
                    ));
                }
                if current.paused_at.is_some() {
                    tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    return Ok(current);
                }
                tx.execute(
                    "UPDATE bots SET paused_reason = ?1, paused_at = ?2, updated_at = ?2 WHERE id = ?3",
                    params![reason, now, id],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_workforce_event_in_conn(
                    &tx,
                    "bot",
                    &id,
                    "bot.paused",
                    None,
                    None,
                    Some(&actor),
                    Some(&reason),
                    &serde_json::json!({}),
                    &now,
                )?;
                let row = tx
                    .query_row(
                        &format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"),
                        params![id],
                        bot_from_row,
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Resume dispatch for one bot. Idempotent.
    pub async fn resume_bot(&self, id: &str, actor: &str) -> Result<BotRow> {
        let id = id.to_string();
        let now = Utc::now().to_rfc3339();
        let actor = actor.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let current = tx
                    .query_row(
                        &format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"),
                        params![id],
                        bot_from_row,
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "bot",
                        id: id.clone(),
                    })?;
                if current.paused_at.is_none() {
                    tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    return Ok(current);
                }
                tx.execute(
                    "UPDATE bots SET paused_reason = NULL, paused_at = NULL, updated_at = ?1 WHERE id = ?2",
                    params![now, id],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_workforce_event_in_conn(
                    &tx,
                    "bot",
                    &id,
                    "bot.resumed",
                    None,
                    None,
                    Some(&actor),
                    None,
                    &serde_json::json!({}),
                    &now,
                )?;
                let row = tx
                    .query_row(
                        &format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"),
                        params![id],
                        bot_from_row,
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Record an operator heartbeat. Advisory telemetry: it never changes task state.
    pub async fn heartbeat_bot(
        &self,
        id: &str,
        task_id: Option<&str>,
        details: Option<&str>,
    ) -> Result<BotRow> {
        let id = id.to_string();
        let now = Utc::now().to_rfc3339();
        let task_id = task_id.map(str::to_string);
        let details = details.map(str::to_string);
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let current = connection
                    .query_row(
                        &format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"),
                        params![id],
                        bot_from_row,
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "bot",
                        id: id.clone(),
                    })?;
                if current.state == "archived" {
                    return Err(PhoenixError::Invalid(
                        "an archived bot does not accept heartbeats".into(),
                    ));
                }
                connection
                    .execute(
                        "UPDATE bots SET last_heartbeat_at = ?1, heartbeat_task_id = ?2, heartbeat_details = ?3 WHERE id = ?4",
                        params![now, task_id, details, id],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                connection
                    .query_row(
                        &format!("SELECT {BOT_COLUMNS} FROM bots WHERE id = ?1"),
                        params![id],
                        bot_from_row,
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn bot_events(&self, id: &str, limit: usize) -> Result<Vec<WorkforceEventRow>> {
        let id = id.to_string();
        let limit = max_limit(limit);
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut stmt = connection
                    .prepare("SELECT id, entity_kind, entity_id, seq, kind, from_state, to_state, actor, message, payload, created_at FROM workforce_events WHERE entity_kind = 'bot' AND entity_id = ?1 ORDER BY seq DESC LIMIT ?2")
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt
                    .query_map(params![id, limit], event_from_row)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(rows)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn get_kill_switch(&self) -> Result<KillSwitchRow> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let row: Option<(i64, Option<String>, Option<String>)> = connection
                    .query_row(
                        "SELECT active, reason, changed_at FROM kill_switch WHERE id = 'global'",
                        [],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(match row {
                    Some((active, reason, changed_at)) => KillSwitchRow {
                        active: active != 0,
                        reason,
                        changed_at,
                    },
                    None => KillSwitchRow {
                        active: false,
                        reason: None,
                        changed_at: None,
                    },
                })
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn kill_switch_active(&self) -> Result<bool> {
        Ok(self.get_kill_switch().await?.active)
    }

    /// Engage or disengage the fleet-wide dispatch freeze. Durable across restarts.
    pub async fn set_kill_switch(
        &self,
        active: bool,
        reason: Option<&str>,
        actor: &str,
    ) -> Result<KillSwitchRow> {
        let now = Utc::now().to_rfc3339();
        let actor = actor.to_string();
        let reason = if active {
            Some(
                reason
                    .map(str::to_string)
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| {
                        PhoenixError::Invalid("engaging the kill switch requires a reason".into())
                    })?,
            )
        } else {
            None
        };
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.execute(
                    "INSERT INTO kill_switch(id, active, reason, changed_at) VALUES ('global', ?1, ?2, ?3) ON CONFLICT(id) DO UPDATE SET active = ?1, reason = ?2, changed_at = ?3",
                    params![i64::from(active), reason, now],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_workforce_event_in_conn(
                    &tx,
                    "fleet",
                    "global",
                    if active { "kill_switch.engaged" } else { "kill_switch.disengaged" },
                    None,
                    None,
                    Some(&actor),
                    reason.as_deref(),
                    &serde_json::json!({"active": active}),
                    &now,
                )?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(KillSwitchRow {
                    active,
                    reason,
                    changed_at: Some(now),
                })
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Per-bot usage attributed through `runs.agent_id`. Runs are attributed when a task
    /// assigned to this bot executes.
    pub async fn bot_usage_totals(&self, id: &str) -> Result<BotUsageTotals> {
        let id = id.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let row: (i64, i64, i64, i64) = connection
                    .query_row(
                        "SELECT COUNT(*), COALESCE(SUM(tokens_in), 0), COALESCE(SUM(tokens_out), 0), COALESCE(SUM(cost_micros), 0) FROM runs WHERE agent_id = ?1",
                        params![id],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(BotUsageTotals {
                    runs: row.0,
                    input_tokens: row.1,
                    output_tokens: row.2,
                    cost_micros: row.3,
                })
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    // ------------------------------------------------------------------ swarms

    #[allow(clippy::too_many_arguments)]
    pub async fn create_swarm(
        &self,
        goal_id: GoalId,
        name: Option<&str>,
        max_concurrency: u32,
        budget: Option<SwarmBudget>,
        plan_summary: Option<&str>,
        members: &[(String, Option<String>)],
        actor: &str,
    ) -> Result<SwarmRow> {
        self.create_swarm_with_strategy(
            goal_id,
            SwarmStrategy::GoalDag,
            name,
            max_concurrency,
            budget,
            plan_summary,
            members,
            actor,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_swarm_with_strategy(
        &self,
        goal_id: GoalId,
        strategy: SwarmStrategy,
        name: Option<&str>,
        max_concurrency: u32,
        budget: Option<SwarmBudget>,
        plan_summary: Option<&str>,
        members: &[(String, Option<String>)],
        actor: &str,
    ) -> Result<SwarmRow> {
        validate_optional_text(name, "swarm name", 96)?;
        validate_optional_text(plan_summary, "plan summary", 4096)?;
        if !(1..=MAX_SWARM_CONCURRENCY).contains(&max_concurrency) {
            return Err(PhoenixError::Invalid(format!(
                "swarm max_concurrency must be 1..{MAX_SWARM_CONCURRENCY}"
            )));
        }
        if strategy == SwarmStrategy::SequentialWorkflow && max_concurrency != 1 {
            return Err(PhoenixError::Invalid(
                "sequential_workflow swarms require max_concurrency = 1".into(),
            ));
        }
        if members.is_empty() || members.len() > MAX_SWARM_MEMBERS {
            return Err(PhoenixError::Invalid(format!(
                "a swarm needs 1 to {MAX_SWARM_MEMBERS} member bots"
            )));
        }
        let mut seen = std::collections::HashSet::new();
        for (bot_id, _) in members {
            if !seen.insert(bot_id.clone()) {
                return Err(PhoenixError::Invalid(format!(
                    "bot `{bot_id}` is listed twice"
                )));
            }
        }
        let id = SwarmId::new().to_string();
        let now = Utc::now().to_rfc3339();
        let name = name.map(str::to_string);
        let plan_summary = plan_summary.map(str::to_string);
        let actor = actor.to_string();
        let budget = budget.map(|budget| {
            serde_json::to_string(&budget).map_err(|e| PhoenixError::Invalid(e.to_string()))
        });
        let budget = match budget {
            Some(Ok(budget)) => Some(budget),
            Some(Err(error)) => return Err(error),
            None => None,
        };
        validate_json_size(budget.as_deref(), "budget", MAX_BUDGET_JSON_BYTES)?;
        let members = members.to_vec();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let goal_exists: Option<String> = tx
                    .query_row(
                        "SELECT state FROM goals WHERE id = ?1",
                        params![goal_id.to_string()],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if goal_exists.is_none() {
                    return Err(PhoenixError::NotFound {
                        entity: "goal",
                        id: goal_id.to_string(),
                    });
                }
                for (bot_id, role) in &members {
                    if let Some(role) = role {
                        validate_role(role)?;
                    }
                    let bot = bot_dispatchable_in_conn(&tx, bot_id)?.ok_or_else(|| {
                        PhoenixError::NotFound {
                            entity: "bot",
                            id: bot_id.clone(),
                        }
                    })?;
                    if bot.state == "archived" {
                        return Err(PhoenixError::Invalid(format!(
                            "bot `{}` is archived and cannot join a swarm",
                            bot.name
                        )));
                    }
                }
                tx.execute(
                    "INSERT INTO swarms(id, goal_id, name, state, strategy, max_concurrency, budget, plan_summary, created_at) VALUES (?1, ?2, ?3, 'planning', ?4, ?5, ?6, ?7, ?8)",
                    params![id, goal_id.to_string(), name, strategy.as_str(), max_concurrency as i64, budget, plan_summary, now],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                for (bot_id, role) in &members {
                    tx.execute(
                        "INSERT INTO swarm_members(swarm_id, bot_id, role, state, joined_at) VALUES (?1, ?2, ?3, 'active', ?4)",
                        params![id, bot_id, role, now],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                }
                append_workforce_event_in_conn(
                    &tx,
                    "swarm",
                    &id,
                    "swarm.created",
                    None,
                    Some("planning"),
                    Some(&actor),
                    None,
                    &serde_json::json!({
                        "goal_id": goal_id.to_string(),
                        "members": members.iter().map(|(bot_id, role)| serde_json::json!({"bot_id": bot_id, "role": role})).collect::<Vec<_>>(),
                    }),
                    &now,
                )?;
                let row = tx
                    .query_row(
                        &format!("SELECT {SWARM_COLUMNS} FROM swarms WHERE id = ?1"),
                        params![id],
                        swarm_from_row,
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn get_swarm(&self, id: &str) -> Result<Option<SwarmRow>> {
        let id = id.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        &format!("SELECT {SWARM_COLUMNS} FROM swarms WHERE id = ?1"),
                        params![id],
                        swarm_from_row,
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Persist a fully-formed swarm row. Repository port: validation happened upstream
    /// when the row was built.
    pub async fn insert_swarm(&self, swarm: &SwarmRow) -> Result<()> {
        let swarm = swarm.clone();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        &format!(
                            "INSERT INTO swarms({SWARM_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)"
                        ),
                        params![
                            swarm.id,
                            swarm.goal_id,
                            swarm.name,
                            swarm.state,
                            swarm.strategy,
                            swarm.max_concurrency,
                            swarm.budget,
                            swarm.plan_summary,
                            swarm.result,
                            swarm.error,
                            swarm.terminal_reason,
                            swarm.created_at,
                            swarm.updated_at,
                            swarm.started_at,
                            swarm.ended_at,
                        ],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Resolve the exact swarm assignment for a task and return its persisted consumption.
    /// This avoids attributing usage through bot membership, which is ambiguous when a bot
    /// participates in more than one swarm.
    pub async fn task_swarm_budget(&self, task_id: TaskId) -> Result<Option<SwarmBudgetState>> {
        let task_id = task_id.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let assignment: Option<(String, Option<String>, Option<String>)> = connection
                    .query_row(
                        "SELECT s.id, s.budget, s.started_at FROM task_swarm_assignments a JOIN swarms s ON s.id = a.swarm_id WHERE a.task_id = ?1",
                        params![task_id],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let Some((swarm_id, budget_json, started_at)) = assignment else {
                    return Ok(None);
                };
                let budget = swarm_budget_from_json(budget_json.as_deref())?.run;
                let (input_tokens, output_tokens, cost_micros, steps): (i64, i64, i64, i64) = connection
                    .query_row(
                        "SELECT COALESCE(SUM(r.tokens_in), 0), COALESCE(SUM(r.tokens_out), 0), COALESCE(SUM(r.cost_micros), 0), COALESCE(SUM(r.steps), 0) FROM task_swarm_assignments a JOIN task_runs tr ON tr.task_id = a.task_id JOIN runs r ON r.id = tr.run_id WHERE a.swarm_id = ?1",
                        params![swarm_id],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let tool_calls: i64 = connection
                    .query_row(
                        "WITH RECURSIVE run_tree(root_id, run_id) AS (SELECT tr.run_id, tr.run_id FROM task_swarm_assignments a JOIN task_runs tr ON tr.task_id = a.task_id WHERE a.swarm_id = ?1 UNION ALL SELECT run_tree.root_id, child.id FROM runs child JOIN run_tree ON child.parent_run_id = run_tree.run_id) SELECT COUNT(*) FROM run_tree JOIN messages m ON m.run_id = run_tree.run_id WHERE m.role = 'tool' AND m.tool_call_id IS NOT NULL",
                        params![swarm_id],
                        |row| row.get(0),
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let elapsed_ms = started_at
                    .as_deref()
                    .and_then(|raw| chrono::DateTime::parse_from_rfc3339(raw).ok())
                    .map(|started| Utc::now().signed_duration_since(started.with_timezone(&Utc)).num_milliseconds().max(0) as u64)
                    .unwrap_or(0);
                Ok(Some(SwarmBudgetState {
                    swarm_id,
                    budget,
                    snapshot: phoenix_core::BudgetSnapshot {
                        input_tokens: input_tokens.max(0) as u64,
                        output_tokens: output_tokens.max(0) as u64,
                        cost_micros: cost_micros.max(0) as u64,
                        steps: steps.max(0) as u64,
                        tool_calls: tool_calls.max(0) as u64,
                        elapsed_ms,
                    },
                }))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn list_swarms(
        &self,
        goal_id: Option<GoalId>,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SwarmRow>> {
        if let Some(state) = state {
            if SwarmState::parse(state).is_none() {
                return Err(PhoenixError::Invalid(format!(
                    "unknown swarm state `{state}`"
                )));
            }
        }
        let goal_id = goal_id.map(|goal| goal.to_string());
        let state = state.map(str::to_string);
        let limit = max_limit(limit);
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut stmt = connection
                    .prepare(&format!(
                        "SELECT {SWARM_COLUMNS} FROM swarms WHERE (?1 IS NULL OR goal_id = ?1) AND (?2 IS NULL OR state = ?2) ORDER BY created_at DESC LIMIT ?3"
                    ))
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt
                    .query_map(params![goal_id, state, limit], swarm_from_row)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(rows)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn list_swarm_plan_revisions(
        &self,
        swarm_id: &str,
        limit: usize,
    ) -> Result<Vec<SwarmPlanRevisionRow>> {
        let swarm_id = swarm_id.to_owned();
        let limit = max_limit(limit);
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || pool.with_conn(|connection| {
            let exists: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM swarms WHERE id = ?1)", params![swarm_id], |row| row.get(0)).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            if !exists { return Err(PhoenixError::NotFound { entity: "swarm", id: swarm_id }); }
            let mut stmt = connection.prepare("SELECT id, swarm_id, version, base_version, state, plan_json, rationale, proposer, reviewer, review_note, created_at, reviewed_at FROM swarm_plan_revisions WHERE swarm_id = ?1 ORDER BY version DESC LIMIT ?2").map_err(|e| PhoenixError::Storage(e.to_string()))?;
            let rows = stmt.query_map(params![swarm_id, limit], |row| Ok(SwarmPlanRevisionRow { id: row.get(0)?, swarm_id: row.get(1)?, version: row.get(2)?, base_version: row.get(3)?, state: row.get(4)?, plan_json: row.get(5)?, rationale: row.get(6)?, proposer: row.get(7)?, reviewer: row.get(8)?, review_note: row.get(9)?, created_at: row.get(10)?, reviewed_at: row.get(11)? })).map_err(|e| PhoenixError::Storage(e.to_string()))?.collect::<std::result::Result<Vec<_>, _>>().map_err(|e| PhoenixError::Storage(e.to_string()))?;
            Ok(rows)
        })).await.map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn propose_swarm_plan(
        &self,
        swarm_id: &str,
        base_version: i64,
        plan_json: &str,
        rationale: &str,
        proposer: &str,
    ) -> Result<SwarmPlanRevisionRow> {
        if base_version < 0
            || plan_json.len() > 128 * 1024
            || rationale.trim().is_empty()
            || rationale.len() > 8 * 1024
            || proposer.trim().is_empty()
        {
            return Err(PhoenixError::Invalid(
                "invalid swarm plan proposal or its bounds".into(),
            ));
        }
        serde_json::from_str::<serde_json::Value>(plan_json)
            .map_err(|e| PhoenixError::Invalid(format!("plan_json must be valid JSON: {e}")))?;
        let swarm_id = swarm_id.to_owned();
        let plan_json = plan_json.to_owned();
        let rationale = rationale.to_owned();
        let proposer = proposer.to_owned();
        let id = uuid::Uuid::now_v7().to_string();
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || pool.with_conn(|connection| {
            let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            let state: Option<String> = tx.query_row("SELECT state FROM swarms WHERE id = ?1", params![swarm_id], |row| row.get(0)).optional().map_err(|e| PhoenixError::Storage(e.to_string()))?;
            let Some(state) = state else { return Err(PhoenixError::NotFound { entity: "swarm", id: swarm_id }); };
            if state != "planning" { return Err(PhoenixError::Invalid("shared plan proposals are only accepted while a swarm is planning".into())); }
            let current_approved: i64 = tx.query_row("SELECT COALESCE(MAX(version), 0) FROM swarm_plan_revisions WHERE swarm_id = ?1 AND state = 'approved'", params![swarm_id], |row| row.get(0)).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            if base_version != current_approved { return Err(PhoenixError::Invalid(format!("stale plan base version {base_version}; current approved version is {current_approved}"))); }
            let version: i64 = tx.query_row("SELECT COALESCE(MAX(version), 0) + 1 FROM swarm_plan_revisions WHERE swarm_id = ?1", params![swarm_id], |row| row.get(0)).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            tx.execute("INSERT INTO swarm_plan_revisions(id, swarm_id, version, base_version, state, plan_json, rationale, proposer, created_at) VALUES (?1, ?2, ?3, ?4, 'pending', ?5, ?6, ?7, ?8)", params![id, swarm_id, version, base_version, plan_json, rationale, proposer, now]).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            append_workforce_event_in_conn(&tx, "swarm", &swarm_id, "swarm.plan_proposed", None, None, Some(&proposer), None, &serde_json::json!({"revision_id":id,"version":version,"base_version":base_version}), &now)?;
            let row = tx.query_row("SELECT id, swarm_id, version, base_version, state, plan_json, rationale, proposer, reviewer, review_note, created_at, reviewed_at FROM swarm_plan_revisions WHERE id = ?1", params![id], |row| Ok(SwarmPlanRevisionRow { id: row.get(0)?, swarm_id: row.get(1)?, version: row.get(2)?, base_version: row.get(3)?, state: row.get(4)?, plan_json: row.get(5)?, rationale: row.get(6)?, proposer: row.get(7)?, reviewer: row.get(8)?, review_note: row.get(9)?, created_at: row.get(10)?, reviewed_at: row.get(11)? })).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?; Ok(row)
        })).await.map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn review_swarm_plan(
        &self,
        swarm_id: &str,
        revision_id: &str,
        approve: bool,
        reviewer: &str,
        note: Option<&str>,
    ) -> Result<SwarmPlanRevisionRow> {
        if reviewer.trim().is_empty() || note.is_some_and(|note| note.len() > 8 * 1024) {
            return Err(PhoenixError::Invalid(
                "invalid reviewer or review note".into(),
            ));
        }
        let swarm_id = swarm_id.to_owned();
        let revision_id = revision_id.to_owned();
        let reviewer = reviewer.to_owned();
        let note = note.map(str::to_owned);
        let next = if approve { "approved" } else { "rejected" };
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || pool.with_conn(|connection| {
            let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            let revision = tx.query_row("SELECT id, swarm_id, version, base_version, state, plan_json, rationale, proposer, reviewer, review_note, created_at, reviewed_at FROM swarm_plan_revisions WHERE id = ?1 AND swarm_id = ?2", params![revision_id, swarm_id], |row| Ok(SwarmPlanRevisionRow { id: row.get(0)?, swarm_id: row.get(1)?, version: row.get(2)?, base_version: row.get(3)?, state: row.get(4)?, plan_json: row.get(5)?, rationale: row.get(6)?, proposer: row.get(7)?, reviewer: row.get(8)?, review_note: row.get(9)?, created_at: row.get(10)?, reviewed_at: row.get(11)? })).optional().map_err(|e| PhoenixError::Storage(e.to_string()))?.ok_or_else(|| PhoenixError::NotFound { entity: "swarm plan revision", id: revision_id.clone() })?;
            if revision.state != "pending" { return Err(PhoenixError::Invalid("only pending plan revisions can be reviewed".into())); }
            if approve {
                let state: String = tx.query_row("SELECT state FROM swarms WHERE id = ?1", params![swarm_id], |row| row.get(0)).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if state != "planning" { return Err(PhoenixError::Invalid("a plan can only be approved while the swarm is planning".into())); }
                let current: i64 = tx.query_row("SELECT COALESCE(MAX(version), 0) FROM swarm_plan_revisions WHERE swarm_id = ?1 AND state = 'approved'", params![swarm_id], |row| row.get(0)).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if revision.base_version != current { return Err(PhoenixError::Invalid(format!("plan revision is stale; its base is {}, current approved version is {current}", revision.base_version))); }
            }
            tx.execute("UPDATE swarm_plan_revisions SET state = ?1, reviewer = ?2, review_note = ?3, reviewed_at = ?4 WHERE id = ?5 AND state = 'pending'", params![next, reviewer, note, now, revision_id]).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            append_workforce_event_in_conn(&tx, "swarm", &swarm_id, if approve { "swarm.plan_approved" } else { "swarm.plan_rejected" }, None, None, Some(&reviewer), note.as_deref(), &serde_json::json!({"revision_id":revision_id,"version":revision.version}), &now)?;
            let row = tx.query_row("SELECT id, swarm_id, version, base_version, state, plan_json, rationale, proposer, reviewer, review_note, created_at, reviewed_at FROM swarm_plan_revisions WHERE id = ?1", params![revision_id], |row| Ok(SwarmPlanRevisionRow { id: row.get(0)?, swarm_id: row.get(1)?, version: row.get(2)?, base_version: row.get(3)?, state: row.get(4)?, plan_json: row.get(5)?, rationale: row.get(6)?, proposer: row.get(7)?, reviewer: row.get(8)?, review_note: row.get(9)?, created_at: row.get(10)?, reviewed_at: row.get(11)? })).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?; Ok(row)
        })).await.map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Atomically install a swarm plan as the goal task DAG and approve its revision.
    pub async fn approve_swarm_plan_with_tasks(
        &self,
        swarm_id: &str,
        revision_id: &str,
        reviewer: &str,
        note: Option<&str>,
        goal_id: GoalId,
        plan_json: String,
        tasks: Vec<crate::TaskRow>,
        dependencies: Vec<(TaskId, Vec<TaskId>)>,
    ) -> Result<SwarmPlanRevisionRow> {
        if reviewer.trim().is_empty() || note.is_some_and(|note| note.len() > 8 * 1024) {
            return Err(PhoenixError::Invalid(
                "invalid reviewer or review note".into(),
            ));
        }
        let swarm_id = swarm_id.to_owned();
        let revision_id = revision_id.to_owned();
        let reviewer = reviewer.to_owned();
        let note = note.map(str::to_owned);
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || pool.with_conn(|connection| {
            let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            let revision = tx.query_row("SELECT id, swarm_id, version, base_version, state, plan_json, rationale, proposer, reviewer, review_note, created_at, reviewed_at FROM swarm_plan_revisions WHERE id = ?1 AND swarm_id = ?2", params![revision_id, swarm_id], |row| Ok(SwarmPlanRevisionRow { id: row.get(0)?, swarm_id: row.get(1)?, version: row.get(2)?, base_version: row.get(3)?, state: row.get(4)?, plan_json: row.get(5)?, rationale: row.get(6)?, proposer: row.get(7)?, reviewer: row.get(8)?, review_note: row.get(9)?, created_at: row.get(10)?, reviewed_at: row.get(11)? })).optional().map_err(|e| PhoenixError::Storage(e.to_string()))?.ok_or_else(|| PhoenixError::NotFound { entity: "swarm plan revision", id: revision_id.clone() })?;
            if revision.state != "pending" || revision.plan_json.is_empty() { return Err(PhoenixError::Invalid("only pending plan revisions can be approved".into())); }
            let stored_goal: String = tx.query_row("SELECT goal_id FROM swarms WHERE id = ?1 AND state = 'planning'", params![swarm_id], |row| row.get(0)).optional().map_err(|e| PhoenixError::Storage(e.to_string()))?.ok_or_else(|| PhoenixError::Invalid("plan can only be approved while its swarm is planning".into()))?;
            if stored_goal != goal_id.to_string() { return Err(PhoenixError::Invalid("plan goal does not match the swarm goal".into())); }
            let current: i64 = tx.query_row("SELECT COALESCE(MAX(version), 0) FROM swarm_plan_revisions WHERE swarm_id = ?1 AND state = 'approved'", params![swarm_id], |row| row.get(0)).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            if revision.base_version != current { return Err(PhoenixError::Invalid("plan revision is stale".into())); }
            let goal_state: Option<String> = tx.query_row("SELECT state FROM goals WHERE id = ?1", params![goal_id.to_string()], |row| row.get(0)).optional().map_err(|e| PhoenixError::Storage(e.to_string()))?;
            if !matches!(goal_state.as_deref(), Some("draft" | "planning")) { return Err(PhoenixError::Invalid("a task plan can only be applied to a draft or planning goal".into())); }
            if plan_json.len() > 64 * 1024 || tasks.is_empty() || tasks.len() > 64 { return Err(PhoenixError::Invalid("task plan exceeds its size or node limits".into())); }
            let existing: i64 = tx.query_row("SELECT COUNT(*) FROM tasks WHERE goal_id = ?1", params![goal_id.to_string()], |row| row.get(0)).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            if existing != 0 {
                if revision.base_version == 0 { return Err(PhoenixError::Invalid("initial plan approval found pre-existing tasks; refusing to replace them".into())); }
                let old_plan: Option<String> = tx.query_row("SELECT plan FROM goals WHERE id = ?1", params![goal_id.to_string()], |row| row.get(0)).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let old_ids = old_plan.as_deref().and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok()).and_then(|plan| plan.get("task_ids").cloned()).and_then(|ids| serde_json::from_value::<std::collections::HashMap<String, String>>(ids).ok()).ok_or_else(|| PhoenixError::Invalid("existing tasks lack stable plan identities; safe reconciliation is unavailable".into()))?;
                let old_id_set = old_ids.values().cloned().collect::<std::collections::HashSet<_>>();
                let actual_ids = {
                    let mut statement = tx.prepare("SELECT id FROM tasks WHERE goal_id = ?1").map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    let rows = statement.query_map(params![goal_id.to_string()], |row| row.get::<_, String>(0)).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    let ids = rows.collect::<std::result::Result<std::collections::HashSet<_>, _>>().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    ids
                };
                if old_id_set.len() != old_ids.len() || old_id_set != actual_ids { return Err(PhoenixError::Invalid("persisted plan identities do not match existing tasks".into())); }
                let progressed: i64 = tx.query_row("SELECT COUNT(*) FROM tasks t WHERE t.goal_id = ?1 AND (t.state NOT IN ('pending','waiting_dependency') OR t.attempts != 0 OR t.assigned_bot IS NOT NULL OR t.cancel_requested != 0 OR t.started_at IS NOT NULL OR t.ended_at IS NOT NULL OR t.result IS NOT NULL OR t.error IS NOT NULL OR t.tokens_in != 0 OR t.tokens_out != 0 OR t.cost_micros != 0 OR t.lease_expires_at IS NOT NULL OR EXISTS (SELECT 1 FROM task_events e WHERE e.task_id = t.id) OR EXISTS (SELECT 1 FROM task_runs r WHERE r.task_id = t.id) OR EXISTS (SELECT 1 FROM task_comments c WHERE c.task_id = t.id) OR EXISTS (SELECT 1 FROM task_attachments a WHERE a.task_id = t.id) OR EXISTS (SELECT 1 FROM task_swarm_assignments s WHERE s.task_id = t.id))", params![goal_id.to_string()], |row| row.get(0)).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if progressed != 0 { return Err(PhoenixError::Invalid("plan reconciliation is allowed only before tasks have been assigned, started, or recorded".into())); }
                let malformed_edges: i64 = tx.query_row("SELECT COUNT(*) FROM task_deps d JOIN tasks t ON t.id = d.task_id WHERE t.goal_id = ?1 AND NOT EXISTS (SELECT 1 FROM tasks p WHERE p.id = d.depends_on AND p.goal_id = ?1)", params![goal_id.to_string()], |row| row.get(0)).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if malformed_edges != 0 { return Err(PhoenixError::Invalid("existing task graph contains links outside the goal".into())); }
                tx.execute("DELETE FROM tasks WHERE goal_id = ?1", params![goal_id.to_string()]).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            }
            let ids = tasks.iter().map(|task| task.id.clone()).collect::<std::collections::HashSet<_>>();
            if ids.len() != tasks.len() || tasks.iter().any(|task| task.goal_id != goal_id.to_string()) { return Err(PhoenixError::Invalid("task plan contains duplicate IDs or a task for another goal".into())); }
            let declared_ids = serde_json::from_str::<serde_json::Value>(&plan_json).ok().and_then(|plan| plan.get("task_ids").cloned()).and_then(|ids| serde_json::from_value::<std::collections::HashMap<String, String>>(ids).ok()).ok_or_else(|| PhoenixError::Invalid("task plan is missing its stable task identity map".into()))?;
            if declared_ids.values().cloned().collect::<std::collections::HashSet<_>>() != ids || declared_ids.len() != tasks.len() { return Err(PhoenixError::Invalid("task plan identity map does not match its task rows".into())); }
            let id_map = tasks.iter().map(|task| TaskId::from_str(&task.id).map(|id| (id, task.id.clone())).map_err(|_| PhoenixError::Invalid("task plan contains an invalid task ID".into()))).collect::<Result<std::collections::HashMap<_, _>>>()?;
            let graph = dependencies.into_iter().collect::<std::collections::HashMap<_, _>>();
            if graph.len() > 64 || graph.values().map(Vec::len).sum::<usize>() > 512 { return Err(PhoenixError::Invalid("task plan exceeds the dependency limit".into())); }
            for (task, parents) in &graph {
                if !id_map.contains_key(task) || parents.iter().any(|parent| !id_map.contains_key(parent) || parent == task) { return Err(PhoenixError::Invalid("task dependency references a task outside this plan".into())); }
                if parents.iter().collect::<std::collections::HashSet<_>>().len() != parents.len() { return Err(PhoenixError::Invalid("task plan contains duplicate dependencies".into())); }
            }
            fn visit(node: TaskId, graph: &std::collections::HashMap<TaskId, Vec<TaskId>>, visiting: &mut std::collections::HashSet<TaskId>, visited: &mut std::collections::HashSet<TaskId>) -> bool {
                if visited.contains(&node) { return true; }
                if !visiting.insert(node) { return false; }
                if graph.get(&node).is_some_and(|parents| parents.iter().any(|parent| !visit(*parent, graph, visiting, visited))) { return false; }
                visiting.remove(&node); visited.insert(node); true
            }
            let mut visiting = std::collections::HashSet::new(); let mut visited = std::collections::HashSet::new();
            if graph.keys().copied().any(|node| !visit(node, &graph, &mut visiting, &mut visited)) { return Err(PhoenixError::Invalid("task dependency graph contains a cycle".into())); }
            for task in &tasks {
                tx.execute("INSERT INTO tasks (id, goal_id, parent_id, title, description, role, state, priority, acceptance, max_attempts, model, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7, ?8, ?9, ?10, ?11)", params![task.id, task.goal_id, task.parent_id, task.title, task.description, task.role, task.priority, task.acceptance, task.max_attempts, task.model, task.created_at]).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            }
            for (task, parents) in &graph { for parent in parents { tx.execute("INSERT INTO task_deps (task_id, depends_on) VALUES (?1, ?2)", params![id_map[task], id_map[parent]]).map_err(|e| PhoenixError::Storage(e.to_string()))?; } }
            tx.execute("UPDATE tasks SET state = CASE WHEN EXISTS (SELECT 1 FROM task_deps d JOIN tasks dependency ON dependency.id = d.depends_on WHERE d.task_id = tasks.id AND dependency.state NOT IN ('completed', 'skipped')) THEN 'waiting_dependency' ELSE 'pending' END WHERE goal_id = ?1", params![goal_id.to_string()]).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            tx.execute("UPDATE goals SET plan = ?1, updated_at = datetime('now') WHERE id = ?2", params![plan_json, goal_id.to_string()]).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            let now = Utc::now().to_rfc3339();
            tx.execute("UPDATE swarm_plan_revisions SET state = 'approved', reviewer = ?1, review_note = ?2, reviewed_at = ?3 WHERE id = ?4 AND state = 'pending'", params![reviewer, note, now, revision_id]).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            append_workforce_event_in_conn(&tx, "swarm", &swarm_id, "swarm.plan_approved", None, None, Some(&reviewer), note.as_deref(), &serde_json::json!({"revision_id":revision_id,"version":revision.version}), &now)?;
            let approved = tx.query_row("SELECT id, swarm_id, version, base_version, state, plan_json, rationale, proposer, reviewer, review_note, created_at, reviewed_at FROM swarm_plan_revisions WHERE id = ?1", params![revision_id], |row| Ok(SwarmPlanRevisionRow { id: row.get(0)?, swarm_id: row.get(1)?, version: row.get(2)?, base_version: row.get(3)?, state: row.get(4)?, plan_json: row.get(5)?, rationale: row.get(6)?, proposer: row.get(7)?, reviewer: row.get(8)?, review_note: row.get(9)?, created_at: row.get(10)?, reviewed_at: row.get(11)? })).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
            Ok(approved)
        })).await.map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn list_swarm_members(&self, swarm_id: &str) -> Result<Vec<SwarmMemberRow>> {
        let swarm_id = swarm_id.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut stmt = connection
                    .prepare("SELECT swarm_id, bot_id, role, state, joined_at FROM swarm_members WHERE swarm_id = ?1 ORDER BY joined_at ASC, bot_id ASC")
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt
                    .query_map(params![swarm_id], |row| {
                        Ok(SwarmMemberRow {
                            swarm_id: row.get(0)?,
                            bot_id: row.get(1)?,
                            role: row.get(2)?,
                            state: row.get(3)?,
                            joined_at: row.get(4)?,
                        })
                    })
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(rows)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn add_swarm_member(
        &self,
        swarm_id: &str,
        bot_id: &str,
        role: Option<&str>,
        actor: &str,
    ) -> Result<SwarmMemberRow> {
        let swarm_id = swarm_id.to_string();
        let bot_id = bot_id.to_string();
        let role = role.map(str::to_string);
        let actor = actor.to_string();
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let swarm = tx
                    .query_row(
                        &format!("SELECT {SWARM_COLUMNS} FROM swarms WHERE id = ?1"),
                        params![swarm_id],
                        swarm_from_row,
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "swarm",
                        id: swarm_id.clone(),
                    })?;
                if swarm.state != "planning" {
                    return Err(PhoenixError::Invalid(
                        "members can only be added while a swarm is planning".into(),
                    ));
                }
                let member_count: i64 = tx
                    .query_row(
                        "SELECT COUNT(*) FROM swarm_members WHERE swarm_id = ?1",
                        params![swarm_id],
                        |row| row.get(0),
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if member_count >= MAX_SWARM_MEMBERS as i64 {
                    return Err(PhoenixError::Invalid(format!(
                        "swarm member limit reached ({MAX_SWARM_MEMBERS})"
                    )));
                }
                let bot = bot_dispatchable_in_conn(&tx, &bot_id)?.ok_or_else(|| {
                    PhoenixError::NotFound {
                        entity: "bot",
                        id: bot_id.clone(),
                    }
                })?;
                if bot.state == "archived" {
                    return Err(PhoenixError::Invalid(format!(
                        "bot `{}` is archived and cannot join a swarm",
                        bot.name
                    )));
                }
                if let Some(role) = role.as_deref() {
                    validate_role(role)?;
                }
                tx.execute(
                    "INSERT INTO swarm_members(swarm_id, bot_id, role, state, joined_at) VALUES (?1, ?2, ?3, 'active', ?4)",
                    params![swarm_id, bot_id, role, now],
                )
                .map_err(|e| {
                    if e.to_string().contains("UNIQUE constraint failed") {
                        PhoenixError::Invalid(format!(
                            "bot `{bot_id}` is already a member of this swarm"
                        ))
                    } else {
                        PhoenixError::Storage(e.to_string())
                    }
                })?;
                append_workforce_event_in_conn(
                    &tx,
                    "swarm",
                    &swarm_id,
                    "swarm.member_added",
                    None,
                    None,
                    Some(&actor),
                    None,
                    &serde_json::json!({"bot_id": bot_id, "role": role}),
                    &now,
                )?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(SwarmMemberRow {
                    swarm_id,
                    bot_id,
                    role,
                    state: "active".into(),
                    joined_at: now,
                })
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn remove_swarm_member(&self, swarm_id: &str, bot_id: &str) -> Result<()> {
        let swarm_id = swarm_id.to_string();
        let bot_id = bot_id.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let swarm = tx
                    .query_row(
                        &format!("SELECT {SWARM_COLUMNS} FROM swarms WHERE id = ?1"),
                        params![swarm_id],
                        swarm_from_row,
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "swarm",
                        id: swarm_id.clone(),
                    })?;
                if swarm.state != "planning" {
                    return Err(PhoenixError::Invalid(
                        "members can only be removed while a swarm is planning".into(),
                    ));
                }
                let removed = tx
                    .execute(
                        "DELETE FROM swarm_members WHERE swarm_id = ?1 AND bot_id = ?2",
                        params![swarm_id, bot_id],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if removed == 0 {
                    return Err(PhoenixError::NotFound {
                        entity: "swarm member",
                        id: bot_id,
                    });
                }
                tx.commit()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Start a planning swarm: validate the goal, assign every unassigned eligible task to a
    /// dispatchable member (role match first, then the least-loaded member) and move the swarm
    /// to `running`.
    pub async fn start_swarm(&self, swarm_id: &str, actor: &str) -> Result<(SwarmRow, usize)> {
        let swarm_id = swarm_id.to_string();
        let actor = actor.to_string();
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let swarm = tx
                    .query_row(
                        &format!("SELECT {SWARM_COLUMNS} FROM swarms WHERE id = ?1"),
                        params![swarm_id],
                        swarm_from_row,
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "swarm",
                        id: swarm_id.clone(),
                    })?;
                let from = SwarmState::parse(&swarm.state).ok_or_else(|| {
                    PhoenixError::Storage(format!(
                        "invalid persisted swarm state: {}",
                        swarm.state
                    ))
                })?;
                from.transition_to(SwarmState::Running)?;
                let goal_state: Option<String> = tx
                    .query_row(
                        "SELECT state FROM goals WHERE id = ?1",
                        params![swarm.goal_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                match goal_state.as_deref() {
                    Some("active") => {}
                    Some(other) => {
                        return Err(PhoenixError::Invalid(format!(
                            "goal is {other}; only an active goal can start a swarm"
                        )))
                    }
                    None => {
                        return Err(PhoenixError::NotFound {
                            entity: "goal",
                            id: swarm.goal_id.clone(),
                        })
                    }
                }
                let strategy = match swarm.strategy.as_str() {
                    "goal_dag" => SwarmStrategy::GoalDag,
                    "sequential_workflow" => SwarmStrategy::SequentialWorkflow,
                    "concurrent_workflow" => SwarmStrategy::ConcurrentWorkflow,
                    "agent_rearrange" => SwarmStrategy::AgentRearrange,
                    other => return Err(PhoenixError::Storage(format!("unknown persisted swarm strategy `{other}`"))),
                };
                let (task_count, dependency_count, root_count, branching): (i64, i64, i64, bool) = tx
                    .query_row(
                        "SELECT (SELECT COUNT(*) FROM tasks WHERE goal_id = ?1), (SELECT COUNT(*) FROM task_deps d JOIN tasks t ON t.id = d.task_id WHERE t.goal_id = ?1), (SELECT COUNT(*) FROM tasks t WHERE t.goal_id = ?1 AND NOT EXISTS (SELECT 1 FROM task_deps d WHERE d.task_id = t.id)), (EXISTS (SELECT 1 FROM tasks t WHERE t.goal_id = ?1 AND ((SELECT COUNT(*) FROM task_deps d WHERE d.task_id = t.id) > 1 OR (SELECT COUNT(*) FROM task_deps child WHERE child.depends_on = t.id) > 1)))",
                        params![swarm.goal_id],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match strategy {
                    SwarmStrategy::SequentialWorkflow => {
                        if swarm.max_concurrency != 1
                            || task_count == 0
                            || dependency_count != task_count - 1
                            || root_count != 1
                            || branching
                        {
                            return Err(PhoenixError::Invalid(
                                "sequential_workflow requires one non-branching task chain and max_concurrency = 1".into(),
                            ));
                        }
                    }
                    SwarmStrategy::ConcurrentWorkflow if dependency_count != 0 => {
                        return Err(PhoenixError::Invalid(
                            "concurrent_workflow requires independent tasks with no dependency edges".into(),
                        ));
                    }
                    SwarmStrategy::GoalDag
                    | SwarmStrategy::ConcurrentWorkflow
                    | SwarmStrategy::AgentRearrange => {}
                }
                // Member bots with their effective role.
                let mut stmt = tx
                    .prepare(
                        "SELECT m.bot_id, COALESCE(m.role, b.role), b.state, b.paused_at FROM swarm_members m JOIN bots b ON b.id = m.bot_id WHERE m.swarm_id = ?1",
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let members = stmt
                    .query_map(params![swarm_id], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, Option<String>>(3)?,
                        ))
                    })
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                drop(stmt);
                let dispatchable: Vec<(String, String)> = members
                    .iter()
                    .filter(|(_, _, state, paused)| {
                        BotState::parse(state).is_some_and(|state| state.is_dispatchable())
                            && paused.is_none()
                    })
                    .map(|(bot_id, role, _, _)| (bot_id.clone(), role.clone()))
                    .collect();
                if dispatchable.is_empty() {
                    return Err(PhoenixError::Invalid(
                        "no member bot is dispatchable (all paused, suspended or archived)"
                            .into(),
                    ));
                }
                tx.execute(
                    "UPDATE swarms SET state = 'running', started_at = ?1, updated_at = ?1, error = NULL WHERE id = ?2",
                    params![now, swarm_id],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_workforce_event_in_conn(
                    &tx,
                    "swarm",
                    &swarm_id,
                    "swarm.state_changed",
                    Some(from.as_str()),
                    Some("running"),
                    Some(&actor),
                    None,
                    &serde_json::json!({}),
                    &now,
                )?;

                // Assign unassigned eligible tasks. Role matches win; otherwise the member with
                // the fewest assignments in this batch.
                let mut load: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
                for (bot_id, _) in &dispatchable {
                    load.insert(bot_id.clone(), 0);
                }
                let tasks = {
                    let mut stmt = tx
                        .prepare(
                            "SELECT id, role FROM tasks WHERE goal_id = ?1 AND assigned_bot IS NULL AND cancel_requested = 0 AND state IN ('pending', 'ready', 'waiting_dependency', 'retrying') AND NOT EXISTS (SELECT 1 FROM task_swarm_assignments a WHERE a.task_id = tasks.id) ORDER BY priority DESC, created_at ASC, id ASC LIMIT 500",
                        )
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    let rows = stmt
                        .query_map(params![swarm.goal_id], |row| {
                            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                        })
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?
                        .collect::<std::result::Result<Vec<_>, _>>()
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    rows
                };
                let mut assigned = 0usize;
                for (task_raw, task_role) in tasks {
                    let role_match = task_role
                        .as_deref()
                        .and_then(|role| dispatchable.iter().find(|(_, member_role)| member_role == role))
                        .map(|(bot_id, _)| bot_id.clone());
                    let chosen = role_match.or_else(|| {
                        dispatchable
                            .iter()
                            .min_by_key(|(bot_id, _)| {
                                (load.get(bot_id).copied().unwrap_or(0), bot_id.clone())
                            })
                            .map(|(bot_id, _)| bot_id.clone())
                    });
                    let Some(bot_id) = chosen else { continue };
                    let task_id: TaskId = task_raw.parse().map_err(
                        |e: phoenix_core::ids::IdParseError| PhoenixError::Storage(e.to_string()),
                    )?;
                    tx.execute(
                        "UPDATE tasks SET assigned_bot = ?1, updated_at = ?2 WHERE id = ?3",
                        params![bot_id, now, task_raw],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    tx.execute(
                        "INSERT INTO task_swarm_assignments(task_id, swarm_id, assigned_at) VALUES (?1, ?2, ?3)",
                        params![task_raw, swarm_id, now],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    *load.entry(bot_id.clone()).or_insert(0) += 1;
                    assigned += 1;
                    append_task_event_in_conn(
                        &tx,
                        task_id,
                        "task.assigned",
                        None,
                        None,
                        None,
                        serde_json::json!({"bot_id": bot_id, "swarm_id": swarm_id}),
                        &now,
                    )?;
                }
                append_workforce_event_in_conn(
                    &tx,
                    "swarm",
                    &swarm_id,
                    "swarm.started",
                    None,
                    None,
                    Some(&actor),
                    None,
                    &serde_json::json!({"assigned_tasks": assigned, "members": dispatchable.len()}),
                    &now,
                )?;
                let row = tx
                    .query_row(
                        &format!("SELECT {SWARM_COLUMNS} FROM swarms WHERE id = ?1"),
                        params![swarm_id],
                        swarm_from_row,
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok((row, assigned))
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn transition_swarm_state(
        &self,
        swarm_id: &str,
        next: SwarmState,
        actor: &str,
        reason: Option<&str>,
    ) -> Result<SwarmRow> {
        let swarm_id = swarm_id.to_string();
        let actor = actor.to_string();
        let reason = reason.map(str::to_string);
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let swarm = tx
                    .query_row(
                        &format!("SELECT {SWARM_COLUMNS} FROM swarms WHERE id = ?1"),
                        params![swarm_id],
                        swarm_from_row,
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "swarm",
                        id: swarm_id.clone(),
                    })?;
                let from = SwarmState::parse(&swarm.state).ok_or_else(|| {
                    PhoenixError::Storage(format!(
                        "invalid persisted swarm state: {}",
                        swarm.state
                    ))
                })?;
                from.transition_to(next)?;
                tx.execute(
                    "UPDATE swarms SET state = ?1, updated_at = ?2, ended_at = CASE WHEN ?3 = 1 THEN ?2 ELSE ended_at END, terminal_reason = CASE WHEN ?3 = 1 THEN ?4 ELSE terminal_reason END WHERE id = ?5",
                    params![
                        next.as_str(),
                        now,
                        i64::from(next.is_terminal()),
                        reason,
                        swarm_id
                    ],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_workforce_event_in_conn(
                    &tx,
                    "swarm",
                    &swarm_id,
                    "swarm.state_changed",
                    Some(from.as_str()),
                    Some(next.as_str()),
                    Some(&actor),
                    reason.as_deref(),
                    &serde_json::json!({}),
                    &now,
                )?;
                let row = tx
                    .query_row(
                        &format!("SELECT {SWARM_COLUMNS} FROM swarms WHERE id = ?1"),
                        params![swarm_id],
                        swarm_from_row,
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Observe every running swarm of a goal and finalize it when the goal's tasks are all
    /// terminal, or when the swarm's budget is exhausted with no work in flight.
    ///
    /// Returns the swarms that reached a terminal state in this call.
    pub async fn settle_swarms_for_goal(
        &self,
        goal_id: GoalId,
    ) -> Result<Vec<(String, SwarmState)>> {
        let goal = goal_id.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let now = Utc::now();
                let now_text = now.to_rfc3339();
                let swarms = {
                    let mut stmt = tx
                        .prepare("SELECT id, max_concurrency, budget, started_at FROM swarms WHERE goal_id = ?1 AND state = 'running'")
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    let rows = stmt
                        .query_map(params![goal], |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, i64>(1)?,
                                row.get::<_, Option<String>>(2)?,
                                row.get::<_, Option<String>>(3)?,
                            ))
                        })
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?
                        .collect::<std::result::Result<Vec<_>, _>>()
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    rows
                };
                let mut settled = Vec::new();
                for (swarm_id, _max_concurrency, budget_json, started_at) in swarms {
                    let counts: (i64, i64, i64, i64, i64, i64) = tx
                        .query_row(
                            "SELECT COUNT(*), SUM(CASE WHEN t.state IN ('completed','skipped') THEN 1 ELSE 0 END), SUM(CASE WHEN t.state = 'failed' THEN 1 ELSE 0 END), SUM(CASE WHEN t.state = 'cancelled' THEN 1 ELSE 0 END), SUM(CASE WHEN t.state NOT IN ('completed','skipped','failed','cancelled') THEN 1 ELSE 0 END), SUM(CASE WHEN t.state = 'running' THEN 1 ELSE 0 END) FROM tasks t JOIN task_swarm_assignments a ON a.task_id = t.id WHERE t.goal_id = ?1 AND a.swarm_id = ?2",
                            params![goal, swarm_id],
                            |row| {
                                Ok((
                                    row.get::<_, i64>(0)?,
                                    row.get::<_, Option<i64>>(1)?.unwrap_or(0),
                                    row.get::<_, Option<i64>>(2)?.unwrap_or(0),
                                    row.get::<_, Option<i64>>(3)?.unwrap_or(0),
                                    row.get::<_, Option<i64>>(4)?.unwrap_or(0),
                                    row.get::<_, Option<i64>>(5)?.unwrap_or(0),
                                ))
                            },
                        )
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    let (total, completed, failed, cancelled, non_terminal, running) = counts;
                    if total == 0 {
                        continue;
                    }
                    let budget = swarm_budget_from_json(budget_json.as_deref())?;
                    let (next, terminal_reason): (SwarmState, Option<String>) = if non_terminal == 0 {
                        if cancelled == total {
                            (SwarmState::Cancelled, Some("all tasks cancelled".into()))
                        } else if completed == 0 {
                            (SwarmState::Failed, Some("no task completed".into()))
                        } else if failed + cancelled > 0 {
                            (
                                SwarmState::PartialSuccess,
                                Some(format!("{completed} completed, {} not completed", failed + cancelled)),
                            )
                        } else {
                            (SwarmState::Completed, None)
                        }
                    } else {
                        // Budget facts while work is still outstanding.
                        let mut exhaustion: Option<String> = None;
                        if let Some(wall_secs) = budget.run.max_wall_clock_secs {
                            if let Some(started_at) = started_at.as_deref() {
                                if let Ok(started) = chrono::DateTime::parse_from_rfc3339(started_at)
                                {
                                    if now
                                        .signed_duration_since(started.with_timezone(&Utc))
                                        .num_seconds()
                                        >= wall_secs as i64
                                    {
                                        exhaustion = Some("wall_clock_budget_exhausted".into());
                                    }
                                }
                            }
                        }
                        let claimed: i64 = tx
                            .query_row(
                                "SELECT COUNT(*) FROM tasks t JOIN task_swarm_assignments a ON a.task_id = t.id WHERE t.goal_id = ?1 AND t.attempts > 0 AND a.swarm_id = ?2",
                                params![goal, swarm_id],
                                |row| row.get(0),
                            )
                            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                        if exhaustion.is_none() {
                            if let Some(max_tasks) = budget.max_tasks {
                                if claimed >= max_tasks as i64 && running == 0 {
                                    exhaustion = Some("max_tasks_budget_exhausted".into());
                                }
                            }
                        }
                        if exhaustion.is_none() {
                            let (input, output, cost, steps): (i64, i64, i64, i64) = tx
                                .query_row(
                                    "SELECT COALESCE(SUM(r.tokens_in), 0), COALESCE(SUM(r.tokens_out), 0), COALESCE(SUM(r.cost_micros), 0), COALESCE(SUM(r.steps), 0) FROM task_runs tr JOIN runs r ON r.id = tr.run_id JOIN task_swarm_assignments a ON a.task_id = tr.task_id WHERE a.swarm_id = ?2",
                                    params![goal, swarm_id],
                                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                                )
                                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                            let tool_calls: i64 = tx
                                .query_row(
                                    "WITH RECURSIVE run_tree(root_id, run_id) AS (SELECT tr.run_id, tr.run_id FROM task_swarm_assignments a JOIN task_runs tr ON tr.task_id = a.task_id WHERE a.swarm_id = ?1 UNION ALL SELECT run_tree.root_id, child.id FROM runs child JOIN run_tree ON child.parent_run_id = run_tree.run_id) SELECT COUNT(*) FROM run_tree JOIN messages m ON m.run_id = run_tree.run_id WHERE m.role = 'tool' AND m.tool_call_id IS NOT NULL",
                                    params![swarm_id],
                                    |row| row.get(0),
                                )
                                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                            for (dimension, used, limit) in [
                                ("input_token_budget_exhausted", input, budget.run.max_input_tokens),
                                ("output_token_budget_exhausted", output, budget.run.max_output_tokens),
                                ("step_budget_exhausted", steps, budget.run.max_steps),
                                ("tool_call_budget_exhausted", tool_calls, budget.run.max_tool_calls),
                            ] {
                                if exhaustion.is_none() && running == 0 {
                                    if let Some(limit) = limit {
                                        if used >= limit as i64 {
                                            exhaustion = Some(dimension.into());
                                        }
                                    }
                                }
                            }
                            if let Some(max_tokens) = budget.run.max_total_tokens {
                                if input.saturating_add(output) >= max_tokens as i64 && running == 0 {
                                    exhaustion = Some("token_budget_exhausted".into());
                                }
                            }
                            if exhaustion.is_none() {
                                if let Some(max_cost) = budget.run.max_cost_micros {
                                    if cost >= max_cost as i64 && running == 0 {
                                        exhaustion = Some("cost_budget_exhausted".into());
                                    }
                                }
                            }
                        }
                        match exhaustion {
                            Some(reason) => (SwarmState::BudgetExhausted, Some(reason)),
                            None => continue,
                        }
                    };
                    SwarmState::Running.transition_to(next)?;
                    let result = swarm_result_in_conn(&tx, &goal, &swarm_id)?;
                    tx.execute(
                        "UPDATE swarms SET state = ?1, updated_at = ?2, ended_at = ?2, terminal_reason = ?3, result = ?4 WHERE id = ?5",
                        params![next.as_str(), now_text, terminal_reason, result, swarm_id],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    append_workforce_event_in_conn(
                        &tx,
                        "swarm",
                        &swarm_id,
                        "swarm.settled",
                        Some("running"),
                        Some(next.as_str()),
                        Some("scheduler"),
                        terminal_reason.as_deref(),
                        &serde_json::json!({
                            "total": total,
                            "completed": completed,
                            "failed": failed,
                            "cancelled": cancelled,
                            "non_terminal": non_terminal,
                        }),
                        &now_text,
                    )?;
                    settled.push((swarm_id, next));
                }
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(settled)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn swarm_events(
        &self,
        swarm_id: &str,
        limit: usize,
    ) -> Result<Vec<WorkforceEventRow>> {
        let swarm_id = swarm_id.to_string();
        let limit = max_limit(limit);
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut stmt = connection
                    .prepare("SELECT id, entity_kind, entity_id, seq, kind, from_state, to_state, actor, message, payload, created_at FROM workforce_events WHERE entity_kind = 'swarm' AND entity_id = ?1 ORDER BY seq DESC LIMIT ?2")
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt
                    .query_map(params![swarm_id, limit], event_from_row)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(rows)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    // ------------------------------------------------------------- messages

    /// Send a direct message (`to_bot` set) or a swarm blackboard post (`to_bot` empty,
    /// `swarm_id` and optionally `topic` set). The sender must be a live bot; a direct
    /// recipient must be an active or sleeping bot.
    #[allow(clippy::too_many_arguments)]
    pub async fn send_agent_message(
        &self,
        swarm_id: Option<&str>,
        topic: Option<&str>,
        from_bot: &str,
        to_bot: Option<&str>,
        kind: Option<&str>,
        content: &str,
        payload: Option<&Value>,
        correlation_id: Option<&str>,
    ) -> Result<AgentMessageRow> {
        if content.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "message content must not be empty".into(),
            ));
        }
        if content.len() > MAX_MESSAGE_CHARS {
            return Err(PhoenixError::Invalid(format!(
                "message content must be at most {MAX_MESSAGE_CHARS} bytes"
            )));
        }
        if topic.is_some() && swarm_id.is_none() {
            return Err(PhoenixError::Invalid("a topic requires a swarm_id".into()));
        }
        if to_bot.is_some() && topic.is_some() {
            return Err(PhoenixError::Invalid(
                "a direct message cannot carry a topic".into(),
            ));
        }
        if to_bot.is_none() && swarm_id.is_none() {
            return Err(PhoenixError::Invalid(
                "a message needs either a recipient or a swarm".into(),
            ));
        }
        validate_optional_text(correlation_id, "correlation_id", 128)?;
        let kind = match kind {
            Some(kind) => AgentMessageKind::parse(kind)
                .ok_or_else(|| PhoenixError::Invalid(format!("unknown message kind `{kind}`")))?,
            None => {
                if to_bot.is_none() {
                    AgentMessageKind::blackboard_default()
                } else {
                    AgentMessageKind::Note
                }
            }
        };
        let payload = payload
            .map(|value| serde_json::to_string(value).unwrap_or_default())
            .unwrap_or_else(|| "{}".into());
        validate_json_size(Some(&payload), "payload", MAX_PAYLOAD_JSON_BYTES)?;
        let id = AgentMessageId::new().to_string();
        let now = Utc::now().to_rfc3339();
        let content = content.to_string();
        let swarm_id = swarm_id.map(str::to_string);
        let topic = topic.map(str::to_string);
        let from_bot = from_bot.to_string();
        let to_bot = to_bot.map(str::to_string);
        let correlation_id = correlation_id.map(str::to_string);
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let sender = bot_dispatchable_in_conn(&tx, &from_bot)?.ok_or_else(|| {
                    PhoenixError::NotFound {
                        entity: "bot",
                        id: from_bot.clone(),
                    }
                })?;
                if sender.state == "archived" {
                    return Err(PhoenixError::Invalid(format!(
                        "bot `{}` is archived and cannot send messages",
                        sender.name
                    )));
                }
                if let Some(to_bot) = to_bot.as_deref() {
                    let recipient = bot_dispatchable_in_conn(&tx, to_bot)?.ok_or_else(|| {
                        PhoenixError::NotFound {
                            entity: "bot",
                            id: to_bot.to_string(),
                        }
                    })?;
                    if !BotState::parse(&recipient.state)
                        .is_some_and(|state| state.is_dispatchable())
                    {
                        return Err(PhoenixError::Invalid(format!(
                            "bot `{}` is {} and cannot receive direct messages",
                            recipient.name, recipient.state
                        )));
                    }
                }
                if let Some(swarm_id) = swarm_id.as_deref() {
                    let swarm_exists: Option<String> = tx
                        .query_row(
                            "SELECT state FROM swarms WHERE id = ?1",
                            params![swarm_id],
                            |row| row.get(0),
                        )
                        .optional()
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    if swarm_exists.is_none() {
                        return Err(PhoenixError::NotFound {
                            entity: "swarm",
                            id: swarm_id.to_string(),
                        });
                    }
                    let member: Option<String> = tx
                        .query_row(
                            "SELECT bot_id FROM swarm_members WHERE swarm_id = ?1 AND bot_id = ?2",
                            params![swarm_id, from_bot],
                            |row| row.get(0),
                        )
                        .optional()
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    if member.is_none() {
                        return Err(PhoenixError::Invalid(format!(
                            "bot `{}` is not a member of swarm `{swarm_id}`",
                            sender.name
                        )));
                    }
                }
                tx.execute(
                    "INSERT INTO agent_messages(id, swarm_id, topic, from_bot, to_bot, kind, content, payload, correlation_id, status, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'unread', ?10)",
                    params![
                        id, swarm_id, topic, from_bot, to_bot, kind.as_str(), content,
                        payload, correlation_id, now,
                    ],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let row = tx
                    .query_row(
                        &format!("SELECT {MESSAGE_COLUMNS} FROM agent_messages WHERE id = ?1"),
                        params![id],
                        message_from_row,
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn list_agent_messages(
        &self,
        swarm_id: Option<&str>,
        to_bot: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AgentMessageRow>> {
        let swarm_id = swarm_id.map(str::to_string);
        let to_bot = to_bot.map(str::to_string);
        let limit = max_limit(limit);
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut stmt = connection
                    .prepare(&format!(
                        "SELECT {MESSAGE_COLUMNS} FROM agent_messages WHERE (?1 IS NULL OR swarm_id = ?1) AND (?2 IS NULL OR to_bot = ?2) ORDER BY created_at DESC, id DESC LIMIT ?3"
                    ))
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt
                    .query_map(params![swarm_id, to_bot, limit], message_from_row)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(rows)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Messages addressed to a bot directly, plus unaddressed posts on swarms the bot belongs
    /// to. The bot's own messages are excluded.
    pub async fn bot_inbox(
        &self,
        bot_id: &str,
        unread_only: bool,
        limit: usize,
    ) -> Result<Vec<AgentMessageRow>> {
        let bot_id = bot_id.to_string();
        let limit = max_limit(limit);
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let exists: Option<String> = connection
                    .query_row(
                        "SELECT id FROM bots WHERE id = ?1",
                        params![bot_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if exists.is_none() {
                    return Err(PhoenixError::NotFound {
                        entity: "bot",
                        id: bot_id,
                    });
                }
                let mut stmt = connection
                    .prepare(&format!(
                        "SELECT {MESSAGE_COLUMNS} FROM agent_messages WHERE from_bot != ?1 AND (to_bot = ?1 OR (to_bot IS NULL AND swarm_id IN (SELECT swarm_id FROM swarm_members WHERE bot_id = ?1))) AND (?2 = 0 OR status = 'unread') ORDER BY created_at DESC, id DESC LIMIT ?3"
                    ))
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt
                    .query_map(
                        params![bot_id, i64::from(unread_only), limit],
                        message_from_row,
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(rows)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    pub async fn bot_inbox_unread_count(&self, bot_id: &str) -> Result<i64> {
        let bot_id = bot_id.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        "SELECT COUNT(*) FROM agent_messages WHERE from_bot != ?1 AND (to_bot = ?1 OR (to_bot IS NULL AND swarm_id IN (SELECT swarm_id FROM swarm_members WHERE bot_id = ?1))) AND status = 'unread'",
                        params![bot_id],
                        |row| row.get(0),
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Mark a message read for its recipient (or, for a broadcast, a member of its swarm).
    pub async fn mark_agent_message_read(
        &self,
        message_id: &str,
        bot_id: &str,
    ) -> Result<AgentMessageRow> {
        self.update_message_status(message_id, bot_id, false).await
    }

    /// Acknowledge a message for its recipient. Acknowledgement also marks it read.
    pub async fn ack_agent_message(
        &self,
        message_id: &str,
        bot_id: &str,
    ) -> Result<AgentMessageRow> {
        self.update_message_status(message_id, bot_id, true).await
    }

    async fn update_message_status(
        &self,
        message_id: &str,
        bot_id: &str,
        ack: bool,
    ) -> Result<AgentMessageRow> {
        let message_id = message_id.to_string();
        let bot_id = bot_id.to_string();
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let message = tx
                    .query_row(
                        &format!("SELECT {MESSAGE_COLUMNS} FROM agent_messages WHERE id = ?1"),
                        params![message_id],
                        message_from_row,
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "agent message",
                        id: message_id.clone(),
                    })?;
                let is_recipient = if let Some(to_bot) = message.to_bot.as_deref() {
                    to_bot == bot_id
                } else if let Some(swarm_id) = message.swarm_id.as_deref() {
                    let member: Option<String> = tx
                        .query_row(
                            "SELECT bot_id FROM swarm_members WHERE swarm_id = ?1 AND bot_id = ?2",
                            params![swarm_id, bot_id],
                            |row| row.get(0),
                        )
                        .optional()
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    member.is_some()
                } else {
                    false
                };
                if !is_recipient {
                    return Err(PhoenixError::PermissionDenied(
                        "only the recipient can update a message's status".into(),
                    ));
                }
                if ack {
                    tx.execute(
                        "UPDATE agent_messages SET status = 'acked', read_at = COALESCE(read_at, ?1), acked_at = COALESCE(acked_at, ?1) WHERE id = ?2",
                        params![now, message_id],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                } else if message.status == "unread" {
                    tx.execute(
                        "UPDATE agent_messages SET status = 'read', read_at = COALESCE(read_at, ?1) WHERE id = ?2",
                        params![now, message_id],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                }
                let row = tx
                    .query_row(
                        &format!("SELECT {MESSAGE_COLUMNS} FROM agent_messages WHERE id = ?1"),
                        params![message_id],
                        message_from_row,
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    // -------------------------------------------------- scheduler integration

    /// The bot assigned to a task, if any.
    pub async fn task_assigned_bot(&self, task_id: TaskId) -> Result<Option<String>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        "SELECT assigned_bot FROM tasks WHERE id = ?1",
                        params![task_id.to_string()],
                        |row| row.get::<_, Option<String>>(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
                    .map(Option::flatten)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Every task of a goal with its assigned bot, in one query.
    pub async fn goal_task_assignments(
        &self,
        goal_id: GoalId,
    ) -> Result<Vec<(String, Option<String>)>> {
        let goal_id = goal_id.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut stmt = connection
                    .prepare(
                        "SELECT id, assigned_bot FROM tasks WHERE goal_id = ?1 ORDER BY created_at ASC, id ASC LIMIT 500",
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt
                    .query_map(params![goal_id], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                    })
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(rows)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Reasons the task may not be dispatched right now; empty means dispatchable.
    pub async fn task_dispatch_blockers(&self, task_id: TaskId) -> Result<Vec<String>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| task_dispatch_blockers_in_conn(connection, task_id))
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Attribute runs to a bot so per-bot budgets and usage are auditable.
    pub async fn set_run_agent(&self, run_id: phoenix_core::RunId, agent_id: &str) -> Result<()> {
        let run_id = run_id.to_string();
        let agent_id = agent_id.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "UPDATE runs SET agent_id = ?1 WHERE id = ?2",
                        params![agent_id, run_id],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{GoalRow, TaskRow};
    use phoenix_core::{GoalState, RunId, TaskState, ThreadId};
    use tempfile::tempdir;

    async fn memory_store() -> Store {
        let dir = tempdir().unwrap();
        let path = dir.path().join("test.db");
        Store::new(&path).unwrap()
    }

    async fn active_goal_with_tasks(store: &Store, titles: &[&str]) -> (GoalId, Vec<TaskId>) {
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Workforce test".into(),
                description: None,
                state: GoalState::Active.as_str().into(),
                plan: None,
                created_at: Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let mut ids = Vec::new();
        for title in titles {
            let task_id = TaskId::new();
            store
                .insert_task(&TaskRow {
                    id: task_id.to_string(),
                    goal_id: goal_id.to_string(),
                    parent_id: None,
                    title: (*title).into(),
                    description: None,
                    role: None,
                    state: TaskState::Pending.as_str().into(),
                    priority: 0,
                    acceptance: None,
                    result: None,
                    error: None,
                    attempts: 0,
                    max_attempts: 1,
                    model: None,
                    created_at: Utc::now().to_rfc3339(),
                    updated_at: None,
                    started_at: None,
                    ended_at: None,
                    tokens_in: 0,
                    tokens_out: 0,
                    cost_micros: 0,
                    owner_agent: None,
                })
                .await
                .unwrap();
            ids.push(task_id);
        }
        (goal_id, ids)
    }

    async fn create_bot(store: &Store, name: &str, role: &str) -> BotRow {
        store
            .create_bot(
                name,
                None,
                role,
                None,
                None,
                None,
                &[],
                &[],
                &[],
                None,
                1,
                None,
                "operator",
            )
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn bot_profile_proposals_are_reviewed_versioned_and_rollback_is_a_new_revision() {
        let store = memory_store().await;
        let bot = store
            .create_bot(
                "profile-agent",
                None,
                "general",
                Some("Original prompt"),
                None,
                None,
                &[],
                &[],
                &[],
                None,
                1,
                None,
                "operator",
            )
            .await
            .unwrap();
        let baseline = store.list_bot_profile_revisions(&bot.id, 10).await.unwrap();
        assert_eq!(baseline.len(), 1);
        assert_eq!(baseline[0].soul.as_deref(), Some("Original prompt"));

        let stale = store
            .create_bot_profile_proposal(
                &bot.id,
                bot.version,
                Some("Candidate prompt"),
                "Clarifies the role",
                None,
                &bot.id,
            )
            .await
            .unwrap();
        assert_eq!(stale.state, "pending");
        assert_eq!(
            store
                .get_bot(&bot.id)
                .await
                .unwrap()
                .unwrap()
                .soul
                .as_deref(),
            Some("Original prompt")
        );
        let changed = store
            .patch_bot(
                &bot.id,
                BotPatch {
                    soul: Some("Operator edit".into()),
                    ..Default::default()
                },
                "operator",
            )
            .await
            .unwrap();
        let superseded = store
            .review_bot_profile_proposal(&bot.id, &stale.id, true, "operator", None)
            .await
            .unwrap();
        assert_eq!(superseded.state, "superseded");
        assert_eq!(
            store
                .get_bot(&bot.id)
                .await
                .unwrap()
                .unwrap()
                .soul
                .as_deref(),
            Some("Operator edit")
        );

        let proposal = store
            .create_bot_profile_proposal(
                &bot.id,
                changed.version,
                Some("Approved prompt"),
                "Improves delegation clarity",
                Some("Observed unclear handoffs"),
                &bot.id,
            )
            .await
            .unwrap();
        let approved = store
            .review_bot_profile_proposal(&bot.id, &proposal.id, true, "operator", Some("Reviewed"))
            .await
            .unwrap();
        assert_eq!(approved.state, "approved");
        assert_eq!(
            store
                .get_bot(&bot.id)
                .await
                .unwrap()
                .unwrap()
                .soul
                .as_deref(),
            Some("Approved prompt")
        );
        let revisions = store.list_bot_profile_revisions(&bot.id, 10).await.unwrap();
        assert_eq!(revisions.len(), 3);
        let (rolled_back, rollback_revision) = store
            .rollback_bot_profile(&bot.id, 1, "operator", "Restore baseline")
            .await
            .unwrap();
        assert_eq!(rolled_back.soul.as_deref(), Some("Original prompt"));
        assert_eq!(rollback_revision.source, "rollback");
        assert_eq!(rollback_revision.revision, 4);
    }

    #[tokio::test]
    async fn bot_lifecycle_patch_and_audit_trail() {
        let store = memory_store().await;
        let bot = store
            .create_bot(
                "  Coder-One ",
                Some("Coder One"),
                "coder",
                Some("You write Rust."),
                Some("fast-model"),
                None,
                &["rust".into()],
                &["fs_read".into()],
                &[],
                Some(Budget {
                    max_total_tokens: Some(1_000),
                    ..Default::default()
                }),
                2,
                None,
                "operator",
            )
            .await
            .unwrap();
        assert_eq!(bot.name, "coder-one");
        assert_eq!(bot.state, "active");
        assert_eq!(bot.department, "engineering");
        assert_eq!(bot.version, 1);
        assert!(bot.budget.as_deref().unwrap().contains("1000"));

        // Names are unique.
        let duplicate = store
            .create_bot(
                "coder-one",
                None,
                "coder",
                None,
                None,
                None,
                &[],
                &[],
                &[],
                None,
                1,
                None,
                "operator",
            )
            .await
            .unwrap_err();
        assert!(
            duplicate.to_string().contains("already exists"),
            "{duplicate}"
        );

        // Unknown roles are refused.
        assert!(store
            .create_bot(
                "x",
                None,
                "wizard",
                None,
                None,
                None,
                &[],
                &[],
                &[],
                None,
                1,
                None,
                "operator",
            )
            .await
            .is_err());

        let patched = store
            .patch_bot(
                &bot.id,
                BotPatch {
                    role: Some("tester".into()),
                    model: Some(String::new()),
                    capabilities: Some(vec!["tests".into()]),
                    ..Default::default()
                },
                "operator",
            )
            .await
            .unwrap();
        assert_eq!(patched.role, "tester");
        assert!(patched.model.is_none());
        assert_eq!(patched.version, 2);
        assert!(patched.capabilities.contains("tests"));

        // Lifecycle: active -> suspended -> active -> archived; archived is terminal.
        let suspended = store
            .transition_bot_state(
                &bot.id,
                BotState::Suspended,
                "operator",
                Some("budget review"),
            )
            .await
            .unwrap();
        assert_eq!(suspended.state, "suspended");
        let resumed = store
            .transition_bot_state(&bot.id, BotState::Active, "operator", None)
            .await
            .unwrap();
        assert_eq!(resumed.state, "active");
        let archived = store
            .transition_bot_state(&bot.id, BotState::Archived, "operator", None)
            .await
            .unwrap();
        assert_eq!(archived.state, "archived");
        assert!(archived.archived_at.is_some());
        assert!(store
            .transition_bot_state(&bot.id, BotState::Active, "operator", None)
            .await
            .is_err());

        // The audit trail is ordered and complete.
        let events = store.bot_events(&bot.id, 50).await.unwrap();
        let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
        assert!(kinds.contains(&"bot.created"));
        assert!(kinds.contains(&"bot.updated"));
        assert!(kinds.contains(&"bot.state_changed"));
        assert_eq!(events[0].to_state.as_deref(), Some("archived"));
        for pair in events.windows(2) {
            assert!(pair[0].seq > pair[1].seq);
        }

        let archived_list = store.list_bots(Some("archived"), None, 50).await.unwrap();
        assert_eq!(archived_list.len(), 1);
        assert!(store.get_bot_by_name("coder-one").await.unwrap().is_some());
    }

    #[tokio::test]
    async fn waking_a_bot_is_scoped_to_sleeping_unpaused_state_and_is_idempotent() {
        let store = memory_store().await;
        let bot = create_bot(&store, "wakeable", "general").await;
        store
            .transition_bot_state(&bot.id, BotState::Sleeping, "operator", None)
            .await
            .unwrap();

        let awake = store.wake_bot(&bot.id, "handoff").await.unwrap();
        assert_eq!(awake.state, BotState::Active.as_str());
        assert_eq!(store.wake_bot(&bot.id, "handoff").await.unwrap().state, BotState::Active.as_str());
        let events = store.bot_events(&bot.id, 10).await.unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|event| {
                    event.kind == "bot.state_changed"
                        && event.from_state.as_deref() == Some(BotState::Sleeping.as_str())
                        && event.to_state.as_deref() == Some(BotState::Active.as_str())
                })
                .count(),
            1
        );

        let paused = create_bot(&store, "paused-sleeper", "general").await;
        store
            .transition_bot_state(&paused.id, BotState::Sleeping, "operator", None)
            .await
            .unwrap();
        store
            .pause_bot(&paused.id, "maintenance", "operator")
            .await
            .unwrap();
        assert!(store.wake_bot(&paused.id, "handoff").await.is_err());
        assert_eq!(
            store.get_bot(&paused.id).await.unwrap().unwrap().state,
            BotState::Sleeping.as_str()
        );
    }

    #[tokio::test]
    async fn kill_switch_freezes_claims_until_disengaged() {
        let store = memory_store().await;
        let (_, task_ids) = active_goal_with_tasks(&store, &["one", "two"]).await;

        // A reason is mandatory to engage.
        assert!(store.set_kill_switch(true, None, "operator").await.is_err());
        let switch = store
            .set_kill_switch(true, Some("drill"), "operator")
            .await
            .unwrap();
        assert!(switch.active);
        assert!(store.kill_switch_active().await.unwrap());
        assert!(store
            .claim_next_task("worker-1", 4, 60)
            .await
            .unwrap()
            .is_none());

        store
            .set_kill_switch(false, None, "operator")
            .await
            .unwrap();
        let claim = store.claim_next_task("worker-1", 4, 60).await.unwrap();
        assert!(claim.is_some());
        let _ = task_ids;
    }

    #[tokio::test]
    async fn swarm_strategy_validates_and_runs_sequential_or_concurrent_plans() {
        let store = memory_store().await;
        let bot = create_bot(&store, "workflow-agent", "general").await;
        let member = [(bot.id.clone(), None)];

        let (parallel_goal, parallel_tasks) =
            active_goal_with_tasks(&store, &["first", "second"]).await;
        let parallel = store
            .create_swarm_with_strategy(
                parallel_goal,
                SwarmStrategy::ConcurrentWorkflow,
                Some("parallel"),
                2,
                None,
                None,
                &member,
                "operator",
            )
            .await
            .unwrap();
        assert_eq!(parallel.strategy, "concurrent_workflow");
        let (parallel, assigned) = store.start_swarm(&parallel.id, "operator").await.unwrap();
        assert_eq!(parallel.state, "running");
        assert_eq!(assigned, parallel_tasks.len());

        let (sequential_goal, sequential_tasks) =
            active_goal_with_tasks(&store, &["first", "second"]).await;
        store
            .set_task_dependencies(sequential_tasks[1], vec![sequential_tasks[0]])
            .await
            .unwrap();
        let sequential = store
            .create_swarm_with_strategy(
                sequential_goal,
                SwarmStrategy::SequentialWorkflow,
                Some("sequential"),
                1,
                None,
                None,
                &member,
                "operator",
            )
            .await
            .unwrap();
        let (sequential, assigned) = store.start_swarm(&sequential.id, "operator").await.unwrap();
        assert_eq!(sequential.strategy, "sequential_workflow");
        assert_eq!(assigned, 2);

        let mismatched = store
            .create_swarm_with_strategy(
                sequential_goal,
                SwarmStrategy::ConcurrentWorkflow,
                Some("must-not-ignore-dependencies"),
                2,
                None,
                None,
                &member,
                "operator",
            )
            .await
            .unwrap();
        let mismatch_error = store
            .start_swarm(&mismatched.id, "operator")
            .await
            .unwrap_err();
        assert!(matches!(mismatch_error, PhoenixError::Invalid(_)));
        assert_eq!(
            store
                .get_swarm(&mismatched.id)
                .await
                .unwrap()
                .unwrap()
                .state,
            "planning"
        );

        let error = store
            .create_swarm_with_strategy(
                sequential_goal,
                SwarmStrategy::SequentialWorkflow,
                Some("invalid-concurrency"),
                2,
                None,
                None,
                &member,
                "operator",
            )
            .await
            .unwrap_err();
        assert!(matches!(error, PhoenixError::Invalid(_)));
    }

    #[tokio::test]
    async fn assigned_tasks_gate_on_bot_and_swarm_state() {
        let store = memory_store().await;
        let (goal_id, _) = active_goal_with_tasks(&store, &["a", "b", "c", "d"]).await;
        let bot = create_bot(&store, "coder", "coder").await;

        let swarm = store
            .create_swarm(
                goal_id,
                Some("wave-1"),
                4,
                None,
                None,
                &[(bot.id.clone(), Some("coder".into()))],
                "operator",
            )
            .await
            .unwrap();
        assert_eq!(swarm.state, "planning");
        let (started, assigned) = store.start_swarm(&swarm.id, "operator").await.unwrap();
        assert_eq!(started.state, "running");
        assert_eq!(assigned, 4);

        let first = store.claim_next_task("worker-1", 8, 60).await.unwrap();
        assert!(first.is_some());

        // A paused swarm blocks every task it assigned.
        store
            .transition_swarm_state(&swarm.id, SwarmState::Paused, "operator", Some("hold"))
            .await
            .unwrap();
        assert!(store
            .claim_next_task("worker-2", 8, 60)
            .await
            .unwrap()
            .is_none());

        store
            .transition_swarm_state(&swarm.id, SwarmState::Running, "operator", None)
            .await
            .unwrap();
        assert!(store
            .claim_next_task("worker-2", 8, 60)
            .await
            .unwrap()
            .is_some());

        // Pausing the bot blocks its remaining assignments without touching the swarm.
        store.pause_bot(&bot.id, "drill", "operator").await.unwrap();
        assert!(store
            .claim_next_task("worker-3", 8, 60)
            .await
            .unwrap()
            .is_none());
        store.resume_bot(&bot.id, "operator").await.unwrap();
        assert!(store
            .claim_next_task("worker-3", 8, 60)
            .await
            .unwrap()
            .is_some());
        assert!(store
            .claim_next_task("worker-4", 8, 60)
            .await
            .unwrap()
            .is_some());

        // Members cannot be added after start.
        let late = create_bot(&store, "late", "general").await;
        assert!(store
            .add_swarm_member(&swarm.id, &late.id, None, "operator")
            .await
            .is_err());
    }

    #[tokio::test]
    async fn swarm_concurrency_cap_and_task_budget_stop_dispatch() {
        let store = memory_store().await;
        let (goal_id, _) = active_goal_with_tasks(&store, &["one", "two"]).await;
        let bot = create_bot(&store, "coder", "coder").await;
        let swarm = store
            .create_swarm(
                goal_id,
                None,
                1,
                None,
                None,
                &[(bot.id.clone(), None)],
                "operator",
            )
            .await
            .unwrap();
        store.start_swarm(&swarm.id, "operator").await.unwrap();
        assert!(store
            .claim_next_task("worker-1", 8, 60)
            .await
            .unwrap()
            .is_some());
        // The running claim saturates the swarm's concurrency of one.
        assert!(store
            .claim_next_task("worker-2", 8, 60)
            .await
            .unwrap()
            .is_none());
        let blockers = store
            .task_dispatch_blockers(
                store
                    .list_tasks_by_goal(goal_id)
                    .await
                    .unwrap()
                    .into_iter()
                    .find(|task| task.state != "running")
                    .map(|task| task.id.parse().unwrap())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(
            blockers
                .iter()
                .any(|reason| reason.contains("concurrency cap")),
            "{blockers:?}"
        );

        // A swarm with a one-task budget dispatches one task, then reports exhaustion.
        let (goal_id, _) = active_goal_with_tasks(&store, &["one", "two"]).await;
        let swarm = store
            .create_swarm(
                goal_id,
                None,
                4,
                Some(SwarmBudget {
                    max_tasks: Some(1),
                    ..Default::default()
                }),
                None,
                &[(bot.id.clone(), None)],
                "operator",
            )
            .await
            .unwrap();
        store.start_swarm(&swarm.id, "operator").await.unwrap();
        let first = store
            .claim_next_task("worker-1", 8, 60)
            .await
            .unwrap()
            .unwrap();
        assert!(store
            .claim_next_task("worker-2", 8, 60)
            .await
            .unwrap()
            .is_none());
        store
            .fail_task_claim(
                first.task.id.parse().unwrap(),
                "worker-1",
                "failed on purpose",
            )
            .await
            .unwrap();
        let settled = store.settle_swarms_for_goal(goal_id).await.unwrap();
        assert_eq!(settled.len(), 1);
        assert_eq!(settled[0].1, SwarmState::BudgetExhausted);
        let row = store.get_swarm(&swarm.id).await.unwrap().unwrap();
        assert_eq!(
            row.terminal_reason.as_deref(),
            Some("max_tasks_budget_exhausted")
        );
    }

    #[tokio::test]
    async fn exact_swarm_assignment_tracks_durable_usage_and_blocks_future_dispatch() {
        let store = memory_store().await;
        let (goal_id, task_ids) = active_goal_with_tasks(&store, &["metered", "blocked"]).await;
        let bot = create_bot(&store, "metered-worker", "general").await;
        let budget = SwarmBudget {
            max_tasks: None,
            run: Budget {
                max_total_tokens: Some(40),
                max_cost_micros: Some(100),
                ..Default::default()
            },
        };
        let swarm = store
            .create_swarm(
                goal_id,
                Some("metered swarm"),
                4,
                Some(budget),
                None,
                &[(bot.id.clone(), None)],
                "operator",
            )
            .await
            .unwrap();
        store.start_swarm(&swarm.id, "operator").await.unwrap();
        let claim = store
            .claim_next_task("budget-worker", 4, 60)
            .await
            .unwrap()
            .unwrap();
        let task_id: TaskId = claim.task.id.parse().unwrap();
        let initial = store.task_swarm_budget(task_id).await.unwrap().unwrap();
        assert_eq!(initial.swarm_id, swarm.id);
        assert_eq!(initial.snapshot.total_tokens(), 0);

        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        let run = RunId::new();
        store.create_run(run, thread, "metered task").await.unwrap();
        store
            .link_task_run_claim(task_id, "budget-worker", run)
            .await
            .unwrap();
        store
            .apply_provider_usage(
                &crate::store::UsageRecord {
                    id: EventId::new().to_string(),
                    ts: Utc::now().to_rfc3339(),
                    provider: "test".into(),
                    model: "meter".into(),
                    run_id: Some(run.to_string()),
                    input_tokens: 30,
                    output_tokens: 15,
                    cached: None,
                    reasoning: None,
                    cost_micros: 25,
                    latency_ms: 5,
                    ok: true,
                    error_kind: None,
                },
                1,
            )
            .await
            .unwrap();

        let consumed = store.task_swarm_budget(task_id).await.unwrap().unwrap();
        assert_eq!(consumed.snapshot.input_tokens, 30);
        assert_eq!(consumed.snapshot.output_tokens, 15);
        assert_eq!(consumed.snapshot.cost_micros, 25);
        assert_eq!(consumed.snapshot.steps, 1);
        let blockers = store.task_dispatch_blockers(task_ids[1]).await.unwrap();
        assert!(
            blockers
                .iter()
                .any(|reason| reason.contains("token budget exhausted")),
            "{blockers:?}"
        );
    }

    #[tokio::test]
    async fn settlement_classifies_completed_partial_failed_and_cancelled() {
        let store = memory_store().await;
        let bot = create_bot(&store, "worker", "general").await;
        let member = &[(bot.id.clone(), None)];

        // Partial success: one completed, one failed, one cancelled.
        let (goal_id, task_ids) = active_goal_with_tasks(&store, &["a", "b", "c"]).await;
        let swarm = store
            .create_swarm(goal_id, None, 4, None, None, member, "operator")
            .await
            .unwrap();
        store.start_swarm(&swarm.id, "operator").await.unwrap();
        let claim = store.claim_next_task("w1", 8, 60).await.unwrap().unwrap();
        let completed_id: TaskId = claim.task.id.parse().unwrap();
        store
            .complete_task_claim(
                completed_id,
                "w1",
                "did the thing",
                serde_json::json!({"evidence": true}),
            )
            .await
            .unwrap();
        let claim = store.claim_next_task("w2", 8, 60).await.unwrap().unwrap();
        store
            .fail_task_claim(claim.task.id.parse().unwrap(), "w2", "boom")
            .await
            .unwrap();
        let third = task_ids
            .iter()
            .find(|id| **id != completed_id && id.to_string() != claim.task.id)
            .copied()
            .unwrap();
        store.request_task_cancellation(third).await.unwrap();
        let settled = store.settle_swarms_for_goal(goal_id).await.unwrap();
        assert_eq!(settled.len(), 1);
        assert_eq!(settled[0].1, SwarmState::PartialSuccess);

        // All cancelled -> cancelled.
        let (goal_id, task_ids) = active_goal_with_tasks(&store, &["a", "b"]).await;
        let swarm = store
            .create_swarm(goal_id, None, 4, None, None, member, "operator")
            .await
            .unwrap();
        store.start_swarm(&swarm.id, "operator").await.unwrap();
        for task in task_ids {
            store.request_task_cancellation(task).await.unwrap();
        }
        let settled = store.settle_swarms_for_goal(goal_id).await.unwrap();
        assert_eq!(settled[0].1, SwarmState::Cancelled);

        // No completion at all -> failed.
        let (goal_id, task_ids) = active_goal_with_tasks(&store, &["a", "b"]).await;
        let swarm = store
            .create_swarm(goal_id, None, 4, None, None, member, "operator")
            .await
            .unwrap();
        store.start_swarm(&swarm.id, "operator").await.unwrap();
        let claim = store.claim_next_task("w3", 8, 60).await.unwrap().unwrap();
        store
            .fail_task_claim(claim.task.id.parse().unwrap(), "w3", "boom")
            .await
            .unwrap();
        let other = task_ids
            .iter()
            .copied()
            .find(|id| id.to_string() != claim.task.id)
            .unwrap();
        store.request_task_cancellation(other).await.unwrap();
        let settled = store.settle_swarms_for_goal(goal_id).await.unwrap();
        assert_eq!(settled[0].1, SwarmState::Failed);

        // Everything completed -> completed.
        let (goal_id, _) = active_goal_with_tasks(&store, &["a", "b"]).await;
        let swarm = store
            .create_swarm(goal_id, None, 4, None, None, member, "operator")
            .await
            .unwrap();
        store.start_swarm(&swarm.id, "operator").await.unwrap();
        for worker in ["w4", "w5"] {
            let claim = store.claim_next_task(worker, 8, 60).await.unwrap().unwrap();
            store
                .complete_task_claim(
                    claim.task.id.parse().unwrap(),
                    worker,
                    "done",
                    serde_json::json!({"evidence": true}),
                )
                .await
                .unwrap();
        }
        let settled = store.settle_swarms_for_goal(goal_id).await.unwrap();
        assert_eq!(settled[0].1, SwarmState::Completed);
        let completed_swarm = store.get_swarm(&swarm.id).await.unwrap().unwrap();
        let result: Value =
            serde_json::from_str(completed_swarm.result.as_deref().unwrap()).unwrap();
        assert_eq!(result["version"], 1);
        assert_eq!(result["summary"]["total_tasks"], 2);
        assert_eq!(result["summary"]["reported_tasks"], 2);
        assert_eq!(result["summary"]["by_state"]["completed"], 2);
        assert_eq!(result["summary"]["tasks_with_result"], 2);
        assert_eq!(result["tasks"].as_array().unwrap().len(), 2);
        assert!(result["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|task| task["result"] == "done"));
    }

    #[tokio::test]
    async fn role_matching_prefers_specialists_and_wakes_sleeping_bots() {
        let store = memory_store().await;
        let coder = create_bot(&store, "coder", "coder").await;
        let general = create_bot(&store, "helper", "general").await;
        store
            .transition_bot_state(&general.id, BotState::Sleeping, "operator", None)
            .await
            .unwrap();

        // A goal whose tasks carry explicit specialist roles.
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "role test".into(),
                description: None,
                state: GoalState::Active.as_str().into(),
                plan: None,
                created_at: Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let mut created = Vec::new();
        for (title, role) in [("a", "coder"), ("b", "coder"), ("c", "tester")] {
            let task_id = TaskId::new();
            store
                .insert_task(&TaskRow {
                    id: task_id.to_string(),
                    goal_id: goal_id.to_string(),
                    parent_id: None,
                    title: title.into(),
                    description: None,
                    role: Some(role.into()),
                    state: TaskState::Pending.as_str().into(),
                    priority: 0,
                    acceptance: None,
                    result: None,
                    error: None,
                    attempts: 0,
                    max_attempts: 1,
                    model: None,
                    created_at: Utc::now().to_rfc3339(),
                    updated_at: None,
                    started_at: None,
                    ended_at: None,
                    tokens_in: 0,
                    tokens_out: 0,
                    cost_micros: 0,
                    owner_agent: None,
                })
                .await
                .unwrap();
            created.push(task_id);
        }
        let swarm = store
            .create_swarm(
                goal_id,
                None,
                8,
                None,
                None,
                &[
                    (coder.id.clone(), Some("coder".into())),
                    (general.id.clone(), Some("general".into())),
                ],
                "operator",
            )
            .await
            .unwrap();
        let (_, assigned) = store.start_swarm(&swarm.id, "operator").await.unwrap();
        assert_eq!(assigned, 3);
        let mut coder_tasks = 0;
        let mut general_tasks = 0;
        for task in created {
            match store.task_assigned_bot(task).await.unwrap().as_deref() {
                Some(value) if value == coder.id => coder_tasks += 1,
                Some(value) if value == general.id => general_tasks += 1,
                other => panic!("unexpected assignment: {other:?}"),
            }
        }
        assert_eq!(coder_tasks, 2, "role matches go to the coder");
        assert_eq!(
            general_tasks, 1,
            "the unmatched role falls back to the other member"
        );

        // Claiming the general's task wakes the sleeping bot.
        for worker in ["w1", "w2", "w3"] {
            let claim = store.claim_next_task(worker, 8, 60).await.unwrap();
            assert!(claim.is_some());
        }
        let general_after = store.get_bot(&general.id).await.unwrap().unwrap();
        assert_eq!(general_after.state, "active");
    }

    #[tokio::test]
    async fn direct_messages_inbox_ack_and_blackboard_posts() {
        let store = memory_store().await;
        let alice = create_bot(&store, "alice", "coder").await;
        let bob = create_bot(&store, "bob", "tester").await;
        let carol = create_bot(&store, "carol", "reviewer").await;

        let dm = store
            .send_agent_message(
                None,
                None,
                &alice.id,
                Some(&bob.id),
                None,
                "please review the patch",
                None,
                Some("task-1"),
            )
            .await
            .unwrap();
        assert_eq!(dm.kind, "note");
        assert_eq!(dm.status, "unread");
        assert_eq!(dm.correlation_id.as_deref(), Some("task-1"));

        let inbox = store.bot_inbox(&bob.id, true, 50).await.unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(store.bot_inbox_unread_count(&bob.id).await.unwrap(), 1);
        assert!(store
            .bot_inbox(&alice.id, true, 50)
            .await
            .unwrap()
            .is_empty());

        // Only the recipient may read or acknowledge.
        assert!(store
            .mark_agent_message_read(&dm.id, &carol.id)
            .await
            .is_err());
        let read = store
            .mark_agent_message_read(&dm.id, &bob.id)
            .await
            .unwrap();
        assert_eq!(read.status, "read");
        assert_eq!(store.bot_inbox_unread_count(&bob.id).await.unwrap(), 0);
        let acked = store.ack_agent_message(&dm.id, &bob.id).await.unwrap();
        assert_eq!(acked.status, "acked");
        assert!(acked.acked_at.is_some());

        // Validation: unknown kinds, empty and oversized bodies, missing target/swarm.
        assert!(store
            .send_agent_message(
                None,
                None,
                &alice.id,
                Some(&bob.id),
                Some("gossip"),
                "hi",
                None,
                None
            )
            .await
            .is_err());
        assert!(store
            .send_agent_message(
                None,
                None,
                &alice.id,
                Some(&bob.id),
                None,
                "   ",
                None,
                None
            )
            .await
            .is_err());
        assert!(store
            .send_agent_message(
                None,
                None,
                &alice.id,
                Some(&bob.id),
                None,
                &"x".repeat(MAX_MESSAGE_CHARS + 1),
                None,
                None,
            )
            .await
            .is_err());
        assert!(store
            .send_agent_message(None, None, &alice.id, None, None, "hi", None, None)
            .await
            .is_err());
        assert!(store
            .send_agent_message(
                None,
                Some("status"),
                &alice.id,
                None,
                None,
                "hi",
                None,
                None,
            )
            .await
            .is_err());

        // Suspended recipients are refused.
        store
            .transition_bot_state(&bob.id, BotState::Suspended, "operator", Some("leave"))
            .await
            .unwrap();
        assert!(store
            .send_agent_message(None, None, &alice.id, Some(&bob.id), None, "hi", None, None)
            .await
            .is_err());
        store
            .transition_bot_state(&bob.id, BotState::Active, "operator", None)
            .await
            .unwrap();

        // Blackboard: posts require swarm membership; members see unaddressed posts.
        let (goal_id, _) = active_goal_with_tasks(&store, &["x"]).await;
        let swarm = store
            .create_swarm(
                goal_id,
                Some("blackboard"),
                2,
                None,
                None,
                &[(alice.id.clone(), None), (bob.id.clone(), None)],
                "operator",
            )
            .await
            .unwrap();
        let post = store
            .send_agent_message(
                Some(&swarm.id),
                Some("status"),
                &alice.id,
                None,
                None,
                "wave one is running",
                Some(&serde_json::json!({"wave": 1})),
                None,
            )
            .await
            .unwrap();
        assert_eq!(post.kind, "observation");
        let bob_inbox = store.bot_inbox(&bob.id, true, 50).await.unwrap();
        assert!(bob_inbox.iter().any(|message| message.id == post.id));
        let alice_inbox = store.bot_inbox(&alice.id, true, 50).await.unwrap();
        assert!(!alice_inbox.iter().any(|message| message.id == post.id));
        assert!(store.ack_agent_message(&post.id, &bob.id).await.is_ok());
        assert!(store.ack_agent_message(&post.id, &carol.id).await.is_err());
        assert!(store
            .send_agent_message(
                Some(&swarm.id),
                None,
                &carol.id,
                None,
                None,
                "not a member",
                None,
                None,
            )
            .await
            .is_err());

        let feed = store
            .list_agent_messages(Some(&swarm.id), None, 50)
            .await
            .unwrap();
        assert!(feed.iter().any(|message| message.id == post.id));
    }

    #[tokio::test]
    async fn bot_usage_is_attributed_through_runs() {
        let store = memory_store().await;
        let bot = create_bot(&store, "accounted", "general").await;
        let thread = ThreadId::new();
        store.create_thread(thread, Some("t"), None).await.unwrap();
        let run = RunId::new();
        store.create_run(run, thread, "input").await.unwrap();
        store.set_run_agent(run, &bot.id).await.unwrap();
        let totals = store.bot_usage_totals(&bot.id).await.unwrap();
        assert_eq!(totals.runs, 1);
        assert_eq!(totals.input_tokens, 0);
    }
}
