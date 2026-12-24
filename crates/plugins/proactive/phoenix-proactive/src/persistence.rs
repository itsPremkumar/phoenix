//! Durable persistence for the proactive engine's learned state.
//!
//! The trust ladder and sensitivity model are the accumulated result of months
//! of operator feedback. Without persistence they are RwLock structs reset on
//! every restart, so "learning" never survives. This module defines a small
//! async trait the host implements (backed by SurrealDB `operator_pref`), plus
//! a JSON snapshot type. The engine calls save after feedback and load at start.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::feedback::SensitivityModel;
use crate::trust::TrustLadder;

/// Snapshot of the learnable state that must survive restarts.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LearnedState {
    #[serde(default)]
    pub trust: TrustLadder,
    #[serde(default)]
    pub sensitivity: SensitivityModel,
    #[serde(default)]
    pub version: u32,
}

/// Async key/value store for a JSON blob, supplied by the host.
/// `namespace` lets multiple logical documents be kept per owner.
pub type StateStore = Arc<
    dyn Fn(
            &str,
            serde_json::Value,
        )
            -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>>
        + Send
        + Sync,
>;

/// Loader counterpart to `StateStore`.
pub type StateLoader = Arc<
    dyn Fn(
            &str,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = anyhow::Result<Option<serde_json::Value>>> + Send>,
        > + Send
        + Sync,
>;

pub const LEARNED_STATE_KEY: &str = "proactive.learned_state";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learned_state_round_trips_through_json() {
        let state = LearnedState {
            trust: TrustLadder::default(),
            sensitivity: SensitivityModel::default(),
            version: 7,
        };
        let value = serde_json::to_value(&state).expect("serialize");
        let back: LearnedState = serde_json::from_value(value.clone()).expect("deserialize");
        assert_eq!(back.version, 7);
        // Compare via serialization: the inner models don't implement PartialEq.
        let back_value = serde_json::to_value(&back).expect("reserialize");
        assert_eq!(back_value, value);
    }
}
