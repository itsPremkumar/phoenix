use std::collections::BTreeMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaseState {
    Active,
    Claimed,
    Dispatching,
    Consumed,
}

impl LeaseState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityLease {
    pub id: String,
    pub capability: String,
    pub fingerprint: String,
    pub state: LeaseState,
    pub origin: crate::trust::origin::Origin,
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

#[derive(Debug, Default)]
pub struct LeaseStore {
    leases: Mutex<BTreeMap<String, CapabilityLease>>,
}

impl LeaseStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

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

    pub fn get(&self, id: &str) -> Option<CapabilityLease> {
        self.lock().get(id).cloned()
    }

    pub fn leases(&self) -> Vec<CapabilityLease> {
        self.lock().values().cloned().collect()
    }

    /// Claim an active lease.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError::NotFound`] for an unknown lease,
    /// [`LeaseError::AlreadyClaimed`] when another caller holds it, and
    /// [`LeaseError::InvalidTransition`] when it is not active.
    pub fn claim(&self, id: &str) -> Result<CapabilityLease, LeaseError> {
        self.transition(id, LeaseState::Active, LeaseState::Claimed)
    }

    /// Mark a claimed lease as being dispatched.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError::NotFound`] for an unknown lease and
    /// [`LeaseError::InvalidTransition`] when it is not claimed.
    pub fn begin_dispatch(&self, id: &str) -> Result<CapabilityLease, LeaseError> {
        self.transition(id, LeaseState::Claimed, LeaseState::Dispatching)
    }

    /// Mark a dispatching lease as consumed.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError::NotFound`] for an unknown lease and
    /// [`LeaseError::InvalidTransition`] when it is not dispatching.
    pub fn consume(&self, id: &str) -> Result<CapabilityLease, LeaseError> {
        self.transition(id, LeaseState::Dispatching, LeaseState::Consumed)
    }

    /// Return a dispatching lease to the claimed state.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError::NotFound`] for an unknown lease and
    /// [`LeaseError::InvalidTransition`] when it is not dispatching.
    pub fn abort_dispatch(&self, id: &str) -> Result<CapabilityLease, LeaseError> {
        self.transition(id, LeaseState::Dispatching, LeaseState::Claimed)
    }

    /// Return a claimed lease to the active state.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError::NotFound`] for an unknown lease and
    /// [`LeaseError::InvalidTransition`] when it is not claimed.
    pub fn abort_claim(&self, id: &str) -> Result<CapabilityLease, LeaseError> {
        self.transition(id, LeaseState::Claimed, LeaseState::Active)
    }

    pub fn covers(&self, id: &str, fingerprint: &str) -> bool {
        self.lock()
            .get(id)
            .is_some_and(|lease| lease.fingerprint == fingerprint)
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
        self.leases
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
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
        assert!(matches!(
            store.claim(&id),
            Err(LeaseError::AlreadyClaimed(_) | LeaseError::InvalidTransition(_, _))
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
        let lease = store.abort_dispatch(&id).unwrap();
        assert_eq!(lease.state, LeaseState::Claimed);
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
        assert!(store.begin_dispatch(&id).is_err());
        assert!(store.consume(&id).is_err());
    }
}
