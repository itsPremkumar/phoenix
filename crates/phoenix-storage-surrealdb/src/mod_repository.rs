//! SurrealDB persistence for the ordered mod policy chain and its operator ledger.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{
    mods::{
        ModAuditEntry, ModHold, ModRule, ACTION_DENY, ACTION_HOLD, ACTION_NOTE, HOLD_APPROVED,
        HOLD_HELD, HOLD_RELEASED,
    },
    ModRepository,
};
use surrealdb::types::{RecordId, SurrealValue};

use crate::{
    engine::{optional, value},
    SurrealEngine,
};

#[derive(Debug, Clone, SurrealValue)]
struct RuleRecord {
    record_id: String,
    name: String,
    origin: String,
    position: i64,
    command_pattern: String,
    argument_contains: Option<String>,
    action: String,
    reason: String,
    enabled: bool,
    created_at: String,
}
#[derive(Debug, Clone, SurrealValue)]
struct HoldRecord {
    record_id: String,
    command: String,
    arguments: String,
    rule_id: String,
    reason: String,
    state: String,
    created_at: String,
    resolved_at: Option<String>,
    resolved_by: Option<String>,
    note: Option<String>,
}
#[derive(Debug, Clone, SurrealValue)]
struct AuditRecord {
    record_id: String,
    command: String,
    decision: String,
    rule_id: Option<String>,
    reason: String,
    actor: String,
    created_at: String,
}

#[derive(Clone)]
pub struct SurrealModRepository {
    engine: SurrealEngine,
}

impl SurrealModRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }
    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }
    fn rule(row: RuleRecord) -> ModRule {
        ModRule {
            id: row.record_id,
            name: row.name,
            origin: row.origin,
            position: row.position,
            command_pattern: row.command_pattern,
            argument_contains: row.argument_contains,
            action: row.action,
            reason: row.reason,
            enabled: row.enabled,
            created_at: row.created_at,
        }
    }
    fn hold(row: HoldRecord) -> ModHold {
        ModHold {
            id: row.record_id,
            command: row.command,
            arguments: row.arguments,
            rule_id: row.rule_id,
            reason: row.reason,
            state: row.state,
            created_at: row.created_at,
            resolved_at: row.resolved_at,
            resolved_by: row.resolved_by,
            note: row.note,
        }
    }
    fn audit(row: AuditRecord) -> ModAuditEntry {
        ModAuditEntry {
            id: row.record_id,
            command: row.command,
            decision: row.decision,
            rule_id: row.rule_id,
            reason: row.reason,
            actor: row.actor,
            created_at: row.created_at,
        }
    }
}

#[async_trait]
impl ModRepository for SurrealModRepository {
    async fn upsert_rule(
        &self,
        id: &str,
        name: &str,
        origin: &str,
        position: i64,
        command_pattern: &str,
        argument_contains: Option<&str>,
        action: &str,
        reason: &str,
    ) -> Result<ModRule> {
        let id = id.trim();
        let name = name.trim();
        let command_pattern = command_pattern.trim();
        let action = action.trim();
        if id.is_empty() || name.is_empty() || command_pattern.is_empty() {
            return Err(PhoenixError::Invalid(
                "a mod rule needs an identifier, name and command pattern".into(),
            ));
        }
        if !matches!(action, ACTION_HOLD | ACTION_DENY | ACTION_NOTE) {
            return Err(PhoenixError::Invalid(
                "a rule action must be `hold`, `deny` or `note`".into(),
            ));
        }
        let rows: Vec<RuleRecord> = self
            .engine
            .query_with(
                "UPSERT mod_rule:$id SET record_id = $id, name = $name, origin = $origin, position = $position, command_pattern = $pattern, argument_contains = $argument_contains, action = $action, reason = $reason, enabled = true, created_at = created_at ?? $now RETURN AFTER;",
                vec![
                    ("id", value(id.to_owned())),
                    ("name", value(name.to_owned())),
                    ("origin", value(origin.trim().to_owned())),
                    ("position", value(position)),
                    ("pattern", value(command_pattern.to_owned())),
                    ("argument_contains", optional(argument_contains.map(str::to_owned))),
                    ("action", value(action.to_owned())),
                    ("reason", value(reason.trim().to_owned())),
                    ("now", value(chrono::Utc::now().to_rfc3339())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        rows.into_iter().next().map(Self::rule).ok_or_else(|| {
            PhoenixError::Storage("SurrealDB did not return the upserted mod rule".into())
        })
    }

    async fn list_rules(&self, enabled_only: bool) -> Result<Vec<ModRule>> {
        let rows: Vec<RuleRecord> = self.engine.query_with(
            "SELECT * FROM mod_rule WHERE $all OR enabled = true ORDER BY position ASC, created_at ASC, record_id ASC;",
            vec![("all", value(!enabled_only))],).await.map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::rule).collect())
    }

    async fn remove_rule(&self, id: &str) -> Result<bool> {
        let rows: Vec<RuleRecord> = self
            .engine
            .query_with(
                "DELETE mod_rule WHERE record_id = $id RETURN BEFORE;",
                vec![("id", value(id.trim().to_owned()))],
            )
            .await
            .map_err(Self::storage)?;
        Ok(!rows.is_empty())
    }

    async fn enqueue_hold(
        &self,
        command: &str,
        arguments: &str,
        rule_id: &str,
        reason: &str,
    ) -> Result<ModHold> {
        let command = command.trim();
        if command.is_empty() {
            return Err(PhoenixError::Invalid(
                "a hold needs the command that was held".into(),
            ));
        }
        let row = HoldRecord {
            record_id: phoenix_core::EventId::new().to_string(),
            command: command.into(),
            arguments: arguments.into(),
            rule_id: rule_id.trim().into(),
            reason: reason.trim().into(),
            state: HOLD_HELD.into(),
            created_at: chrono::Utc::now().to_rfc3339(),
            resolved_at: None,
            resolved_by: None,
            note: None,
        };
        let _: Option<HoldRecord> = self
            .engine
            .db()
            .create(RecordId::new("mod_hold", row.record_id.clone()))
            .content(row.clone())
            .await
            .map_err(Self::storage)?;
        Ok(Self::hold(row))
    }

    async fn list_holds(&self, state: Option<&str>, limit: usize) -> Result<Vec<ModHold>> {
        let rows: Vec<HoldRecord> = self.engine.query_with(
            "SELECT * FROM mod_hold WHERE $state = NONE OR state = $state ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
            vec![("state", optional(state.map(str::to_owned))), ("limit", value(limit.clamp(1, 500) as i64))],)
            .await.map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::hold).collect())
    }

    async fn resolve_hold(
        &self,
        id: &str,
        resolved_by: &str,
        decision: &str,
        note: Option<&str>,
    ) -> Result<Option<ModHold>> {
        let decision = decision.trim();
        if decision != HOLD_APPROVED && decision != HOLD_RELEASED {
            return Err(PhoenixError::Invalid(
                "a hold is either approved or released".into(),
            ));
        }
        let rows: Vec<HoldRecord> = self.engine.query_with(
            "UPDATE mod_hold SET state = $decision, resolved_at = $now, resolved_by = $actor, note = $note WHERE record_id = $id AND state = $held RETURN AFTER;",
            vec![("decision", value(decision.to_owned())), ("now", value(chrono::Utc::now().to_rfc3339())),
                ("actor", value(resolved_by.trim().to_owned())), ("note", optional(note.map(str::to_owned))),
                ("id", value(id.trim().to_owned())), ("held", value(HOLD_HELD.to_owned()))],)
            .await.map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Self::hold))
    }

    async fn record_audit(
        &self,
        command: &str,
        decision: &str,
        rule_id: Option<&str>,
        reason: &str,
        actor: &str,
    ) -> Result<ModAuditEntry> {
        if command.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "an audit entry needs a command".into(),
            ));
        }
        let row = AuditRecord {
            record_id: phoenix_core::EventId::new().to_string(),
            command: command.trim().into(),
            decision: decision.trim().into(),
            rule_id: rule_id.map(str::to_owned),
            reason: reason.trim().into(),
            actor: actor.trim().into(),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let _: Option<AuditRecord> = self
            .engine
            .db()
            .create(RecordId::new("mod_audit", row.record_id.clone()))
            .content(row.clone())
            .await
            .map_err(Self::storage)?;
        Ok(Self::audit(row))
    }

    async fn list_audit(&self, limit: usize) -> Result<Vec<ModAuditEntry>> {
        let rows: Vec<AuditRecord> = self
            .engine
            .query_with(
                "SELECT * FROM mod_audit ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
                vec![("limit", value(limit.clamp(1, 500) as i64))],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::audit).collect())
    }
}
