//! Collaboration modes: how a scheduled task is worked on.
//!
//! `single` runs one worker. `pair` runs the worker and a reviewer over the same task.
//! `swarm` keeps the existing keyed plan DAG, where the plan's keys decide the workers.

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CollaborationMode {
    /// One worker per task.
    #[default]
    Single,
    /// One worker plus one reviewer per task.
    Pair,
    /// The keyed plan DAG decides the workers.
    Swarm,
}

impl CollaborationMode {
    pub fn as_str(self) -> &'static str {
        match self {
            CollaborationMode::Single => "single",
            CollaborationMode::Pair => "pair",
            CollaborationMode::Swarm => "swarm",
        }
    }

    /// Parse a mode; an unknown name is an error rather than a silent default.
    pub fn parse(raw: &str) -> Result<Self, CollaborationError> {
        match raw.trim() {
            "single" => Ok(CollaborationMode::Single),
            "pair" => Ok(CollaborationMode::Pair),
            "swarm" => Ok(CollaborationMode::Swarm),
            other => Err(CollaborationError::UnknownMode(other.to_string())),
        }
    }

    /// Whether the mode needs a second, reviewing worker.
    pub fn needs_reviewer(self) -> bool {
        matches!(self, CollaborationMode::Pair)
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CollaborationError {
    #[error("unknown collaboration mode `{0}`; expected single, pair or swarm")]
    UnknownMode(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_round_trip_and_reject_unknown_names() {
        for mode in [
            CollaborationMode::Single,
            CollaborationMode::Pair,
            CollaborationMode::Swarm,
        ] {
            assert_eq!(CollaborationMode::parse(mode.as_str()).unwrap(), mode);
        }
        assert!(CollaborationMode::parse("nonsense").is_err());
    }

    #[test]
    fn only_the_pair_mode_needs_a_reviewer() {
        assert!(!CollaborationMode::Single.needs_reviewer());
        assert!(CollaborationMode::Pair.needs_reviewer());
        assert!(!CollaborationMode::Swarm.needs_reviewer());
    }
}
