use std::sync::Arc;

#[derive(Clone)]
pub struct InvariantCheck {
    pub name: String,
    pub description: String,
    pub check: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
}

impl InvariantCheck {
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
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvariantResult {
    pub name: String,
    pub holds: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvariantReport {
    pub results: Vec<InvariantResult>,
    pub healthy: bool,
    pub failures: Vec<String>,
}

impl InvariantReport {
    #[must_use]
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

#[derive(Debug, Clone, Default)]
pub struct InvariantRegistry {
    checks: Vec<InvariantCheck>,
}

impl InvariantRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, check: InvariantCheck) {
        if let Some(existing) = self.checks.iter_mut().find(|held| held.name == check.name) {
            *existing = check;
            return;
        }
        self.checks.push(check);
    }

    #[must_use]
    pub fn names(&self) -> Vec<String> {
        self.checks.iter().map(|check| check.name.clone()).collect()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.checks.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.checks.is_empty()
    }

    #[must_use]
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
        assert_eq!(report.failures.len(), 0);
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
