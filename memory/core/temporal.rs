use serde::{Deserialize, Serialize};

use crate::core::Timestamp;

/// Tri-temporal fields (after the SurrealDB Agent Memory model):
///
/// * `observed_at` — when the system learned it.
/// * `known_at`    — when the agent came to know/believe it.
/// * `valid_from` / `valid_to` — the interval during which it is true *in the
///   world* (open-ended when `valid_to` is `None`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriTemporal {
    pub observed_at: Timestamp,
    pub known_at: Timestamp,
    pub valid_from: Timestamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub valid_to: Option<Timestamp>,
}

impl TriTemporal {
    /// A record is "true at" `t` when `valid_from <= t < valid_to` (or no end).
    pub fn is_valid_at(&self, t: Timestamp) -> bool {
        if t.0 < self.valid_from.0 {
            return false;
        }
        match self.valid_to {
            Some(end) => t.0 < end.0,
            None => true,
        }
    }
}
