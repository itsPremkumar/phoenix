//! Fenced, atomic, reclaimable task leases.
//!
//! Leases are the unit of exclusive work ownership in a swarm. A worker claims a lease
//! through an atomic compare-and-set (see [`crate::storage::SwarmStore::claim_lease`]);
//! every state-changing request it makes afterwards is stamped with the lease's fencing
//! token, so a worker that lost its lease (and therefore holds a stale, lower fence)
//! cannot corrupt state after the lease was reassigned. See [`fence`], [`claim`], and
//! [`reconcile`] for the pieces.

pub mod claim;
pub mod fence;
pub mod reconcile;

pub use claim::LeaseService;
pub use fence::{check_fence, next_fence};
pub use reconcile::ReconcileReport;
