//! The mod kernel's stored surfaces.
//!
//! Three things are stored: the ordered policy chain, the durable hold queue and the
//! audit ledger. The chain is the policy, the queue is what the chain held, and the
//! ledger is what the chain decided.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{Row, params};

/// The action a rule takes.
pub const ACTION_HOLD: &str = "hold";

/// The action a rule takes.
pub const ACTION_DENY: &str = "deny";

/// The action a rule takes.
pub const ACTION_NOTE: &str = "note";

/// The state of a hold nobody has acted on.
pub const HOLD_HELD: &str = "held";

/// The state of a hold that was let go.
pub const HOLD_RELEASED: &str = "released";

/// The state of a hold that was approved.
pub const HOLD_APPROVED: &str = "approved";

const RULE_COLUMNS: &str = "id, name, origin, position, command_pattern, argument_contains, action, reason, enabled, created_at";

const HOLD_COLUMNS: &str =
    "id, command, arguments, rule_id, reason, state, created_at, resolved_at, resolved_by, note";

const AUDIT_COLUMNS: &str = "id, command, decision, rule_id, reason, actor, created_at";

/// One rule of the ordered policy chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModRule {
    /// The rule's identifier.
    pub id: String,
    /// The name the rule is known by.
    pub name: String,
    /// The mod that contributed the rule.
    pub origin: String,
    /// The position in the chain.
    pub position: i64,
    /// The command the rule matches.
    pub command_pattern: String,
    /// The text the arguments must contain, when the rule constrains the arguments.
    pub argument_contains: Option<String>,
    /// `hold`, `deny` or `note`.
    pub action: String,
    /// Why the rule acts.
    pub reason: String,
    /// Whether the rule is in the chain.
    pub enabled: bool,
    /// When the rule was contributed.
    pub created_at: String,
}

impl ModRule {
    /// Whether the rule takes a hold.
    pub fn holds(&self) -> bool {
        self.action == ACTION_HOLD
    }

    /// Whether the rule denies.
    pub fn denies(&self) -> bool {
        self.action == ACTION_DENY
    }

    /// Whether the rule only notes.
    pub fn notes(&self) -> bool {
        self.action == ACTION_NOTE
    }
}

/// One item of the durable hold queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModHold {
    /// The hold's identifier.
    pub id: String,
    /// The command that was held.
    pub command: String,
    /// The arguments it was called with.
    pub arguments: String,
    /// The rule that held it.
    pub rule_id: String,
    /// Why it was held.
    pub reason: String,
    /// `held`, `released` or `approved`.
    pub state: String,
    /// When it was held.
    pub created_at: String,
    /// When it was acted on.
    pub resolved_at: Option<String>,
    /// Who acted on it.
    pub resolved_by: Option<String>,
    /// The note left when it was acted on.
    pub note: Option<String>,
}

/// One entry of the audit ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModAuditEntry {
    /// The entry's identifier.
    pub id: String,
    /// The command the decision was about.
    pub command: String,
    /// `allowed`, `held` or `denied`.
    pub decision: String,
    /// The rule that decided, when a rule decided.
    pub rule_id: Option<String>,
    /// The reason the decision was made.
    pub reason: String,
    /// Who or what made the decision.
    pub actor: String,
    /// When it was made.
    pub created_at: String,
}

/// Read one rule.
fn rule_row(row: &Row<'_>) -> rusqlite::Result<ModRule> {
    Ok(ModRule {
        id: row.get(0)?,
        name: row.get(1)?,
        origin: row.get(2)?,
        position: row.get(3)?,
        command_pattern: row.get(4)?,
        argument_contains: row.get(5)?,
        action: row.get(6)?,
        reason: row.get(7)?,
        enabled: row.get::<_, i64>(8)? != 0,
        created_at: row.get(9)?,
    })
}

/// Read one hold.
fn hold_row(row: &Row<'_>) -> rusqlite::Result<ModHold> {
    Ok(ModHold {
        id: row.get(0)?,
        command: row.get(1)?,
        arguments: row.get(2)?,
        rule_id: row.get(3)?,
        reason: row.get(4)?,
        state: row.get(5)?,
        created_at: row.get(6)?,
        resolved_at: row.get(7)?,
        resolved_by: row.get(8)?,
        note: row.get(9)?,
    })
}

/// Read one ledger entry.
fn audit_row(row: &Row<'_>) -> rusqlite::Result<ModAuditEntry> {
    Ok(ModAuditEntry {
        id: row.get(0)?,
        command: row.get(1)?,
        decision: row.get(2)?,
        rule_id: row.get(3)?,
        reason: row.get(4)?,
        actor: row.get(5)?,
        created_at: row.get(6)?,
    })
}

impl crate::Store {
    /// Contribute a rule to the ordered chain.
    ///
    /// A rule that is contributed again replaces the one that was there: the chain has
    /// one rule per identifier, so a mod that is reloaded does not double its effect.
    pub async fn upsert_mod_rule(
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
        if id.trim().is_empty() {
            return Err(PhoenixError::Invalid("a rule needs an identifier".into()));
        }
        if name.trim().is_empty() {
            return Err(PhoenixError::Invalid("a rule needs a name".into()));
        }
        if !matches!(action, ACTION_HOLD | ACTION_DENY | ACTION_NOTE) {
            return Err(PhoenixError::Invalid(format!(
                "a rule action must be `{ACTION_HOLD}`, `{ACTION_DENY}` or `{ACTION_NOTE}`"
            )));
        }
        if command_pattern.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a rule needs a command pattern; `*` matches every command".into(),
            ));
        }
        let created_at = chrono::Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        let stored_id = id.trim().to_string();
        let stored_name = name.trim().to_string();
        let stored_origin = origin.trim().to_string();
        let stored_pattern = command_pattern.trim().to_string();
        let stored_argument_contains = argument_contains.map(|value| value.to_string());
        let stored_action = action.trim().to_string();
        let stored_reason = reason.trim().to_string();
        let stored_created_at = created_at.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO mod_rules (id, name, origin, position, command_pattern, argument_contains, action, reason, enabled, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9) ON CONFLICT(id) DO UPDATE SET name = excluded.name, origin = excluded.origin, position = excluded.position, command_pattern = excluded.command_pattern, argument_contains = excluded.argument_contains, action = excluded.action, reason = excluded.reason, enabled = 1",
                        params![
                            stored_id,
                            stored_name,
                            stored_origin,
                            position,
                            stored_pattern,
                            stored_argument_contains,
                            stored_action,
                            stored_reason,
                            stored_created_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(ModRule {
            id: id.trim().to_string(),
            name: name.trim().to_string(),
            origin: origin.trim().to_string(),
            position,
            command_pattern: command_pattern.trim().to_string(),
            argument_contains: argument_contains.map(|value| value.to_string()),
            action: action.trim().to_string(),
            reason: reason.trim().to_string(),
            enabled: true,
            created_at,
        })
    }

    /// The chain, in the order it is read.
    pub async fn list_mod_rules(&self, enabled_only: bool) -> Result<Vec<ModRule>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {RULE_COLUMNS} FROM mod_rules WHERE (?1 = 0 OR enabled = 1) ORDER BY position ASC, created_at ASC, rowid ASC"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![if enabled_only { 1 } else { 0 }], rule_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Remove a rule from the chain.
    pub async fn remove_mod_rule(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let removed = connection
                    .execute("DELETE FROM mod_rules WHERE id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(removed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Put a held command in the durable queue.
    pub async fn enqueue_mod_hold(
        &self,
        command: &str,
        arguments: &str,
        rule_id: &str,
        reason: &str,
    ) -> Result<ModHold> {
        if command.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a hold needs the command that was held".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_command = command.trim().to_string();
        let stored_arguments = arguments.to_string();
        let stored_rule = rule_id.trim().to_string();
        let stored_reason = reason.trim().to_string();
        let stored_created_at = created_at.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO mod_holds (id, command, arguments, rule_id, reason, state, created_at) VALUES (?1, ?2, ?3, ?4, ?5, 'held', ?6)",
                        params![
                            stored_id,
                            stored_command,
                            stored_arguments,
                            stored_rule,
                            stored_reason,
                            stored_created_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(ModHold {
            id,
            command: command.trim().to_string(),
            arguments: arguments.to_string(),
            rule_id: rule_id.trim().to_string(),
            reason: reason.trim().to_string(),
            state: HOLD_HELD.to_string(),
            created_at,
            resolved_at: None,
            resolved_by: None,
            note: None,
        })
    }

    /// The hold queue, newest first.
    pub async fn list_mod_holds(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ModHold>> {
        let pool = self.pool.clone();
        let state_filter = state_filter.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {HOLD_COLUMNS} FROM mod_holds WHERE (?1 IS NULL OR state = ?1) ORDER BY created_at DESC, rowid DESC LIMIT ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![state_filter, limit.clamp(1, 500) as i64], hold_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Act on a hold.
    ///
    /// The decision is `approved` or `released`. A hold that nobody acts on stays in the
    /// queue: it is not dropped, and it is not acted on by the system either.
    pub async fn resolve_mod_hold(
        &self,
        id: &str,
        resolved_by: &str,
        decision: &str,
        note: Option<&str>,
    ) -> Result<Option<ModHold>> {
        let decision = decision.trim().to_string();
        if decision != HOLD_APPROVED && decision != HOLD_RELEASED {
            return Err(PhoenixError::Invalid(
                "a hold is either approved or released".into(),
            ));
        }
        let pool = self.pool.clone();
        let id = id.trim().to_string();
        let resolved_by = resolved_by.trim().to_string();
        let note = note.map(|value| value.to_string());
        let resolved_at = chrono::Utc::now().to_rfc3339();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE mod_holds SET state = ?2, resolved_at = ?3, resolved_by = ?4, note = ?5 WHERE id = ?1 AND state = 'held'",
                        params![id, decision, resolved_at, resolved_by, note],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if changed == 0 {
                    return Ok(None);
                }
                let mut statement = connection
                    .prepare(&format!("SELECT {HOLD_COLUMNS} FROM mod_holds WHERE id = ?1"))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    Some(row) => Ok(Some(
                        hold_row(row).map_err(|error| PhoenixError::Storage(error.to_string()))?,
                    )),
                    None => Ok(None),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Write one entry to the audit ledger.
    pub async fn record_mod_audit(
        &self,
        command: &str,
        decision: &str,
        rule_id: Option<&str>,
        reason: &str,
        actor: &str,
    ) -> Result<ModAuditEntry> {
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_command = command.trim().to_string();
        let stored_decision = decision.trim().to_string();
        let stored_rule = rule_id.map(|value| value.to_string());
        let stored_reason = reason.trim().to_string();
        let stored_actor = actor.trim().to_string();
        let stored_created_at = created_at.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO mod_audit (id, command, decision, rule_id, reason, actor, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        params![
                            stored_id,
                            stored_command,
                            stored_decision,
                            stored_rule,
                            stored_reason,
                            stored_actor,
                            stored_created_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(ModAuditEntry {
            id,
            command: command.trim().to_string(),
            decision: decision.trim().to_string(),
            rule_id: rule_id.map(|value| value.to_string()),
            reason: reason.trim().to_string(),
            actor: actor.trim().to_string(),
            created_at,
        })
    }

    /// The audit ledger, newest first.
    pub async fn list_mod_audit(&self, limit: usize) -> Result<Vec<ModAuditEntry>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {AUDIT_COLUMNS} FROM mod_audit ORDER BY created_at DESC, rowid DESC LIMIT ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![limit.clamp(1, 500) as i64], audit_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn the_chain_is_read_in_order_and_a_rule_is_replaced_not_doubled() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("mods.db")).unwrap();
        store
            .upsert_mod_rule(
                "r2",
                "second",
                "mod-a",
                2,
                "fs_*",
                None,
                ACTION_HOLD,
                "hold writes",
            )
            .await
            .unwrap();
        store
            .upsert_mod_rule(
                "r1",
                "first",
                "mod-b",
                1,
                "*",
                None,
                ACTION_NOTE,
                "note everything",
            )
            .await
            .unwrap();
        store
            .upsert_mod_rule(
                "r1",
                "first again",
                "mod-b",
                1,
                "*",
                None,
                ACTION_NOTE,
                "note everything",
            )
            .await
            .unwrap();
        let rules = store.list_mod_rules(true).await.unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].id, "r1");
        assert_eq!(rules[1].id, "r2");
        assert_eq!(rules[0].name, "first again");
    }

    #[tokio::test]
    async fn a_hold_is_queued_and_acted_on() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("mods.db")).unwrap();
        let hold = store
            .enqueue_mod_hold("fs_write", "{\"path\":\"a\"}", "r1", "writes need review")
            .await
            .unwrap();
        assert_eq!(hold.state, HOLD_HELD);
        assert_eq!(
            store
                .list_mod_holds(Some(HOLD_HELD), 10)
                .await
                .unwrap()
                .len(),
            1
        );
        let resolved = store
            .resolve_mod_hold(&hold.id, "operator", HOLD_APPROVED, Some("looked at it"))
            .await
            .unwrap()
            .expect("the hold is there to act on");
        assert_eq!(resolved.state, HOLD_APPROVED);
        assert!(
            store
                .list_mod_holds(Some(HOLD_HELD), 10)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn the_ledger_records_every_decision() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("mods.db")).unwrap();
        store
            .record_mod_audit(
                "fs_write",
                "held",
                Some("r1"),
                "writes need review",
                "kernel",
            )
            .await
            .unwrap();
        store
            .record_mod_audit("fs_read", "allowed", None, "no rule matched", "kernel")
            .await
            .unwrap();
        let entries = store.list_mod_audit(10).await.unwrap();
        assert_eq!(entries.len(), 2);
    }

    #[tokio::test]
    async fn an_unknown_action_is_refused() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("mods.db")).unwrap();
        assert!(
            store
                .upsert_mod_rule("r1", "one", "mod", 1, "*", None, "explode", "why")
                .await
                .is_err()
        );
    }
}
