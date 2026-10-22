//! The mod kernel's evaluation.
//!
//! The chain is read in order. The first rule that holds or denies a command decides;
//! the rules after it are still read and recorded, because a reader of the ledger has to
//! be able to see what the chain would have said. A rule that only notes adds a note and
//! decides nothing.
//!
//! When no rule decides, the command is allowed. The chain is a policy about what needs
//! attention, not a default-deny wall: a chain with no rules allows everything, and the
//! ledger says so.

use phoenix_storage::mods::{ModRule, ACTION_DENY, ACTION_HOLD, ACTION_NOTE};
use serde::{Deserialize, Serialize};

/// What the chain decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModDecision {
    /// The command may proceed.
    Allow,
    /// The command is queued for a person.
    Hold,
    /// The command is refused.
    Deny,
}

impl ModDecision {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            ModDecision::Allow => "allowed",
            ModDecision::Hold => "held",
            ModDecision::Deny => "denied",
        }
    }
}

/// One rule's step in the trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModTraceStep {
    /// The rule's identifier.
    pub rule_id: String,
    /// The rule's name.
    pub name: String,
    /// The mod that contributed the rule.
    pub origin: String,
    /// Whether the rule matched the command.
    pub matched: bool,
    /// What the rule does.
    pub action: String,
    /// Why the rule does it.
    pub reason: String,
}

/// The chain's verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModVerdict {
    /// What was decided.
    pub decision: ModDecision,
    /// The rule that decided, when a rule decided.
    pub rule_id: Option<String>,
    /// Why the decision was made.
    pub reason: String,
    /// The notes the rules that only note left.
    pub notes: Vec<String>,
    /// Every rule that was read, in order.
    pub trace: Vec<ModTraceStep>,
}

impl ModVerdict {
    /// Whether the command may proceed.
    pub fn is_allowed(&self) -> bool {
        self.decision == ModDecision::Allow
    }
}

/// Whether a command pattern matches a command.
///
/// `*` matches every command. A trailing `*` matches every command that starts with
/// the text before it. Nothing else is a wildcard: a pattern is a prefix or it is the
/// whole name.
pub fn matches_pattern(pattern: &str, command: &str) -> bool {
    let pattern = pattern.trim();
    if pattern == "*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        return command.starts_with(prefix);
    }
    pattern == command
}

/// Whether a rule matches a command and its arguments.
pub fn matches(rule: &ModRule, command: &str, arguments: &str) -> bool {
    if !matches_pattern(&rule.command_pattern, command) {
        return false;
    }
    match rule.argument_contains.as_deref().map(str::trim) {
        Some(text) if !text.is_empty() => arguments.contains(text),
        _ => true,
    }
}

/// Read the chain against a command.
///
/// The chain is read in the order it was given. The first rule that holds or denies
/// decides; the rules after it are recorded but do not change the decision.
pub fn evaluate(rules: &[ModRule], command: &str, arguments: &str) -> ModVerdict {
    let mut trace = Vec::with_capacity(rules.len());
    let mut notes = Vec::new();
    let mut decision: Option<(ModDecision, String, String)> = None;

    for rule in rules {
        if !rule.enabled {
            continue;
        }
        let matched = matches(rule, command, arguments);
        if matched {
            match rule.action.as_str() {
                ACTION_HOLD if decision.is_none() => {
                    decision = Some((
                        ModDecision::Hold,
                        rule.id.clone(),
                        rule.reason.clone(),
                    ));
                }
                ACTION_DENY if decision.is_none() => {
                    decision = Some((
                        ModDecision::Deny,
                        rule.id.clone(),
                        rule.reason.clone(),
                    ));
                }
                ACTION_NOTE => {
                    notes.push(format!("{}: {}", rule.name, rule.reason));
                }
                _ => {}
            }
        }
        trace.push(ModTraceStep {
            rule_id: rule.id.clone(),
            name: rule.name.clone(),
            origin: rule.origin.clone(),
            matched,
            action: rule.action.clone(),
            reason: rule.reason.clone(),
        });
    }

    match decision {
        Some((decision, rule_id, reason)) => ModVerdict {
            decision,
            rule_id: Some(rule_id),
            reason,
            notes,
            trace,
        },
        None => ModVerdict {
            decision: ModDecision::Allow,
            rule_id: None,
            reason: if rules.is_empty() {
                "the chain is empty, so nothing decided".to_string()
            } else {
                "no rule in the chain decided".to_string()
            },
            notes,
            trace,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_storage::mods::{ModRule, ACTION_DENY, ACTION_HOLD, ACTION_NOTE};

    fn rule(id: &str, position: i64, pattern: &str, action: &str) -> ModRule {
        ModRule {
            id: id.to_string(),
            name: id.to_string(),
            origin: "mod".to_string(),
            position,
            command_pattern: pattern.to_string(),
            argument_contains: None,
            action: action.to_string(),
            reason: format!("{id} says so"),
            enabled: true,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn the_first_rule_that_decides_wins() {
        let rules = vec![
            rule("a", 1, "*", ACTION_NOTE),
            rule("b", 2, "fs_*", ACTION_HOLD),
            rule("c", 3, "fs_*", ACTION_DENY),
        ];
        let verdict = evaluate(&rules, "fs_write", "{}");
        assert_eq!(verdict.decision, ModDecision::Hold);
        assert_eq!(verdict.rule_id.as_deref(), Some("b"));
        // The rule after the deciding one is still read and recorded.
        assert_eq!(verdict.trace.len(), 3);
        assert!(verdict.trace[2].matched);
    }

    #[test]
    fn a_rule_that_only_notes_does_not_decide() {
        let rules = vec![rule("a", 1, "*", ACTION_NOTE)];
        let verdict = evaluate(&rules, "fs_read", "{}");
        assert_eq!(verdict.decision, ModDecision::Allow);
        assert_eq!(verdict.notes.len(), 1);
    }

    #[test]
    fn an_empty_chain_allows_and_says_so() {
        let verdict = evaluate(&[], "fs_write", "{}");
        assert!(verdict.is_allowed());
        assert!(verdict.reason.contains("chain is empty"));
    }

    #[test]
    fn a_trailing_star_matches_a_prefix() {
        assert!(matches_pattern("fs_*", "fs_write"));
        assert!(!matches_pattern("fs_*", "shell_exec"));
        assert!(matches_pattern("*", "anything"));
        assert!(matches_pattern("fs_write", "fs_write"));
        assert!(!matches_pattern("fs_write", "fs_write2"));
    }

    #[test]
    fn a_disabled_rule_is_not_read() {
        let mut rules = vec![rule("a", 1, "*", ACTION_DENY)];
        rules[0].enabled = false;
        let verdict = evaluate(&rules, "fs_write", "{}");
        assert!(verdict.is_allowed());
        assert!(verdict.trace.is_empty());
    }
}
