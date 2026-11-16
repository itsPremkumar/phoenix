use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CollaborationMode {
    #[default]
    Single,
    Pair,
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

    pub fn parse(raw: &str) -> Result<Self, CollaborationError> {
        match raw.trim() {
            "single" => Ok(CollaborationMode::Single),
            "pair" => Ok(CollaborationMode::Pair),
            "swarm" => Ok(CollaborationMode::Swarm),
            other => Err(CollaborationError::UnknownMode(other.to_string())),
        }
    }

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
