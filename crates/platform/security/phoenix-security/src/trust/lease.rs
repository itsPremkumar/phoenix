//! The approval lease lifecycle.
//!
//! An approval is a *lease*, not a boolean. A boolean says "yes" and forgets everything
//! about what it said yes to. A lease says "yes, to this exact call, and only until it
//! is used".
//!
//! The lifecycle is:
//!
//! ```text
//! Active ──claim──> Claimed ──begin dispatch──> Dispatching ──consume──> Consumed
//!   ^                   │                            │
//!   └───abort claim─────┘                            │
//!                                                abort dispatch
//!                                                     │
//!                                                     └──> Claimed
//! ```
//!
//! Two properties make it worth the machinery:
//!
//! * **One winner.** Only one caller can claim a lease. The transition is a
//!   compare-and-set, so two concurrent claims cannot both succeed.
//! * **A human is asked once.** When a dispatch is blocked on an authentication step, the
//!   lease goes back to `Claimed` rather than to `Active`. The approval that was already
//!   given still stands, so the person is not asked to approve the same thing twice.

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// The state of a lease.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaseState {
    /// Approved and available to claim.
    Active,
    /// Claimed by one caller, not yet dispatched.
    Claimed,
    /// Dispatched, and the result has not come back yet.
    Dispatching,
    /// Used. It cannot be used again.
    Consumed,
}

impl LeaseState {
    pub fn as_str(&self) -> &'static str {
        match self {
            LeaseState::Active => "active",
            LeaseState::Claimed => "claimed",
            LeaseState::Dispatching => "dispatching",
            LeaseState::Consumed => "consumed",
        }
    }
}

impl std::fmt::Display for LeaseState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A lease on one specific call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityLease {
    /// The lease's identifier.
    pub id: String,
    /// The capability the lease covers.
    pub capability: String,
    /// A fingerprint of the call. Two calls with different fingerprints never share a
    /// lease, so an approval for one command cannot authorise another.
    pub fingerprint: String,
    /// The state of the lease.
    pub state: LeaseState,
    /// The origin the lease was issued for.
    pub origin: crate::trust::origin::Origin,
    /// When the lease was issued.
    pub issued_at: String,
}

#[derive(Debug, thiserror::Error)]
pub enum LeaseError {
    #[error("the lease `{0}` does not exist")]
    NotFound(String),
    #[error("the lease `{0}` is {1}, and that transition is not allowed")]
    InvalidTransition(String, LeaseState),
    #[error("the lease `{0}` was already claimed by someone else")]
    AlreadyClaimed(String),
}

/// The lease store.
///
/// The store is the thing that enforces the compare-and-set. The methods return a
/// `Result` so a caller cannot ignore a lost race by accident.
#[derive(Debug, Default)]
pub struct LeaseStore {
    leases: Mutex<BTreeMap<String, CapabilityLease>>,
}

impl LeaseStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Issue a lease.
    pub fn issue(
        &self,
        id: impl Into<String>,
        capability: impl Into<String>,
        fingerprint: impl Into<String>,
        origin: crate::trust::origin::Origin,
        issued_at: impl Into<String>,
    ) -> CapabilityLease {
        let lease = CapabilityLease {
            id: id.into(),
            capability: capability.into(),
            fingerprint: fingerprint.into(),
            state: LeaseState::Active,
            origin,
            issued_at: issued_at.into(),
        };
        let mut leases = self.lock();
        leases.insert(lease.id.clone(), lease.clone());
        lease
    }

    /// A lease by identifier.
    pub fn get(&self, id: &str) -> Option<CapabilityLease> {
        self.lock().get(id).cloned()
    }

    /// Every lease.
    pub fn leases(&self) -> Vec<CapabilityLease> {
        self.lock().values().cloned().collect()
    }

    /// Claim an active lease. Exactly one caller wins.
    pub fn claim(&self, id: &str) -> Result<CapabilityLease, LeaseError> {
        self.transition(id, LeaseState::Active, LeaseState::Claimed)
    }

    /// Move a claimed lease into dispatch.
    pub fn begin_dispatch(&self, id: &str) -> Result<CapabilityLease, LeaseError> {
        self.transition(id, LeaseState::Claimed, LeaseState::Dispatching)
    }

    /// Consume a dispatching lease.
    pub fn consume(&self, id: &str) -> Result<CapabilityLease, LeaseError> {
        self.transition(id, LeaseState::Dispatching, LeaseState::Consumed)
    }

    /// Return a dispatching lease to `Claimed`.
    ///
    /// This is the path that avoids asking a human twice. The dispatch was blocked on
    /// something that needed a person — an authentication step, a login — but the
    /// *approval* the person already gave still stands. Only the dispatch attempt is
    /// undone.
    pub fn abort_dispatch(&self, id: &str) -> Result<CapabilityLease, LeaseError> {
        self.transition(id, LeaseState::Dispatching, LeaseState::Claimed)
    }

    /// Return a claimed lease to `Active`, so it can be claimed again.
    pub fn abort_claim(&self, id: &str) -> Result<CapabilityLease, LeaseError> {
        self.transition(id, LeaseState::Claimed, LeaseState::Active)
    }

    /// Whether a lease covers a specific call.
    pub fn covers(&self, id: &str, fingerprint: &str) -> bool {
        self.lock()
            .get(id)
            .map(|lease| lease.fingerprint == fingerprint)
            .unwrap_or(false)
    }

    fn transition(
        &self,
        id: &str,
        from: LeaseState,
        to: LeaseState,
    ) -> Result<CapabilityLease, LeaseError> {
        let mut leases = self.lock();
        let lease = leases
            .get_mut(id)
            .ok_or_else(|| LeaseError::NotFound(id.to_string()))?;
        if lease.state != from {
            return Err(
                if lease.state == LeaseState::Claimed || lease.state == LeaseState::Dispatching {
                    LeaseError::AlreadyClaimed(id.to_string())
                } else {
                    LeaseError::InvalidTransition(id.to_string(), lease.state)
                },
            );
        }
        lease.state = to;
        Ok(lease.clone())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, CapabilityLease>> {
        // A panic while holding the lock leaves the map consistent — the transitions
        // are single assignments — so the poison is recovered rather than propagated.
        self.leases
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trust::origin::Origin;

    fn store_with_lease() -> (LeaseStore, String) {
        let store = LeaseStore::new();
        let id = "lease-1".to_string();
        store.issue(
            id.clone(),
            "shell_exec",
            "fingerprint-abc",
            Origin::LoopRun,
            "2026-10-20T00:00:00Z",
        );
        (store, id)
    }

    #[test]
    fn a_lease_walks_the_lifecycle() {
        let (store, id) = store_with_lease();
        assert_eq!(store.get(&id).unwrap().state, LeaseState::Active);
        assert_eq!(store.claim(&id).unwrap().state, LeaseState::Claimed);
        assert_eq!(
            store.begin_dispatch(&id).unwrap().state,
            LeaseState::Dispatching
        );
        assert_eq!(store.consume(&id).unwrap().state, LeaseState::Consumed);
    }

    #[test]
    fn only_one_caller_can_claim_a_lease() {
        let (store, id) = store_with_lease();
        assert!(store.claim(&id).is_ok());
        // The second claim loses the compare-and-set.
        assert!(matches!(
            store.claim(&id),
            Err(LeaseError::AlreadyClaimed(_)) | Err(LeaseError::InvalidTransition(_, _))
        ));
    }

    #[test]
    fn a_consumed_lease_cannot_be_claimed_again() {
        let (store, id) = store_with_lease();
        store.claim(&id).unwrap();
        store.begin_dispatch(&id).unwrap();
        store.consume(&id).unwrap();
        assert!(store.claim(&id).is_err());
        assert!(store.consume(&id).is_err());
    }

    #[test]
    fn an_aborted_dispatch_keeps_the_approval_so_a_human_is_not_asked_twice() {
        let (store, id) = store_with_lease();
        store.claim(&id).unwrap();
        store.begin_dispatch(&id).unwrap();
        // The dispatch was blocked on an authentication step.
        let lease = store.abort_dispatch(&id).unwrap();
        assert_eq!(lease.state, LeaseState::Claimed);
        // The same caller can carry on without a new approval.
        assert!(store.begin_dispatch(&id).is_ok());
    }

    #[test]
    fn an_aborted_claim_returns_the_lease_to_the_pool() {
        let (store, id) = store_with_lease();
        store.claim(&id).unwrap();
        assert_eq!(store.abort_claim(&id).unwrap().state, LeaseState::Active);
        assert!(store.claim(&id).is_ok());
    }

    #[test]
    fn a_lease_covers_only_the_call_it_was_issued_for() {
        let (store, id) = store_with_lease();
        assert!(store.covers(&id, "fingerprint-abc"));
        assert!(!store.covers(&id, "fingerprint-xyz"));
        assert!(!store.covers("no-such-lease", "fingerprint-abc"));
    }

    #[test]
    fn a_transition_out_of_order_is_refused() {
        let (store, id) = store_with_lease();
        // Dispatching before claiming is not a legal transition.
        assert!(store.begin_dispatch(&id).is_err());
        assert!(store.consume(&id).is_err());
    }
}
