use serde::{Deserialize, Serialize};

use crate::core::{CognitiveTier, OwnerId, ScopeId};

/// The scoping context every memory operation is frozen under.
///
/// Ownership and scope are enforced **in the query**, never only in Rust, so a
/// forgotten filter is visible in review rather than silently leaking rows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryContext {
    pub owner: OwnerId,
    pub scope: ScopeId,
    /// Optional tier filter for recall (None = all tiers).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<CognitiveTier>,
    /// Optional hard recall depth cap for graph expansion.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_graph_hops: Option<u8>,
}

impl MemoryContext {
    pub fn new(owner: impl Into<OwnerId>, scope: impl Into<ScopeId>) -> Self {
        MemoryContext {
            owner: owner.into(),
            scope: scope.into(),
            tier: None,
            max_graph_hops: None,
        }
    }

    pub fn with_tier(mut self, tier: CognitiveTier) -> Self {
        self.tier = Some(tier);
        self
    }

    pub fn with_max_hops(mut self, hops: u8) -> Self {
        self.max_graph_hops = Some(hops);
        self
    }
}
