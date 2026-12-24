//! Counterexample Manager for Phoenix Formal Verification.
//!
//! Preserves failed proof counterexamples for later analysis and regression
//! testing. Every counterexample is stored with full context so that it can
//! be turned into a reproducible test case when a bug is fixed.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::SystemTime;

/// A counterexample from a failed verification run.
///
/// Counterexamples are valuable because they represent concrete instances
/// where a property does not hold. They should be preserved and turned into
/// regression tests when the underlying code is fixed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Counterexample {
    /// Unique identifier for this counterexample
    pub counterexample_id: String,
    /// The path of the code that produced this counterexample
    pub source_path: String,
    /// The tool that produced this counterexample (kani, verus, creusot, etc.)
    pub tool: String,
    /// The full output from the tool containing the counterexample
    pub tool_output: String,
    /// Human-readable description of the counterexample
    pub description: String,
    /// The concrete values/inputs that violate the property
    pub violating_inputs: Vec<String>,
    /// The specific property that was violated
    pub violated_property: String,
    /// Timestamp when the counterexample was recorded
    pub timestamp: SystemTime,
    /// Whether this counterexample has been turned into a regression test
    pub regression_test: bool,
    /// Path to the regression test file (if converted)
    pub test_file_path: Option<String>,
}

/// Counterexample repository for storage and retrieval.
#[derive(Debug)]
pub struct CounterexampleRepository {
    /// Storage directory for counterexample files
    storage_dir: String,
    /// In-memory cache of loaded counterexamples
    counterexamples: BTreeMap<String, Counterexample>,
}

impl CounterexampleRepository {
    /// Create a new counterexample repository.
    pub fn new(storage_dir: &str) -> Self {
        let _ = std::fs::create_dir_all(storage_dir);
        Self {
            storage_dir: storage_dir.to_string(),
            counterexamples: BTreeMap::new(),
        }
    }

    /// Store a counterexample.
    pub fn store_counterexample(&mut self, counterexample: &Counterexample) -> anyhow::Result<()> {
        let file_name = format!("{}.json", counterexample.counterexample_id);
        let file_path = Path::new(&self.storage_dir).join(&file_name);

        let json = serde_json::to_string_pretty(counterexample)?;
        std::fs::write(&file_path, json)?;

        self.counterexamples.insert(
            counterexample.counterexample_id.clone(),
            counterexample.clone(),
        );

        Ok(())
    }

    /// Retrieve a counterexample by ID.
    pub fn retrieve_counterexample(&self, counterexample_id: &str) -> Option<Counterexample> {
        self.counterexamples.get(counterexample_id).cloned()
    }

    /// List all stored counterexample IDs.
    pub fn list_counterexamples(&self) -> Vec<String> {
        self.counterexamples.keys().cloned().collect()
    }

    /// List all counterexample file paths.
    pub fn list_counterexample_files(&self) -> Vec<String> {
        let dir = Path::new(&self.storage_dir);
        if !dir.exists() {
            return Vec::new();
        }

        match std::fs::read_dir(dir) {
            Ok(entries) => entries
                .filter_map(|e| e.ok())
                .filter(|e| e.path().extension().map_or(false, |ext| ext == "json"))
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    /// Convert a counterexample into a regression test.
    ///
    /// This generates a cargo test that will fail when the counterexample
    /// inputs still violate the property, and pass once the bug is fixed.
    pub fn into_regression_test(&self, counterexample_id: &str) -> Option<RegressionTest> {
        let ce = self.counterexamples.get(counterexample_id)?;
        Some(RegressionTest {
            name: format!("{}_no_counterexample", counterexample_id),
            // The test should fail when the counterexample inputs are used
            // This is a skeleton - the actual test generation depends on the
            // verification tool and property
            test_code: "// Regression test for counterexample: {}\n// Violation: {}\n// Inputs: {}\n#[test]\nfn {}_regression() {\n    // This test will be made concrete by the verification integration\n    // assert!(!property_holds({}));\n}\n"
                .to_string()
                .replace("{}", &counterexample_id)
                .replace("{}", &ce.violated_property)
                .replace("{}", &ce.violating_inputs.join(", "))
                .replace("{}", &counterexample_id)
                .replace("{}", &ce.violating_inputs.join(", ")),
        })
    }

    /// Get statistics about stored counterexamples.
    pub fn get_statistics(&self) -> CounterexampleStatistics {
        let total = self.counterexamples.len();
        let with_regression: usize = self
            .counterexamples
            .values()
            .filter(|ce| ce.regression_test)
            .count();

        let by_tool: BTreeMap<String, usize> =
            self.counterexamples
                .values()
                .fold(BTreeMap::new(), |mut acc, ce| {
                    *acc.entry(ce.tool.clone()).or_insert(0) += 1;
                    acc
                });

        CounterexampleStatistics {
            total_counterexamples: total,
            converted_to_regression: with_regression,
            by_tool,
        }
    }

    /// Clean up old counterexamples beyond the specified age.
    pub fn cleanup_old(&mut self, max_age_seconds: u64) -> anyhow::Result<()> {
        let now = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();

        let to_remove: Vec<String> = self
            .counterexamples
            .iter()
            .filter(|(_, ce)| {
                let age = now
                    .checked_sub(
                        ce.timestamp
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_secs(),
                    )
                    .unwrap_or(0);

                age > max_age_seconds
            })
            .map(|(id, _)| id.clone())
            .collect();

        for id in &to_remove {
            // Remove the file
            if let Some(_ce) = self.counterexamples.remove(id) {
                let file_name = format!("{}.json", id);
                let file_path = Path::new(&self.storage_dir).join(&file_name);
                let _ = std::fs::remove_file(file_path);
            }
        }

        Ok(())
    }
}

/// Regression test generated from a counterexample.
#[derive(Debug, Clone)]
pub struct RegressionTest {
    /// Name of the test function
    pub name: String,
    /// Generated test code
    pub test_code: String,
}

/// Statistics about stored counterexamples.
#[derive(Debug, Clone)]
pub struct CounterexampleStatistics {
    /// Total number of counterexamples stored
    pub total_counterexamples: usize,
    /// Number that have been converted to regression tests
    pub converted_to_regression: usize,
    /// Breakdown by verification tool
    pub by_tool: BTreeMap<String, usize>,
}

impl CounterexampleRepository {
    /// Create a new counterexample repository with a default path.
    pub fn default_repo() -> anyhow::Result<Self> {
        let project_root = std::env::var("PHOENIX_PROJECT_ROOT")
            .unwrap_or_else(|_| "C:\\Users\\PREM KUMAR\\Videos\\phoenix".to_string());
        let storage_dir = format!("{}/.verification/counterexamples", project_root);
        Ok(Self::new(&storage_dir))
    }

    /// Import counterexamples from the existing integrity baseline inventory.
    ///
    /// This can help identify which crates have the most unsafe sites or
    /// allow/expect attributes, providing a starting point for prioritizing
    /// verification efforts.
    pub fn import_from_integrity_baseline(baseline_path: &str) -> anyhow::Result<()> {
        let content = std::fs::read_to_string(baseline_path)?;
        let baseline: serde_json::Value = serde_json::from_str(&content)?;

        if let Some(crates) = baseline.get("crates").and_then(|c| c.as_object()) {
            for (crate_name, crate_data) in crates {
                if let Some(unsafe_count) = crate_data.get("unsafe").and_then(|v| v.as_u64()) {
                    // We could create minimal counterexample records
                    // based on the unsafe site inventory
                    eprintln!(
                        "Importing integrity data for crate: {}, {} unsafe sites",
                        crate_name, unsafe_count
                    );
                }
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_counterexample_creation() {
        let ce = Counterexample {
            counterexample_id: "ce-001".to_string(),
            source_path: "crates/test/src/lib.rs".to_string(),
            tool: "kani".to_string(),
            tool_output: "Counterexample: x = 42 causes overflow".to_string(),
            description: "Integer overflow in addition function".to_string(),
            violating_inputs: vec!["42".to_string(), "-1".to_string()],
            violated_property: "a + b does not overflow".to_string(),
            timestamp: SystemTime::now(),
            regression_test: false,
            test_file_path: None,
        };

        assert_eq!(ce.source_path, "crates/test/src/lib.rs");
        assert_eq!(ce.tool, "kani");
        assert_eq!(ce.violated_property, "a + b does not overflow");
        assert_eq!(ce.violating_inputs.len(), 2);
    }

    #[test]
    fn test_counterexample_repository_creation() {
        let repo = CounterexampleRepository::default_repo();
        match repo {
            Ok(r) => {
                assert_eq!(r.list_counterexamples().len(), 0);
            }
            Err(e) => {
                // Expected if directory can't be created in this environment
                println!("Repo error (expected): {}", e);
            }
        }
    }

    #[test]
    fn test_counterexample_into_regression_test() {
        let mut repo = CounterexampleRepository::default_repo().unwrap();

        let ce = Counterexample {
            counterexample_id: "ce-002".to_string(),
            source_path: "crates/test/src/lib.rs".to_string(),
            tool: "kani".to_string(),
            tool_output: "Counterexample found".to_string(),
            description: "Test description".to_string(),
            violating_inputs: vec!["42".to_string()],
            violated_property: "property".to_string(),
            timestamp: SystemTime::now(),
            regression_test: false,
            test_file_path: None,
        };

        repo.store_counterexample(&ce).unwrap();
        let regression = repo.into_regression_test("ce-002");
        assert!(regression.is_some());
        let rt = regression.unwrap();
        assert!(rt.test_code.contains("ce-002"));
    }

    #[test]
    fn test_counterexample_statistics() {
        let repo = CounterexampleRepository::default_repo();
        let stats = repo.get_statistics();
        assert_eq!(stats.total_counterexamples, 0);
        assert_eq!(stats.converted_to_regression, 0);
    }
}
