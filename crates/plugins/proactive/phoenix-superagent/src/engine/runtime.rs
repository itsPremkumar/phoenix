//! Host/runtime contracts and durable correlation, not an agent implementation.

use serde::{Deserialize, Serialize};

fn local_scope() -> String {
    "local".into()
}

/// Explicit owner/workspace/project identity. Source-local actors never become
/// host owners; the authenticated host selects this scope.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RuntimeScope {
    #[serde(default = "local_scope")]
    pub owner_id: String,
    #[serde(default = "local_scope")]
    pub workspace: String,
    #[serde(default = "local_scope")]
    pub project: String,
}

impl Default for RuntimeScope {
    fn default() -> Self {
        Self {
            owner_id: local_scope(),
            workspace: local_scope(),
            project: local_scope(),
        }
    }
}

impl RuntimeScope {
    pub fn validate(&self) -> Result<(), String> {
        for value in [&self.owner_id, &self.workspace, &self.project] {
            if value.trim().is_empty() || value.len() > 128 || value.chars().any(char::is_control) {
                return Err(
                    "runtime owner/workspace/project must contain 1..=128 non-control bytes".into(),
                );
            }
        }
        Ok(())
    }

    pub fn is_legacy_local(&self) -> bool {
        self == &Self::default()
    }

    pub fn key(&self, domain: &str, id: &str) -> String {
        crate::ids::key(&[domain, &self.owner_id, &self.workspace, &self.project, id])
    }
}

/// Immutable correlation from an accepted ticket/assignment to an actual
/// canonical run. The host writes this before model/tool execution.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AssignmentRuntimeBinding {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub ticket_id: String,
    #[serde(default)]
    pub assignment_id: String,
    #[serde(default)]
    pub thread_id: String,
    #[serde(default)]
    pub run_id: String,
    #[serde(default)]
    pub scope: RuntimeScope,
    #[serde(default)]
    pub policy_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default)]
    pub at: String,
}

impl AssignmentRuntimeBinding {
    pub fn validate(&self) -> Result<(), String> {
        self.scope.validate()?;
        if self.ticket_id.is_empty()
            || self.assignment_id.is_empty()
            || self.thread_id.parse::<phoenix_core::ThreadId>().is_err()
            || self.run_id.parse::<phoenix_core::RunId>().is_err()
            || self.policy_version.trim().is_empty()
        {
            return Err("runtime binding requires a ticket, assignment, canonical thread/run and sealed policy version".into());
        }
        Ok(())
    }
}

/// A view over the canonical usage repository. These values are not a second
/// cost ledger and cannot be supplied by a model report.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TicketUsage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cost_micros: u64,
    #[serde(default)]
    pub model_steps: u64,
    #[serde(default)]
    pub tool_calls: u64,
    #[serde(default)]
    pub cost_is_known: bool,
    #[serde(default)]
    pub run_ids: Vec<String>,
}

#[async_trait::async_trait]
pub trait RuntimeReadModel: Send + Sync {
    async fn ticket_usage(&self, ticket_id: &str) -> Result<TicketUsage, String>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContextEvidence {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub references: Vec<String>,
    #[serde(default)]
    pub memory_available: bool,
    #[serde(default)]
    pub vector_available: bool,
    #[serde(default)]
    pub graph_available: bool,
    #[serde(default)]
    pub unavailable: Vec<String>,
}

#[async_trait::async_trait]
pub trait ContextProvider: Send + Sync {
    fn memory_ready(&self) -> bool;
    async fn recall(
        &self,
        scope: &RuntimeScope,
        query: &str,
        max_bytes: usize,
    ) -> Result<ContextEvidence, String>;
    async fn index_retrospective(
        &self,
        scope: &RuntimeScope,
        record: &crate::retrospective::RetrospectiveRecord,
    ) -> Result<(), String>;
    async fn record_rule_feedback(
        &self,
        _scope: &RuntimeScope,
        _audit: &crate::storage::repository::ShadowAuditRecord,
    ) -> Result<(), String> {
        Ok(())
    }
    async fn rule_suggestions(
        &self,
        _scope: &RuntimeScope,
        _audits: &[crate::storage::repository::ShadowAuditRecord],
    ) -> Result<serde_json::Value, String> {
        Ok(serde_json::json!([]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_scope_defaults_preserve_local_records() {
        let scope: RuntimeScope = serde_json::from_str("{}").unwrap();
        assert_eq!(scope, RuntimeScope::default());
        scope.validate().unwrap();
    }

    #[test]
    fn scope_keys_separate_projects_and_owners() {
        let local = RuntimeScope::default();
        let project = RuntimeScope {
            project: "other".into(),
            ..local.clone()
        };
        let owner = RuntimeScope {
            owner_id: "other".into(),
            ..local.clone()
        };
        assert_ne!(local.key("ticket", "same"), project.key("ticket", "same"));
        assert_ne!(local.key("ticket", "same"), owner.key("ticket", "same"));
    }

    #[test]
    fn invalid_scope_and_unbound_correlation_are_refused() {
        assert!(RuntimeScope {
            owner_id: "\n".into(),
            ..Default::default()
        }
        .validate()
        .is_err());
        assert!(AssignmentRuntimeBinding::default().validate().is_err());
        let binding = AssignmentRuntimeBinding {
            ticket_id: "ticket".into(),
            assignment_id: "assignment".into(),
            thread_id: phoenix_core::ThreadId::new().to_string(),
            run_id: phoenix_core::RunId::new().to_string(),
            policy_version: "sealed".into(),
            ..Default::default()
        };
        binding.validate().unwrap();
    }
}
