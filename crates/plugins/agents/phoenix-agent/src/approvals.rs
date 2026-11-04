//! Session-scoped, in-memory approval grants (Codex parity: the session approval store).
//!
//! A grant covers canonical approval keys — the exact command words of a `shell_exec` or
//! `exec_command` call, one
//! file path per `apply_patch` hunk, the escalated-permissions marker, or an exact tool call —
//! and lives only in memory, scoped to one thread for the life of the process. Nothing here is
//! ever persisted, so restarting forgets every grant. Operator denials are never grants: they
//! cannot make a later identical call skip review.

use std::collections::HashMap;
use std::sync::Mutex;

use phoenix_core::ToolCall;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Digest;

/// The reviewer's stance on one requested call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewDecision {
    /// The call may run exactly once.
    Approved,
    /// The call may run and its keys stay granted for the session.
    ApprovedForSession,
    /// The call must not run.
    Denied,
}

/// A reviewer that may decide an approval request.
///
/// The agent consults the reviewer before a call is parked for an operator: a reviewer
/// that approves lets the call run, a reviewer that denies ends it, and only the calls the
/// reviewer could not decide reach the operator. A reviewer that fails must deny.
pub trait ApprovalReviewer: Send + Sync {
    /// Review one approval request.
    fn review(
        &self,
        call: &ToolCall,
        reason: &str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ReviewDecision> + Send + '_>>;
}

/// What one session grant covers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalKey {
    /// Exact canonical command words of one shell call (`shell_exec` or `exec_command`).
    ExecCommand(Vec<String>),
    /// One file path touched by an `apply_patch` call (Codex keys patch approvals per path).
    ApplyPatchFile(String),
    /// Escalated shell permissions (`sandbox_permissions = require_escalated`).
    Escalation,
    /// Fallback for tools without a more specific key: the exact call, by tool and argument
    /// digest.
    Call { tool: String, digest: String },
}

impl ApprovalKey {
    fn store_key(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| format!("{self:?}"))
    }
}

/// The canonical approval keys of one model tool call, in a stable order.
pub fn approval_keys(call: &ToolCall) -> Vec<ApprovalKey> {
    match call.name.as_str() {
        "shell_exec" | "exec_command" => {
            let mut keys = Vec::new();
            if let Some(command) = phoenix_tools::shell_command_words(&call.arguments) {
                keys.push(ApprovalKey::ExecCommand(command));
            }
            if phoenix_tools::requests_escalation(&call.arguments) {
                keys.push(ApprovalKey::Escalation);
            }
            if keys.is_empty() {
                keys.push(fallback_key(call));
            }
            keys
        }
        "apply_patch" => {
            let paths = call
                .arguments
                .get("patch")
                .and_then(Value::as_str)
                .and_then(|patch| phoenix_apply_patch::patch_paths(patch).ok());
            match paths {
                Some(paths) if !paths.is_empty() => {
                    paths.into_iter().map(ApprovalKey::ApplyPatchFile).collect()
                }
                _ => vec![fallback_key(call)],
            }
        }
        "request_permissions" => {
            let mut keys = Vec::new();
            if let Some(items) = call.arguments.get("permissions").and_then(Value::as_array) {
                for permission in items.iter().filter_map(Value::as_str) {
                    if permission == "escalated_shell" {
                        keys.push(ApprovalKey::Escalation);
                    } else {
                        keys.push(ApprovalKey::Call {
                            tool: format!("{}.{permission}", call.name),
                            digest: digest(permission),
                        });
                    }
                }
            }
            if keys.is_empty() {
                keys.push(fallback_key(call));
            }
            keys
        }
        _ => vec![fallback_key(call)],
    }
}

fn digest(value: &str) -> String {
    hex::encode(sha2::Sha256::digest(value.as_bytes()))
}

fn fallback_key(call: &ToolCall) -> ApprovalKey {
    let digest = serde_json::to_vec(&call.arguments)
        .map(|encoded| hex::encode(sha2::Sha256::digest(encoded)))
        .unwrap_or_default();
    ApprovalKey::Call {
        tool: call.name.clone(),
        digest,
    }
}

/// In-memory session grants, scoped per thread. `Default` and `new` start empty: nothing is ever
/// loaded from disk, so a new process has no grants.
#[derive(Default)]
pub struct ApprovalStore {
    grants: Mutex<HashMap<String, ()>>,
}

impl ApprovalStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn slot(scope: &str, key: &ApprovalKey) -> String {
        format!("{scope}\u{0}{}", key.store_key())
    }

    /// Whether this exact key is granted for this session scope.
    pub fn is_granted(&self, scope: &str, key: &ApprovalKey) -> bool {
        self.grants
            .lock()
            .map(|grants| grants.contains_key(&Self::slot(scope, key)))
            .unwrap_or(false)
    }

    /// Whether every key is granted for this session scope. An empty key list is never covered,
    /// so a call without canonical keys always needs an explicit decision.
    pub fn covered(&self, scope: &str, keys: &[ApprovalKey]) -> bool {
        !keys.is_empty() && keys.iter().all(|key| self.is_granted(scope, key))
    }

    /// Keep a session grant for every key.
    pub fn record_session_grant(&self, scope: &str, keys: &[ApprovalKey]) {
        if let Ok(mut grants) = self.grants.lock() {
            for key in keys {
                grants.insert(Self::slot(scope, key), ());
            }
        }
    }

    /// Number of granted keys across every scope (test/observability aid).
    pub fn len(&self) -> usize {
        self.grants.lock().map(|grants| grants.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The parsed answer of one auto-review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewAnswer {
    pub decision: ReviewDecision,
    pub reason: String,
}

/// Parse one auto-review reply. The reviewer must answer with a JSON object; anything
/// unparseable or unknown fails closed with a denial.
pub fn parse_review_answer(content: &str) -> ReviewAnswer {
    fn denied(reason: impl Into<String>) -> ReviewAnswer {
        ReviewAnswer {
            decision: ReviewDecision::Denied,
            reason: reason.into(),
        }
    }
    #[derive(Deserialize)]
    struct Raw {
        decision: String,
        #[serde(default)]
        reason: Option<String>,
    }
    let trimmed = content.trim();
    let candidates: [Option<&str>; 2] = [
        Some(trimmed),
        trimmed
            .find('{')
            .zip(trimmed.rfind('}'))
            .filter(|(start, end)| start < end)
            .map(|(start, end)| &trimmed[start..=end]),
    ];
    let raw = candidates
        .into_iter()
        .flatten()
        .find_map(|candidate| serde_json::from_str::<Raw>(candidate).ok());
    let Some(raw) = raw else {
        return denied("auto-review did not produce a usable decision; the call was denied");
    };
    let decision = match raw.decision.trim().to_ascii_lowercase().as_str() {
        "approve" | "approved" => ReviewDecision::Approved,
        "approve_for_session" | "approved_for_session" => ReviewDecision::ApprovedForSession,
        "deny" | "denied" => ReviewDecision::Denied,
        _ => {
            return denied("auto-review did not produce a usable decision; the call was denied");
        }
    };
    let reason = raw
        .reason
        .filter(|reason| !reason.trim().is_empty())
        .unwrap_or_else(|| match decision {
            ReviewDecision::Denied => "the auto-reviewer denied the call".to_string(),
            _ => "the auto-reviewer approved the call".to_string(),
        });
    ReviewAnswer { decision, reason }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(name: &str, arguments: Value) -> ToolCall {
        ToolCall {
            id: "call-1".into(),
            name: name.into(),
            arguments,
        }
    }

    #[test]
    fn shell_keys_cover_the_exact_command_and_escalation() {
        let plain = approval_keys(&call(
            "shell_exec",
            json!({"program":"cargo","args":["test"]}),
        ));
        assert_eq!(
            plain,
            vec![ApprovalKey::ExecCommand(vec![
                "cargo".into(),
                "test".into()
            ])]
        );
        let escalated = approval_keys(&call(
            "shell_exec",
            json!({"program":"cargo","args":["test"],"sandbox_permissions":"require_escalated"}),
        ));
        assert_eq!(
            escalated,
            vec![
                ApprovalKey::ExecCommand(vec!["cargo".into(), "test".into()]),
                ApprovalKey::Escalation
            ]
        );
        // `exec_command` shares the shell key space, so a session grant carries across transports.
        let managed = approval_keys(&call(
            "exec_command",
            json!({"program":"cargo","args":["test"],"yield_time_ms":250}),
        ));
        assert_eq!(
            managed,
            vec![ApprovalKey::ExecCommand(vec![
                "cargo".into(),
                "test".into()
            ])]
        );
    }

    #[test]
    fn patch_keys_cover_every_file_and_move_target() {
        let patch = "*** Begin Patch\n*** Update File: a.txt\n*** Move to: b.txt\n-old\n+new\n*** Delete File: c.txt\n*** End Patch\n";
        assert_eq!(
            approval_keys(&call("apply_patch", json!({"patch":patch}))),
            vec![
                ApprovalKey::ApplyPatchFile("a.txt".into()),
                ApprovalKey::ApplyPatchFile("b.txt".into()),
                ApprovalKey::ApplyPatchFile("c.txt".into())
            ]
        );
        // A malformed patch falls back to the exact-call key instead of guessing paths.
        assert!(matches!(
            approval_keys(&call("apply_patch", json!({"patch":"not a patch"}))).as_slice(),
            [ApprovalKey::Call { .. }]
        ));
    }

    #[test]
    fn permission_requests_map_escalated_shell_to_the_escalation_key() {
        let keys = approval_keys(&call(
            "request_permissions",
            json!({"permissions":["escalated_shell"]}),
        ));
        assert_eq!(keys, vec![ApprovalKey::Escalation]);
    }

    #[test]
    fn other_tools_key_on_their_exact_arguments() {
        let first = approval_keys(&call("fs_write", json!({"path":"a.txt","content":"x"})));
        let second = approval_keys(&call("fs_write", json!({"path":"a.txt","content":"y"})));
        assert!(matches!(first.as_slice(), [ApprovalKey::Call { tool, .. }] if tool == "fs_write"));
        assert_ne!(first, second);
    }

    #[test]
    fn grants_are_scoped_to_one_thread_and_never_empty_covered() {
        let store = ApprovalStore::new();
        let keys = vec![ApprovalKey::ApplyPatchFile("a.txt".into())];
        assert!(!store.covered("thread-a", &keys));
        assert!(!store.covered("thread-a", &[]));
        store.record_session_grant("thread-a", &keys);
        assert!(store.covered("thread-a", &keys));
        assert!(!store.covered("thread-b", &keys));
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn auto_review_answers_parse_strictly_from_json_and_fail_closed() {
        let approved = parse_review_answer(r#"{"decision":"approve","reason":"routine test run"}"#);
        assert_eq!(approved.decision, ReviewDecision::Approved);
        assert_eq!(approved.reason, "routine test run");
        let session = parse_review_answer(
            "```json\n{\"decision\":\"approved_for_session\",\"reason\":\"bounded\"}\n```",
        );
        assert_eq!(session.decision, ReviewDecision::ApprovedForSession);
        let denied = parse_review_answer(r#"{"decision":"deny","reason":"deletes data"}"#);
        assert_eq!(denied.decision, ReviewDecision::Denied);
        assert_eq!(denied.reason, "deletes data");
        for garbage in ["", "sure, go ahead", r#"{"decision":"maybe"}"#] {
            let answer = parse_review_answer(garbage);
            assert_eq!(answer.decision, ReviewDecision::Denied);
            assert!(answer.reason.contains("usable decision"));
        }
    }
}
