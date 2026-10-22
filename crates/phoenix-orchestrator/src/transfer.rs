//! The cross-domain and cross-model transfer tests.
//!
//! A transfer test asks whether a change that was learned somewhere still holds
//! somewhere else. That question is only worth asking when the somewhere else is really
//! somewhere else, and the ways it is usually not are enumerable:
//!
//! * **Domain isolation.** Two cases in the same comparison must not share a domain,
//!   or the transfer test measures one domain twice.
//! * **Runtime isolation.** They must not share a runtime either, or the second case
//!   runs inside the first one's state.
//! * **Tool-schema isolation.** They must not share a tool schema, or the second case
//!   has the first case's tools.
//! * **Expiry exclusion.** A case that has expired is excluded and named.
//! * **Held-out task separation.** A case that uses a held-out task is a leak: the
//!   held-out tasks are the ones reserved for the final comparison.
//!
//! A leak is reported, not scored. A test that is not a test does not get a number.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// One case of a transfer suite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferCase {
    /// The case's identifier.
    pub id: String,
    /// The comparison the case belongs to.
    pub group: String,
    /// The domain the case runs in.
    pub domain: String,
    /// The model the case runs against.
    pub model: String,
    /// The runtime the case runs in.
    pub runtime: String,
    /// The tool schema the case runs with.
    pub tool_schema: String,
    /// The tasks the case runs.
    pub task_ids: Vec<String>,
    /// When the case expires, in seconds since the epoch.
    #[serde(default)]
    pub expires_at: Option<i64>,
}

impl TransferCase {
    /// A case.
    pub fn new(id: impl Into<String>, group: impl Into<String>, domain: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            group: group.into(),
            domain: domain.into(),
            model: String::new(),
            runtime: String::new(),
            tool_schema: String::new(),
            task_ids: Vec::new(),
            expires_at: None,
        }
    }
}

/// The report of the isolation check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolationReport {
    /// The cases that share a domain with another case in their comparison.
    pub domain_leaks: Vec<String>,
    /// The cases that share a runtime with another case in their comparison.
    pub runtime_leaks: Vec<String>,
    /// The cases that share a tool schema with another case in their comparison.
    pub tool_schema_leaks: Vec<String>,
    /// The cases that have expired and are excluded.
    pub expired: Vec<String>,
    /// The cases that use a held-out task.
    pub held_out_leaks: Vec<String>,
    /// Whether the suite is a test at all.
    pub clean: bool,
}

impl IsolationReport {
    /// The JSON shape of the report.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "clean": self.clean,
            "domain_leaks": self.domain_leaks,
            "runtime_leaks": self.runtime_leaks,
            "tool_schema_leaks": self.tool_schema_leaks,
            "expired": self.expired,
            "held_out_leaks": self.held_out_leaks,
        })
    }
}

/// Check that a transfer suite really transfers.
///
/// The cases that are excluded are the ones that expired; the rest are checked against
/// each other within their comparison.
pub fn check_isolation(
    cases: &[TransferCase],
    held_out: &[String],
    now: i64,
) -> IsolationReport {
    let held_out: BTreeSet<&str> = held_out.iter().map(|task| task.as_str()).collect();
    let mut expired: Vec<String> = Vec::new();
    let mut held_out_leaks: Vec<String> = Vec::new();
    let mut live: Vec<&TransferCase> = Vec::new();

    for case in cases {
        if let Some(expires_at) = case.expires_at {
            if expires_at <= now {
                expired.push(case.id.clone());
                continue;
            }
        }
        if case
            .task_ids
            .iter()
            .any(|task| held_out.contains(task.as_str()))
        {
            held_out_leaks.push(case.id.clone());
        }
        live.push(case);
    }

    // The comparisons are grouped; within a group nothing may be shared.
    let mut by_group: BTreeMap<&str, Vec<&TransferCase>> = BTreeMap::new();
    for case in &live {
        by_group.entry(case.group.as_str()).or_default().push(case);
    }

    let mut domain_leaks: Vec<String> = Vec::new();
    let mut runtime_leaks: Vec<String> = Vec::new();
    let mut tool_schema_leaks: Vec<String> = Vec::new();
    for group in by_group.values() {
        for (index, case) in group.iter().enumerate() {
            for other in group.iter().skip(index + 1) {
                if !case.domain.is_empty() && case.domain == other.domain {
                    domain_leaks.push(case.id.clone());
                    domain_leaks.push(other.id.clone());
                }
                if !case.runtime.is_empty() && case.runtime == other.runtime {
                    runtime_leaks.push(case.id.clone());
                    runtime_leaks.push(other.id.clone());
                }
                if !case.tool_schema.is_empty() && case.tool_schema == other.tool_schema {
                    tool_schema_leaks.push(case.id.clone());
                    tool_schema_leaks.push(other.id.clone());
                }
            }
        }
    }
    domain_leaks.sort();
    domain_leaks.dedup();
    runtime_leaks.sort();
    runtime_leaks.dedup();
    tool_schema_leaks.sort();
    tool_schema_leaks.dedup();
    expired.sort();
    held_out_leaks.sort();

    let clean = domain_leaks.is_empty()
        && runtime_leaks.is_empty()
        && tool_schema_leaks.is_empty()
        && held_out_leaks.is_empty();
    IsolationReport {
        domain_leaks,
        runtime_leaks,
        tool_schema_leaks,
        expired,
        held_out_leaks,
        clean,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(id: &str, group: &str, domain: &str, runtime: &str, schema: &str) -> TransferCase {
        TransferCase {
            id: id.into(),
            group: group.into(),
            domain: domain.into(),
            model: "m".into(),
            runtime: runtime.into(),
            tool_schema: schema.into(),
            task_ids: vec![],
            expires_at: None,
        }
    }

    #[test]
    fn a_suite_that_shares_nothing_is_clean() {
        let cases = vec![
            case("a", "g", "compilers", "wasm", "t1"),
            case("b", "g", "networks", "native", "t2"),
        ];
        let report = check_isolation(&cases, &[], 100);
        assert!(report.clean);
    }

    #[test]
    fn a_shared_domain_is_a_leak() {
        let cases = vec![
            case("a", "g", "compilers", "wasm", "t1"),
            case("b", "g", "compilers", "native", "t2"),
        ];
        let report = check_isolation(&cases, &[], 100);
        assert!(!report.clean);
        assert_eq!(report.domain_leaks, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn a_shared_runtime_and_tool_schema_are_leaks() {
        let cases = vec![
            case("a", "g", "one", "same", "same"),
            case("b", "g", "two", "same", "same"),
        ];
        let report = check_isolation(&cases, &[], 100);
        assert_eq!(report.runtime_leaks.len(), 2);
        assert_eq!(report.tool_schema_leaks.len(), 2);
    }

    #[test]
    fn an_expired_case_is_excluded_and_named() {
        let mut expired = case("a", "g", "one", "r1", "t1");
        expired.expires_at = Some(50);
        let report = check_isolation(&[expired], &[], 100);
        assert_eq!(report.expired, vec!["a".to_string()]);
        // An expired case is excluded, so it cannot leak with a live one.
        assert!(report.domain_leaks.is_empty());
    }

    #[test]
    fn a_case_that_uses_a_held_out_task_is_a_leak() {
        let mut leaky = case("a", "g", "one", "r1", "t1");
        leaky.task_ids = vec!["held-out-1".into()];
        let report = check_isolation(&[leaky], &["held-out-1".to_string()], 100);
        assert!(!report.clean);
        assert_eq!(report.held_out_leaks, vec!["a".to_string()]);
    }

    #[test]
    fn cases_in_different_comparisons_do_not_leak_into_each_other() {
        let cases = vec![
            case("a", "g1", "one", "r1", "t1"),
            case("b", "g2", "one", "r1", "t1"),
        ];
        assert!(check_isolation(&cases, &[], 100).clean);
    }
}
