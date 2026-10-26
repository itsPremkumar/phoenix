//! Fencing-token helpers for ordered, reclaim-safe lease writes.
//!
//! A [`FencingToken`] orders lease generations: a higher token always wins, so a worker
//! that lost its lease (and therefore holds a stale, lower token) cannot silently write
//! results after the lease was reassigned to someone else.

use crate::error::{Result, SwarmError};
use crate::types::*;

/// Produce the next fencing token in the sequence.
///
/// `next_fence(prev)` is exactly `prev.next()`: a monotonic, always-increasing token that
/// the store mints whenever a lease is reclaimed/reassigned.
pub fn next_fence(prev: FencingToken) -> FencingToken {
    prev.next()
}

/// Reject a write when the `provided` fence is lower than the `required` (current) fence.
///
/// Returns [`SwarmError::FenceConflict`] when `provided < required`. Workers always stamp
/// state-changing requests with the fence they hold; this is what stops a zombie worker
/// from corrupting a lease it no longer owns.
pub fn check_fence(required: FencingToken, provided: FencingToken) -> Result<()> {
    if provided < required {
        return Err(SwarmError::FenceConflict(
            "lease".to_string(),
            required.as_u64(),
            provided.as_u64(),
        ));
    }
    Ok(())
}
