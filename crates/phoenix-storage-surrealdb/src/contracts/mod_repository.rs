//! Mod policy rules, durable hold decisions, and audit repository contract.

use crate::mods::{ModAuditEntry, ModHold, ModRule};
use async_trait::async_trait;
use phoenix_core::Result;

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
