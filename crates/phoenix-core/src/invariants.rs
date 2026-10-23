//! The runtime invariants.
//!
//! An invariant is a check that must hold for the runtime to be sound: the failure
//! taxonomy is complete, the migrations have distinct names, the tool names are
//! distinct. A check that fails says so *loudly* — it is not a warning that scrolls
//! past, and it is not a log line nobody reads. A runtime that has quietly broken an
//! invariant is a runtime that keeps running on a broken promise.
//!
//! The registry is deliberately simple: named checks, run in order, each reporting a
//! pass or a failure with the reason. Nothing here calls a model and nothing here
//! touches the network, so a check is cheap enough to run on demand.

use std::sync::Arc;

/// One check.
#[derive(Clone)]
pub struct InvariantCheck {
    /// The name the check is known by.
    pub name: String,
    /// What the check asserts.
    pub description: String,
    /// The check itself. It returns the reason it failed, or nothing when it holds.
    pub check: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
}

impl InvariantCheck {
    /// A new check.
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        check: impl Fn() -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            check: Arc::new(check),
        }
    }
}

impl std::fmt::Debug for InvariantCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InvariantCheck")
            .field("name", &self.name)
            .field("description", &self.description)
            .finish()
    }
}

/// How one check came out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvariantResult {
    /// The check's name.
    pub name: String,
    /// Whether the check holds.
    pub holds: bool,
    /// Why it does not, when it does not.
    pub reason: Option<String>,
}

/// The report of a run of the checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvariantReport {
    /// The results, in the order the checks were registered.
    pub results: Vec<InvariantResult>,
    /// Whether every check holds.
    pub healthy: bool,
    /// The failures, in the order they were found.
    pub failures: Vec<String>,
}

impl InvariantReport {
    /// The JSON shape of the report.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "healthy": self.healthy,
            "failures": self.failures,
            "results": self
                .results
                .iter()
                .map(|result| serde_json::json!({
                    "name": result.name,
                    "holds": result.holds,
                    "reason": result.reason,
                }))
                .collect::<Vec<_>>(),
        })
    }
}

/// The registry of the runtime's invariants.
#[derive(Clone, Default)]
pub struct InvariantRegistry {
    checks: Vec<InvariantCheck>,
}

impl InvariantRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a check.
    ///
    /// A name that is already registered replaces the check: a registry that holds two
    /// checks under one name would report whichever ran last, and the operator would
    /// not know which one they were reading.
    pub fn register(&mut self, check: InvariantCheck) {
        if let Some(existing) = self.checks.iter_mut().find(|held| held.name == check.name) {
            *existing = check;
            return;
        }
        self.checks.push(check);
    }

    /// The names of the registered checks, in order.
    pub fn names(&self) -> Vec<String> {
        self.checks.iter().map(|check| check.name.clone()).collect()
    }

    /// How many checks are registered.
    pub fn len(&self) -> usize {
        self.checks.len()
    }

    /// Whether the registry is empty.
    pub fn is_empty(&self) -> bool {
        self.checks.is_empty()
    }

    /// Run every check.
    ///
    /// A check that panics is a failure, not an absence of one: a broken check must not
    /// be able to make the runtime look healthy.
    pub fn check_all(&self) -> InvariantReport {
        let mut results = Vec::with_capacity(self.checks.len());
        let mut failures = Vec::new();
        for check in &self.checks {
            let outcome =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (check.check)()));
            let (holds, reason) = match outcome {
                Ok(Ok(())) => (true, None),
                Ok(Err(reason)) => (false, Some(reason)),
                Err(_) => (
                    false,
                    Some("the check panicked and could not be read".to_string()),
                ),
            };
            if let Some(reason) = &reason {
                failures.push(format!("{}: {reason}", check.name));
            }
            results.push(InvariantResult {
                name: check.name.clone(),
                holds,
                reason,
            });
        }
        InvariantReport {
            healthy: failures.is_empty(),
            results,
            failures,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_registry_with_no_checks_is_healthy() {
        let report = InvariantRegistry::new().check_all();
        assert!(report.healthy);
        assert!(report.failures.is_empty());
    }

    #[test]
    fn a_failing_check_is_named() {
        let mut registry = InvariantRegistry::new();
        registry.register(InvariantCheck::new(
            "core.taxonomy",
            "the taxonomy is complete",
            || Err("a class has no rule".to_string()),
        ));
        let report = registry.check_all();
        assert!(!report.healthy);
        assert_eq!(report.failures.len(), 1);
        assert!(report.failures[0].starts_with("core.taxonomy:"));
    }

    #[test]
    fn a_panicking_check_is_a_failure_rather_than_an_absence_of_one() {
        let mut registry = InvariantRegistry::new();
        registry.register(InvariantCheck::new(
            "core.broken",
            "a check that cannot be read",
            || panic!("the check is broken"),
        ));
        let report = registry.check_all();
        assert!(!report.healthy);
        assert!(report.failures[0].contains("panicked"));
    }

    #[test]
    fn a_name_that_is_registered_twice_is_one_check() {
        let mut registry = InvariantRegistry::new();
        registry.register(InvariantCheck::new("a", "the first", || Ok(())));
        registry.register(InvariantCheck::new("a", "the second", || Ok(())));
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.names(), vec!["a".to_string()]);
    }
}
