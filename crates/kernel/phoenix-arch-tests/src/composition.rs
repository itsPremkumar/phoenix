//! The per-crate composition budget.
//!
//! A crate that keeps growing is a crate whose responsibility keeps growing. The
//! budget is the cheap signal that catches it, long before the crate becomes impossible
//! to hold in one head.
//!
//! The budget is a **ratchet**, not a ceiling. A crate may shrink, and the budget is
//! then lowered to the new number. It may only grow when the budget file is edited
//! deliberately, and that edit is the record of the decision.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// The declared budgets.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CompositionBudget {
    /// The line budget for each crate.
    pub budgets: BTreeMap<String, u64>,
}

/// A crate that is over, or under, its budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetFinding {
    pub crate_name: String,
    pub lines: u64,
    pub budget: u64,
}

impl BudgetFinding {
    /// Whether the crate grew past its budget.
    pub fn is_over(&self) -> bool {
        self.lines > self.budget
    }
}

/// The source lines in a file, excluding blanks and comments.
pub fn count_source_lines(path: &Path) -> u64 {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return 0;
    };
    let mut total = 0u64;
    let mut in_block_comment = false;
    for raw in contents.lines() {
        let line = raw.trim();
        if in_block_comment {
            if line.contains("*/") {
                in_block_comment = false;
            }
            continue;
        }
        if line.starts_with("/*") {
            if !line.contains("*/") {
                in_block_comment = true;
            }
            continue;
        }
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        total += 1;
    }
    total
}

/// The source lines in a crate.
pub fn crate_lines(crate_path: &Path) -> u64 {
    let mut total = 0u64;
    for entry in walkdir::WalkDir::new(crate_path)
        .into_iter()
        .filter_map(Result::ok)
    {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("rs") {
            continue;
        }
        if path
            .components()
            .any(|component| component.as_os_str() == "target")
        {
            continue;
        }
        total += count_source_lines(path);
    }
    total
}

/// The measured size of every crate in the workspace.
pub fn measure_crates(crates_dir: &Path) -> BTreeMap<String, u64> {
    let mut measured = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(crates_dir) else {
        return measured;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        measured.insert(name.to_string(), crate_lines(&path));
    }
    measured
}

/// The crates that are over their budget, and the ones that shrank.
pub fn findings(
    budget: &CompositionBudget,
    measured: &BTreeMap<String, u64>,
) -> Vec<BudgetFinding> {
    let mut found = Vec::new();
    for (name, lines) in measured {
        let Some(allowed) = budget.budgets.get(name) else {
            // A new crate has no budget yet. That is not a failure: the budget is
            // recorded the first time the crate is declared.
            continue;
        };
        found.push(BudgetFinding {
            crate_name: name.clone(),
            lines: *lines,
            budget: *allowed,
        });
    }
    found.sort_by(|left, right| left.crate_name.cmp(&right.crate_name));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_comments_and_blanks_counts_only_its_code() {
        let directory = tempfile::TempDir::new().unwrap();
        let path = directory.path().join("sample.rs");
        std::fs::write(
            &path,
            "// a comment\n\nfn one() {}\n/* a\n   block */\nfn two() {}\n",
        )
        .unwrap();
        assert_eq!(count_source_lines(&path), 2);
    }

    #[test]
    fn a_crate_over_its_budget_is_reported() {
        let budget = CompositionBudget {
            budgets: BTreeMap::from([("phoenix-core".to_string(), 10u64)]),
        };
        let measured = BTreeMap::from([("phoenix-core".to_string(), 20u64)]);
        let found = findings(&budget, &measured);
        assert_eq!(found.len(), 1);
        assert!(found[0].is_over());
    }

    #[test]
    fn a_crate_without_a_budget_is_not_a_finding() {
        let budget = CompositionBudget::default();
        let measured = BTreeMap::from([("phoenix-new".to_string(), 20u64)]);
        assert!(findings(&budget, &measured).is_empty());
    }
}
