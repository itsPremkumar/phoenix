//! Characterization of the two task-execution cores, as described in
//! `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md` §3.2.
//!
//! This module is deliberately **inert**: it records the distinct behaviors of
//! `execute_verified_claim_inner` (the canonical worker path in `lib.rs`) and
//! `execute_claimed_task` (the legacy direct path) as data and pure helpers so
//! a future single execution core can reproduce either one exactly. No
//! existing loop is changed or called from here.
//!
//! Canonical path (the [`ExecutionHooks::default`] profile): a `TaskExecutor`
//! runs and verifies the claim, a guardian may reject a verified result into
//! `AwaitingVerification` with a parked report, swarms are settled after the
//! claim, cancellation waits are bounded at five seconds, a lost lease is
//! rechecked against task state before deciding the outcome, shutdown is a
//! select branch, and the worker runs the bounded auto-review sweep.
//!
//! Legacy direct path ([`ExecutionHooks::legacy_direct`]): an `AgentRunner` is
//! awaited directly, there is no guardian/park/verification stage, no swarm
//! settlement, no state recheck after a lost lease, no shutdown select branch,
//! and no auto-review sweep; on lease loss the in-flight execution is awaited
//! without a deadline (`CancelWait::Unbounded`).

use std::time::{Duration, Instant};

/// Which executor the loop drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExecutorStrategy {
    /// Legacy direct path: `AgentRunner::execute_claimed_task_cancellable`.
    AgentRunner,
    /// Canonical path: `TaskExecutor::execute_and_verify`, which runs the
    /// agent and then its verifier (and a second-worker reviewer when paired).
    #[default]
    TaskExecutor,
}

/// How long to wait for an in-flight execution to stop after cancellation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelWait {
    /// Await the executor without a deadline (the legacy lease-loss path uses
    /// a bare `execution.await`).
    Unbounded,
    /// Bound the wait with `tokio::time::timeout(Duration::from_secs(n), …)`.
    Seconds(u64),
}

impl Default for CancelWait {
    fn default() -> Self {
        // `#[default]` is only valid on unit variants; the canonical
        // verified-claim core uses a five-second bounded wait.
        Self::Seconds(5)
    }
}

/// Policy options that distinguish the two execution cores.
///
/// Defaults reproduce `execute_verified_claim_inner`; use
/// [`ExecutionHooks::legacy_direct`] to reproduce `execute_claimed_task`.
/// All fields are inert until a future common core consults them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionHooks {
    /// Executor interface used by the loop.
    pub executor: ExecutorStrategy,

    /// Review a verified result with the guardian; a rejection parks the task
    /// as `AwaitingVerification` instead of completing it.
    pub guardian_enabled: bool,

    /// Park the claim via `park_task_claim_for_verification` when the executor
    /// reports `AwaitingVerification`, rather than returning no outcome.
    pub park_on_awaiting: bool,

    /// Settle swarms for the claim's goal after the execution attempt.
    pub swarm_settle: bool,

    /// Bound the post-cancellation wait for the executor.
    pub cancel_wait: CancelWait,

    /// After a lease heartbeat reports loss, re-read the task and accept
    /// `completed` / an unowned `verifying` task before reporting failure.
    pub lease_state_recheck: bool,

    /// Include an external shutdown token as a `tokio::select!` branch.
    pub shutdown_branch: bool,

    /// Lease seconds are divided by this value to get the heartbeat interval.
    /// Both current loops use a divisor of 3 (with a one-second floor).
    pub heartbeat_divisor: u32,

    /// Run the bounded auto-review sweep for parked low-risk tasks in the
    /// worker loop.
    pub auto_review_enabled: bool,
}

impl Default for ExecutionHooks {
    /// Current canonical `execute_verified_claim_inner` behavior.
    fn default() -> Self {
        Self {
            executor: ExecutorStrategy::TaskExecutor,
            guardian_enabled: true,
            park_on_awaiting: true,
            swarm_settle: true,
            cancel_wait: CancelWait::Seconds(5),
            lease_state_recheck: true,
            shutdown_branch: true,
            heartbeat_divisor: 3,
            auto_review_enabled: true,
        }
    }
}

impl ExecutionHooks {
    /// Legacy `execute_claimed_task` behavior: direct runner, no guardian or
    /// verification parking, no swarm settlement, no lease-state recheck or
    /// shutdown branch, unbounded wait on lease loss, and no auto-review.
    /// The heartbeat interval rule is unchanged (lease / 3, minimum 1s).
    pub fn legacy_direct() -> Self {
        Self {
            executor: ExecutorStrategy::AgentRunner,
            guardian_enabled: false,
            park_on_awaiting: false,
            swarm_settle: false,
            // The legacy lease-loss branch awaits `execution` with no timeout.
            cancel_wait: CancelWait::Unbounded,
            lease_state_recheck: false,
            shutdown_branch: false,
            heartbeat_divisor: 3,
            auto_review_enabled: false,
        }
    }
}

/// Heartbeat interval used by both loops: `lease_secs / divisor`, with a
/// minimum of one second. A zero divisor is treated as one so the helper can
/// never divide by zero; the real loops always pass 3.
pub fn heartbeat_interval(lease_secs: u64, divisor: u32) -> Duration {
    let divisor = u64::from(divisor.max(1));
    Duration::from_secs((lease_secs / divisor).max(1))
}

/// Remaining time allowed for an executor to stop after cancellation.
///
/// `None` means there is no deadline ([`CancelWait::Unbounded`]); `Some(..)`
/// is the remaining allowance at `now`, saturating to zero once elapsed.
pub fn cancel_wait_deadline(wait: CancelWait, started: Instant, now: Instant) -> Option<Duration> {
    match wait {
        CancelWait::Unbounded => None,
        CancelWait::Seconds(secs) => {
            let deadline = started
                .checked_add(Duration::from_secs(secs))
                .unwrap_or(started);
            Some(deadline.saturating_duration_since(now))
        }
    }
}

/// Outcome reported when a heartbeat discovers the lease was lost and the
/// policy rechecks task state.
///
/// Matches `execute_verified_claim_inner`: state `completed` wins regardless
/// of ownership; state `verifying` with no owner (`unowned`) means the task was
/// parked for verification; every other state is a permission failure.
pub fn outcome_for_lease_loss(state: &str, unowned: bool) -> &'static str {
    match state {
        "completed" => "Completed",
        "verifying" if unowned => "AwaitingVerification",
        _ => "PermissionDenied",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_canonical_verified_claim() {
        let hooks = ExecutionHooks::default();
        assert_eq!(hooks.executor, ExecutorStrategy::TaskExecutor);
        assert!(hooks.guardian_enabled);
        assert!(hooks.park_on_awaiting);
        assert!(hooks.swarm_settle);
        assert_eq!(hooks.cancel_wait, CancelWait::Seconds(5));
        assert!(hooks.lease_state_recheck);
        assert!(hooks.shutdown_branch);
        assert_eq!(hooks.heartbeat_divisor, 3);
        assert!(hooks.auto_review_enabled);
    }

    #[test]
    fn legacy_direct_matches_direct_claimed_task() {
        let hooks = ExecutionHooks::legacy_direct();
        assert_eq!(hooks.executor, ExecutorStrategy::AgentRunner);
        assert!(!hooks.guardian_enabled);
        assert!(!hooks.park_on_awaiting);
        assert!(!hooks.swarm_settle);
        assert_eq!(hooks.cancel_wait, CancelWait::Unbounded);
        assert!(!hooks.lease_state_recheck);
        assert!(!hooks.shutdown_branch);
        assert_eq!(hooks.heartbeat_divisor, 3);
        assert!(!hooks.auto_review_enabled);
    }

    #[test]
    fn heartbeat_interval_divides_and_floors_at_one_second() {
        assert_eq!(heartbeat_interval(90, 3), Duration::from_secs(30));
        assert_eq!(heartbeat_interval(2, 3), Duration::from_secs(1));
        assert_eq!(heartbeat_interval(0, 3), Duration::from_secs(1));
        // A zero divisor is guarded rather than panicking.
        assert_eq!(heartbeat_interval(9, 0), Duration::from_secs(9));
    }

    #[test]
    fn cancel_wait_deadline_tracks_remaining_allowance() {
        let start = Instant::now();
        assert_eq!(
            cancel_wait_deadline(CancelWait::Unbounded, start, start),
            None
        );
        assert_eq!(
            cancel_wait_deadline(
                CancelWait::Seconds(5),
                start,
                start + Duration::from_secs(2)
            ),
            Some(Duration::from_secs(3))
        );
        assert_eq!(
            cancel_wait_deadline(
                CancelWait::Seconds(5),
                start,
                start + Duration::from_secs(5)
            ),
            Some(Duration::ZERO)
        );
        assert_eq!(
            cancel_wait_deadline(
                CancelWait::Seconds(5),
                start,
                start + Duration::from_secs(30)
            ),
            Some(Duration::ZERO)
        );
    }

    #[test]
    fn outcome_for_lease_loss_maps_task_states() {
        assert_eq!(outcome_for_lease_loss("completed", false), "Completed");
        assert_eq!(outcome_for_lease_loss("completed", true), "Completed");
        assert_eq!(
            outcome_for_lease_loss("verifying", true),
            "AwaitingVerification"
        );
        assert_eq!(
            outcome_for_lease_loss("verifying", false),
            "PermissionDenied"
        );
        assert_eq!(outcome_for_lease_loss("running", true), "PermissionDenied");
        assert_eq!(outcome_for_lease_loss("unknown", false), "PermissionDenied");
    }

    /// `execute_claimed_task` awaits the executor without a deadline on lease
    /// loss; `execute_verified_claim_inner` uses `tokio::time::timeout(5s, ..)`.
    #[test]
    fn cancel_wait_parity_unbounded_vs_five_seconds() {
        let start = Instant::now();
        let legacy = ExecutionHooks::legacy_direct();
        let canonical = ExecutionHooks::default();
        assert_eq!(legacy.cancel_wait, CancelWait::Unbounded);
        assert_eq!(canonical.cancel_wait, CancelWait::Seconds(5));
        assert_eq!(
            cancel_wait_deadline(legacy.cancel_wait, start, start + Duration::from_secs(30)),
            None,
            "the legacy path never expires its executor wait"
        );
        assert_eq!(
            cancel_wait_deadline(canonical.cancel_wait, start, start + Duration::from_secs(2)),
            Some(Duration::from_secs(3))
        );
    }

    /// Both loops compute `Duration::from_secs((lease_secs / 3).max(1))`.
    #[test]
    fn both_execution_profiles_share_the_heartbeat_divisor() {
        let canonical = ExecutionHooks::default();
        let legacy = ExecutionHooks::legacy_direct();
        assert_eq!(canonical.heartbeat_divisor, 3);
        assert_eq!(legacy.heartbeat_divisor, 3);
        for hooks in [&canonical, &legacy] {
            assert_eq!(
                heartbeat_interval(90, hooks.heartbeat_divisor),
                Duration::from_secs(30)
            );
            assert_eq!(
                heartbeat_interval(2, hooks.heartbeat_divisor),
                Duration::from_secs(1)
            );
        }
    }

    #[test]
    fn lease_loss_outcome_profile_matches_the_state_recheck_flag() {
        let canonical = ExecutionHooks::default();
        let legacy = ExecutionHooks::legacy_direct();
        assert!(canonical.lease_state_recheck);
        assert!(!legacy.lease_state_recheck);
        // Only the canonical profile consults the re-awaited task state after
        // losing the lease; these are the strings it reports.
        assert_eq!(outcome_for_lease_loss("completed", false), "Completed");
        assert_eq!(
            outcome_for_lease_loss("verifying", true),
            "AwaitingVerification"
        );
        assert_eq!(
            outcome_for_lease_loss("verifying", false),
            "PermissionDenied"
        );
    }

    #[test]
    fn legacy_direct_semantics_match_execute_claimed_task_field_by_field() {
        let legacy = ExecutionHooks::legacy_direct();
        // execute_claimed_task calls `execute_claimed_task_cancellable`
        // directly (no TaskExecutor verification stage).
        assert_eq!(legacy.executor, ExecutorStrategy::AgentRunner);
        assert!(!legacy.guardian_enabled);
        assert!(!legacy.park_on_awaiting);
        // It neither settles swarms nor runs the auto-review sweep.
        assert!(!legacy.swarm_settle);
        assert!(!legacy.auto_review_enabled);
        // It has no shutdown select branch and reports a plain permission
        // error after a lease loss (no task-state recheck).
        assert!(!legacy.shutdown_branch);
        assert!(!legacy.lease_state_recheck);
        assert_eq!(legacy.cancel_wait, CancelWait::Unbounded);
        assert_eq!(legacy.heartbeat_divisor, 3);
    }
}
