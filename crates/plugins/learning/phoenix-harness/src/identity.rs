//! The identity of one run directory.
//!
//! A sweep may be re-run to resume it, but only into a directory that belongs to the same
//! configuration: the same models, the same recursion shape, the same task stream. Re-using a
//! directory written by a different configuration would mix two experiments' caches, which is
//! the kind of quiet difference this method exists to remove. The identity is written once,
//! before the first rollout, and verified on every re-run.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{HarnessError, Result};

/// The method version this crate implements. Bump when the meaning of a cached run changes.
pub const METHOD_VERSION: u32 = 2;

/// The identity one run directory belongs to.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RunIdentity {
    /// The method version.
    pub method_version: u32,
    /// The benchmark name.
    pub benchmark: String,
    /// The substrate name.
    pub substrate: String,
    /// The width or the depth.
    pub k: usize,
    /// The modes that were requested, as on-disk tokens.
    pub modes: Vec<String>,
    /// The seed.
    pub seed: Option<i64>,
    /// The tag.
    pub tag: String,
    /// The split of the benchmark.
    pub split: String,
    /// The exact task stream that was resolved, in run order.
    pub task_stream: BTreeMap<String, Vec<String>>,
    /// The proposer channel kind.
    #[serde(default)]
    pub proposer_channel: String,
    /// The proposer model id, when one is named.
    #[serde(default)]
    pub proposer_model: String,
    /// The selector model id, when one differs from the proposer's.
    #[serde(default)]
    pub selector_model: String,
}

impl RunIdentity {
    /// Build the identity of a run about to start.
    pub fn of(
        benchmark: &str,
        substrate: &str,
        k: usize,
        modes: &[&str],
        seed: Option<i64>,
        tag: &str,
        split: &str,
        task_stream: &BTreeMap<String, Vec<String>>,
        proposer_channel: &str,
        proposer_model: &str,
        selector_model: &str,
    ) -> Self {
        Self {
            method_version: METHOD_VERSION,
            benchmark: benchmark.to_string(),
            substrate: substrate.to_string(),
            k,
            modes: modes.iter().map(|mode| mode.to_string()).collect(),
            seed,
            tag: tag.to_string(),
            split: split.to_string(),
            task_stream: task_stream.clone(),
            proposer_channel: proposer_channel.to_string(),
            proposer_model: proposer_model.to_string(),
            selector_model: selector_model.to_string(),
        }
    }

    /// The identity file's path under a runs root.
    pub fn path(runs_root: &Path) -> std::path::PathBuf {
        runs_root.join("config.json")
    }

    /// Write the identity, refusing to overwrite a different one.
    pub fn commit(&self, runs_root: &Path) -> Result<()> {
        let path = Self::path(runs_root);
        if path.is_file() {
            self.verify(runs_root)?;
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    /// Verify the directory belongs to this configuration, or fail with the exact differences.
    pub fn verify(&self, runs_root: &Path) -> Result<()> {
        let path = Self::path(runs_root);
        if !path.is_file() {
            // Nothing recorded: the directory is fresh enough to adopt.
            return Ok(());
        }
        let body = std::fs::read_to_string(&path)?;
        let Ok(existing) = serde_json::from_str::<RunIdentity>(&body) else {
            return Err(HarnessError::Config(format!(
                "the run directory {} holds an unreadable config.json; choose a fresh \
                 HARNESS2 runs directory",
                runs_root.display()
            )));
        };
        if existing == *self {
            return Ok(());
        }
        let mut differences: Vec<String> = Vec::new();
        if existing.method_version != self.method_version {
            differences.push(format!(
                "method_version {} != {}",
                existing.method_version, self.method_version
            ));
        }
        if existing.benchmark != self.benchmark {
            differences.push(format!(
                "benchmark {} != {}",
                existing.benchmark, self.benchmark
            ));
        }
        if existing.substrate != self.substrate {
            differences.push(format!(
                "substrate {} != {}",
                existing.substrate, self.substrate
            ));
        }
        if existing.k != self.k {
            differences.push(format!("k {} != {}", existing.k, self.k));
        }
        if existing.modes != self.modes {
            differences.push(format!("modes {:?} != {:?}", existing.modes, self.modes));
        }
        if existing.seed != self.seed {
            differences.push(format!("seed {:?} != {:?}", existing.seed, self.seed));
        }
        if existing.tag != self.tag {
            differences.push(format!("tag {:?} != {:?}", existing.tag, self.tag));
        }
        if existing.split != self.split {
            differences.push(format!("split {:?} != {:?}", existing.split, self.split));
        }
        if existing.task_stream != self.task_stream {
            let old: usize = existing.task_stream.values().map(Vec::len).sum();
            let new: usize = self.task_stream.values().map(Vec::len).sum();
            differences.push(format!(
                "task stream holds {old} tasks, this run resolves {new}"
            ));
        }
        if existing.proposer_model != self.proposer_model {
            differences.push(format!(
                "improver model {:?} != {:?}",
                existing.proposer_model, self.proposer_model
            ));
        }
        if existing.selector_model != self.selector_model {
            differences.push(format!(
                "selector model {:?} != {:?}",
                existing.selector_model, self.selector_model
            ));
        }
        Err(HarnessError::Config(format!(
            "this run directory belongs to a different configuration: {}. Choose a fresh runs \
             directory (or a new --tag) instead of mixing two experiments' caches.",
            differences.join("; ")
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(model: &str) -> RunIdentity {
        RunIdentity::of(
            "demo",
            "phoenix",
            1,
            &["agg"],
            None,
            "",
            "all",
            &BTreeMap::from([("a".to_string(), vec!["a/1".to_string()])]),
            "phoenix",
            model,
            "",
        )
    }

    #[test]
    fn a_committed_identity_verifies_itself() {
        let dir = tempfile::tempdir().unwrap();
        identity("model-a").commit(dir.path()).unwrap();
        identity("model-a").verify(dir.path()).unwrap();
    }

    #[test]
    fn a_different_model_is_refused_with_the_difference_named() {
        let dir = tempfile::tempdir().unwrap();
        identity("model-a").commit(dir.path()).unwrap();
        let error = identity("model-b").verify(dir.path()).unwrap_err();
        assert!(error.to_string().contains("improver model"));
        assert!(error.to_string().contains("model-a"));
        assert!(error.to_string().contains("model-b"));
    }

    #[test]
    fn a_fresh_directory_is_adopted() {
        let dir = tempfile::tempdir().unwrap();
        identity("model-a").verify(dir.path()).unwrap();
    }

    #[test]
    fn an_unreadable_identity_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(RunIdentity::path(dir.path()), "not json").unwrap();
        assert!(identity("model-a").verify(dir.path()).is_err());
    }
}
