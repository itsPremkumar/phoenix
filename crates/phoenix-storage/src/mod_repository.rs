//! Backend-neutral persistence contract for the mod policy kernel.

use async_trait::async_trait;
use phoenix_core::Result;

use crate::{
    mods::{ModAuditEntry, ModHold, ModRule},
    Store,
};

#[async_trait]
pub trait ModRepository: Send + Sync {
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
    ) -> Result<ModRule>;
    async fn list_rules(&self, enabled_only: bool) -> Result<Vec<ModRule>>;
    async fn remove_rule(&self, id: &str) -> Result<bool>;
    async fn enqueue_hold(
        &self,
        command: &str,
        arguments: &str,
        rule_id: &str,
        reason: &str,
    ) -> Result<ModHold>;
    async fn list_holds(&self, state: Option<&str>, limit: usize) -> Result<Vec<ModHold>>;
    async fn resolve_hold(
        &self,
        id: &str,
        resolved_by: &str,
        decision: &str,
        note: Option<&str>,
    ) -> Result<Option<ModHold>>;
    async fn record_audit(
        &self,
        command: &str,
        decision: &str,
        rule_id: Option<&str>,
        reason: &str,
        actor: &str,
    ) -> Result<ModAuditEntry>;
    async fn list_audit(&self, limit: usize) -> Result<Vec<ModAuditEntry>>;
}

#[async_trait]
impl ModRepository for Store {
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
        self.upsert_mod_rule(
            id,
            name,
            origin,
            position,
            command_pattern,
            argument_contains,
            action,
            reason,
        )
        .await
    }
    async fn list_rules(&self, enabled_only: bool) -> Result<Vec<ModRule>> {
        self.list_mod_rules(enabled_only).await
    }
    async fn remove_rule(&self, id: &str) -> Result<bool> {
        self.remove_mod_rule(id).await
    }
    async fn enqueue_hold(
        &self,
        command: &str,
        arguments: &str,
        rule_id: &str,
        reason: &str,
    ) -> Result<ModHold> {
        self.enqueue_mod_hold(command, arguments, rule_id, reason)
            .await
    }
    async fn list_holds(&self, state: Option<&str>, limit: usize) -> Result<Vec<ModHold>> {
        self.list_mod_holds(state, limit).await
    }
    async fn resolve_hold(
        &self,
        id: &str,
        resolved_by: &str,
        decision: &str,
        note: Option<&str>,
    ) -> Result<Option<ModHold>> {
        self.resolve_mod_hold(id, resolved_by, decision, note).await
    }
    async fn record_audit(
        &self,
        command: &str,
        decision: &str,
        rule_id: Option<&str>,
        reason: &str,
        actor: &str,
    ) -> Result<ModAuditEntry> {
        self.record_mod_audit(command, decision, rule_id, reason, actor)
            .await
    }
    async fn list_audit(&self, limit: usize) -> Result<Vec<ModAuditEntry>> {
        self.list_mod_audit(limit).await
    }
}
