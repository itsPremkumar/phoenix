//! The session-search schema harness.
//!
//! The session search is an FTS5 index over the message text. An index that is subtly
//! wrong is worse than no index: a search that misses what it should find is a memory the
//! agent does not have.
//!
//! This harness checks the *schema* rather than the behaviour: that the index exists, that
//! the triggers are in place, that a row written after the index was built is findable, and
//! that a row deleted from the table is gone from the index too. The last one is the
//! important one: an external-content index whose delete trigger is missing keeps returning
//! rows that no longer exist.

use phoenix_storage_surrealdb::search::IndexFacts;
use serde::{Deserialize, Serialize};

/// One check the harness makes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaCheck {
    /// What was checked.
    pub name: String,
    /// Whether it held.
    pub ok: bool,
    /// Why it failed, when it did.
    pub detail: Option<String>,
}

impl SchemaCheck {
    /// A check that passed.
    pub fn passed(name: &str) -> Self {
        Self {
            name: name.to_string(),
            ok: true,
            detail: None,
        }
    }

    /// A check that failed.
    pub fn failed(name: &str, detail: impl Into<String>) -> Self {
        Self {
            name: name.to_string(),
            ok: false,
            detail: Some(detail.into()),
        }
    }
}

/// The harness's report.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchSchemaReport {
    /// The checks.
    pub checks: Vec<SchemaCheck>,
}

impl SearchSchemaReport {
    /// Whether every check held.
    pub fn ok(&self) -> bool {
        self.checks.iter().all(|check| check.ok)
    }

    /// The checks that failed.
    pub fn failures(&self) -> Vec<&SchemaCheck> {
        self.checks.iter().filter(|check| !check.ok).collect()
    }

    /// Add a check.
    pub fn record(&mut self, check: SchemaCheck) {
        self.checks.push(check);
    }
}

/// The facts the harness needs about an index.
pub use phoenix_storage_surrealdb::search::IndexFacts as Facts;

/// Run the schema checks.
pub fn check(facts: &IndexFacts) -> SearchSchemaReport {
    let mut report = SearchSchemaReport::default();
    report.record(if facts.index_exists {
        SchemaCheck::passed("the index exists")
    } else {
        SchemaCheck::failed("the index exists", "the FTS5 table was not found")
    });
    report.record(if facts.insert_trigger {
        SchemaCheck::passed("the insert trigger exists")
    } else {
        SchemaCheck::failed(
            "the insert trigger exists",
            "a row written after the build would not be findable",
        )
    });
    report.record(if facts.delete_trigger {
        SchemaCheck::passed("the delete trigger exists")
    } else {
        SchemaCheck::failed(
            "the delete trigger exists",
            "a deleted row would still be returned by a search",
        )
    });
    report.record(if facts.update_trigger {
        SchemaCheck::passed("the update trigger exists")
    } else {
        SchemaCheck::failed(
            "the update trigger exists",
            "an edited row would keep its old text in the index",
        )
    });
    report.record(if facts.finds_new_rows {
        SchemaCheck::passed("a new row is findable")
    } else {
        SchemaCheck::failed("a new row is findable", "the index missed a fresh row")
    });
    report.record(if facts.forgets_deleted_rows {
        SchemaCheck::passed("a deleted row is forgotten")
    } else {
        SchemaCheck::failed(
            "a deleted row is forgotten",
            "the index still returns a row that no longer exists",
        )
    });
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn healthy() -> IndexFacts {
        IndexFacts {
            index_exists: true,
            insert_trigger: true,
            delete_trigger: true,
            update_trigger: true,
            finds_new_rows: true,
            forgets_deleted_rows: true,
        }
    }

    #[test]
    fn a_healthy_index_passes_every_check() {
        let report = check(&healthy());
        assert!(report.ok());
        assert!(report.failures().is_empty());
    }

    #[test]
    fn a_missing_delete_trigger_is_reported() {
        let mut facts = healthy();
        facts.delete_trigger = false;
        let report = check(&facts);
        assert!(!report.ok());
        let failures = report.failures();
        assert_eq!(failures.len(), 1);
        assert!(failures[0]
            .detail
            .as_deref()
            .unwrap()
            .contains("deleted row"));
    }

    #[test]
    fn a_missing_index_is_reported() {
        let mut facts = healthy();
        facts.index_exists = false;
        let report = check(&facts);
        assert!(!report.ok());
    }

    #[test]
    fn an_index_that_forgets_deletions_is_reported() {
        let mut facts = healthy();
        facts.forgets_deleted_rows = false;
        let report = check(&facts);
        assert!(!report.ok());
        assert!(report
            .failures()
            .iter()
            .any(|check| check.name.contains("deleted row is forgotten")));
    }

    #[test]
    fn every_failure_is_reported_not_just_the_first() {
        let facts = IndexFacts::default();
        let report = check(&facts);
        assert_eq!(report.failures().len(), 6);
    }
}
