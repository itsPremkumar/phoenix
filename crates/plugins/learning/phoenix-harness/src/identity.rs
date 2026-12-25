use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{HarnessError, Result};

pub const METHOD_VERSION: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RunIdentity {
    pub method_version: u32,
    pub benchmark: String,
    pub substrate: String,
    pub k: usize,
    pub modes: Vec<String>,
    pub seed: Option<i64>,
    pub tag: String,
    pub split: String,
    pub task_stream: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub proposer_channel: String,
    #[serde(default)]
    pub proposer_model: String,
    #[serde(default)]
    pub selector_model: String,
}

#[derive(Debug, Clone, Copy)]
pub struct RunIdentityInput<'a> {
    pub benchmark: &'a str,
    pub substrate: &'a str,
    pub k: usize,
    pub modes: &'a [&'a str],
    pub seed: Option<i64>,
    pub tag: &'a str,
    pub split: &'a str,
    pub task_stream: &'a BTreeMap<String, Vec<String>>,
    pub proposer_channel: &'a str,
    pub proposer_model: &'a str,
    pub selector_model: &'a str,
}

impl RunIdentity {
    pub fn of(input: RunIdentityInput<'_>) -> Self {
        Self {
            method_version: METHOD_VERSION,
            benchmark: input.benchmark.to_string(),
            substrate: input.substrate.to_string(),
            k: input.k,
            modes: input.modes.iter().map(|mode| (*mode).to_string()).collect(),
            seed: input.seed,
            tag: input.tag.to_string(),
            split: input.split.to_string(),
            task_stream: input.task_stream.clone(),
            proposer_channel: input.proposer_channel.to_string(),
            proposer_model: input.proposer_model.to_string(),
            selector_model: input.selector_model.to_string(),
        }
    }

    pub fn path(runs_root: &Path) -> std::path::PathBuf {
        runs_root.join("config.json")
    }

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

    pub fn verify(&self, runs_root: &Path) -> Result<()> {
        let path = Self::path(runs_root);
        if !path.is_file() {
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
        let task_stream = BTreeMap::from([("a".to_string(), vec!["a/1".to_string()])]);
        RunIdentity::of(RunIdentityInput {
            benchmark: "demo",
            substrate: "phoenix",
            k: 1,
            modes: &["agg"],
            seed: None,
            tag: "",
            split: "all",
            task_stream: &task_stream,
            proposer_channel: "phoenix",
            proposer_model: model,
            selector_model: "",
        })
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
