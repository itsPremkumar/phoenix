//! Configuration Schema for Phoenix Superagent Plugin.

use std::path::PathBuf;
use serde::{Deserialize, Serialize};

use crate::domain::limits::SuperagentLimits;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SuperagentConfig {
    pub enabled: bool,
    pub repo_root: PathBuf,
    pub worktree_base_dir: PathBuf,
    pub limits: SuperagentLimits,
    pub auto_schema: bool,
}

impl Default for SuperagentConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            repo_root: PathBuf::from("."),
            worktree_base_dir: PathBuf::from("data/superagent/work"),
            limits: SuperagentLimits::default(),
            auto_schema: true,
        }
    }
}
