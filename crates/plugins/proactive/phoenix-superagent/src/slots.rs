//! Worker-slot accounting for the superagent work engine
//! (plan §5.B B4 — "worker slots with the human-priority lane").
//!
//! `WorkerSlots` bounds how many worker launches run concurrently (`max_workers`,
//! plan default 3, bounds 1–16). A slot is held from launch through the turn and
//! background work. A wake for a **person's message** may use one slot beyond the
//! maximum and preempts launches — people never queue behind new work; CI/bot
//! inputs wait for normal slots. The panel renders `running/max, queued, idle`
//! from [`WorkerSlots::used`] / [`WorkerSlots::active`] / [`WorkerSlots::max`].
//!
//! Reservation is **synchronous** and must be called before any `await`: the
//! check-and-count step happens inside a single mutex-guarded call, so two
//! callers racing for the last slot cannot both win. There is no async in this
//! module by design — an `async fn` that checked availability and then counted
//! would open a last-slot race across the await point.
//!
//! [`SlotGuard`] releases its slot on drop, including on early returns and on
//! unwinds through the holder, so a crashed launch cannot leak its slot.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

/// The smallest `max_workers` an operator may configure (plan B4 bounds 1–16).
pub const MIN_WORKERS: usize = 1;

/// The largest `max_workers` an operator may configure (plan B4 bounds 1–16).
pub const MAX_WORKERS_CEILING: usize = 16;

/// How many slots beyond `max` a wake for a person's message may oversubscribe.
pub const HUMAN_LANE_SLOTS: usize = 1;

/// The kind of work requesting a slot.
///
/// New work launches need a normal slot. Waking an existing ticket for a
/// person's message may oversubscribe into the human-priority lane; waking for
/// CI/bot input may not (CI/bot inputs wait for normal slots, plan B4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SlotKind {
    /// Launching a worker for newly accepted work.
    Launch,
    /// Waking an existing ticket's worker; `by_person` marks a wake caused by a
    /// human's message (eligible for the +1 human-priority lane).
    Wake {
        /// Whether the wake was caused by a person (as opposed to CI/bot input).
        by_person: bool,
    },
}

impl fmt::Display for SlotKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Launch => write!(f, "launch"),
            Self::Wake { by_person: true } => write!(f, "wake(person)"),
            Self::Wake { by_person: false } => write!(f, "wake(ci/bot)"),
        }
    }
}

/// Which pool a granted reservation occupies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lane {
    /// One of the `max` regular worker slots.
    Regular,
    /// The single +1 oversubscription lane reserved for person wakes.
    HumanPriority,
}

/// Error returned when a slot request cannot be granted.
///
/// This is a resource-availability signal, not a permission failure: the caller
/// should requeue the work and retry when a slot frees (guards release their
/// slots on drop). It converts into [`phoenix_core::PhoenixError::Unavailable`]
/// so coordinator code can `?` into the shared Phoenix error taxonomy.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("no worker slot available for {attempted}: {reason}")]
pub struct SlotUnavailable {
    /// The request that was refused.
    pub attempted: SlotKind,
    /// Human-readable, secret-free explanation (panel/log safe).
    pub reason: &'static str,
}

/// Map slot exhaustion into the shared Phoenix error taxonomy as an
/// `Unavailable` error (retryable: a slot frees when a guard is dropped).
impl From<SlotUnavailable> for phoenix_core::PhoenixError {
    fn from(value: SlotUnavailable) -> Self {
        phoenix_core::PhoenixError::Unavailable(value.to_string())
    }
}

/// Mutable slot counters, guarded by a `Mutex` inside [`WorkerSlots`].
#[derive(Debug, Default)]
struct Inner {
    /// Occupied regular slots (never exceeds `max`).
    regular: usize,
    /// Occupied human-priority lane slots (never exceeds [`HUMAN_LANE_SLOTS`]).
    human_lane: usize,
}

/// A live worker slot. Dropping the guard releases the slot back to its pool.
///
/// The guard intentionally holds a clone of the shared counter handle, so the
/// reservation survives even if the [`WorkerSlots`] value that granted it is
/// moved or dropped elsewhere.
#[derive(Debug)]
pub struct SlotGuard {
    inner: Arc<Mutex<Inner>>,
    lane: Lane,
    kind: SlotKind,
    released: bool,
}

impl SlotGuard {
    /// The kind of reservation this guard holds.
    pub fn kind(&self) -> SlotKind {
        self.kind
    }

    /// Whether this guard occupies the human-priority oversubscription lane.
    pub fn uses_human_lane(&self) -> bool {
        matches!(self.lane, Lane::HumanPriority)
    }

    /// Release the slot early. Dropping the guard afterwards is a no-op, so
    /// callers may `release()` for clarity and still move the value around.
    pub fn release(mut self) {
        self.release_now();
    }

    /// Free the held slot exactly once — the single code path shared by
    /// [`SlotGuard::release`] and [`Drop::drop`].
    fn release_now(&mut self) {
        if self.released {
            return;
        }
        let mut inner = lock_inner(&self.inner);
        match self.lane {
            Lane::Regular => inner.regular = inner.regular.saturating_sub(1),
            Lane::HumanPriority => inner.human_lane = inner.human_lane.saturating_sub(1),
        }
        self.released = true;
    }
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        self.release_now();
    }
}

/// Lock the counters, surviving a poisoned mutex (a panicked holder must not
/// leave the slot accounting permanently wedged; the counts stay consistent
/// because every mutation is a single guarded arithmetic step).
fn lock_inner(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Synchronous worker-slot accounting with the human-priority lane (plan B4).
///
/// Cloneable: clones share the same counters through an `Arc`, so a coordinator
/// can hand a handle to the dispatch loop and the panel without a second source
/// of truth.
#[derive(Debug, Clone)]
pub struct WorkerSlots {
    max: usize,
    inner: Arc<Mutex<Inner>>,
}

impl WorkerSlots {
    /// Create slot accounting for `max_workers` concurrent workers.
    ///
    /// The value is clamped into the plan B4 bounds `1..=16`: `0` becomes 1
    /// (one worker is always allowed) and anything above 16 is capped at 16.
    pub fn new(max_workers: usize) -> Self {
        Self {
            max: max_workers.clamp(MIN_WORKERS, MAX_WORKERS_CEILING),
            inner: Arc::default(),
        }
    }

    /// The configured (clamped) maximum number of regular worker slots.
    pub fn max(&self) -> usize {
        self.max
    }

    /// Number of regular worker slots currently occupied (`running` in the
    /// panel's `running/max` rendering). Never exceeds [`WorkerSlots::max`].
    pub fn used(&self) -> usize {
        lock_inner(&self.inner).regular
    }

    /// Total live executions: regular slots plus the human-priority
    /// oversubscription lane. `used() <= max()` but `active()` may reach
    /// `max() + 1` while a person wake holds the lane.
    pub fn active(&self) -> usize {
        let inner = lock_inner(&self.inner);
        inner.regular + inner.human_lane
    }

    /// Reserve a slot for `kind`, synchronously.
    ///
    /// Must be called before any `await` so the check-and-count is atomic with
    /// respect to other reservations (plan B4: "reservation is synchronous
    /// before any `await` — no last-slot races").
    ///
    /// * [`SlotKind::Launch`] and [`SlotKind::Wake`] for CI/bot input need a
    ///   free regular slot; at `max` they are refused.
    /// * [`SlotKind::Wake`] for a person prefers a free regular slot and falls
    ///   back to the single human-priority lane, so it succeeds even when all
    ///   `max` regular slots are occupied. When the lane is taken too, the
    ///   request is refused like any other.
    pub fn reserve(&self, kind: SlotKind) -> Result<SlotGuard, SlotUnavailable> {
        let mut inner = lock_inner(&self.inner);
        match kind {
            SlotKind::Launch | SlotKind::Wake { by_person: false } => {
                if inner.regular < self.max {
                    inner.regular += 1;
                    Ok(SlotGuard {
                        inner: Arc::clone(&self.inner),
                        lane: Lane::Regular,
                        kind,
                        released: false,
                    })
                } else {
                    Err(SlotUnavailable {
                        attempted: kind,
                        reason: "all worker slots are in use",
                    })
                }
            }
            SlotKind::Wake { by_person: true } => {
                if inner.regular < self.max {
                    // Prefer a normal slot; never waste the human lane while a
                    // regular slot is free.
                    inner.regular += 1;
                    Ok(SlotGuard {
                        inner: Arc::clone(&self.inner),
                        lane: Lane::Regular,
                        kind,
                        released: false,
                    })
                } else if inner.human_lane < HUMAN_LANE_SLOTS {
                    inner.human_lane += 1;
                    Ok(SlotGuard {
                        inner: Arc::clone(&self.inner),
                        lane: Lane::HumanPriority,
                        kind,
                        released: false,
                    })
                } else {
                    Err(SlotUnavailable {
                        attempted: kind,
                        reason: "all worker slots and the human-priority lane are in use",
                    })
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_workers_are_clamped_into_plan_bounds() {
        assert_eq!(
            WorkerSlots::new(0).max(),
            1,
            "0 clamps up to the floor of 1"
        );
        assert_eq!(
            WorkerSlots::new(3).max(),
            3,
            "an in-bounds value passes through"
        );
        assert_eq!(
            WorkerSlots::new(99).max(),
            16,
            "99 clamps down to the ceiling of 16"
        );
    }

    #[test]
    fn max_enforcement_fails_launches_at_the_limit() {
        let slots = WorkerSlots::new(2);
        let a = slots.reserve(SlotKind::Launch).expect("first launch");
        let b = slots.reserve(SlotKind::Launch).expect("second launch");
        assert_eq!(slots.used(), 2);
        assert_eq!(slots.active(), 2);
        let err = slots
            .reserve(SlotKind::Launch)
            .expect_err("third launch must be refused at max");
        assert_eq!(err.attempted, SlotKind::Launch);
        assert_eq!(slots.used(), 2, "a refused reservation must not count");
        drop(a);
        drop(b);
        assert_eq!(slots.used(), 0);
        assert!(
            slots.reserve(SlotKind::Launch).is_ok(),
            "freed slots accept launches again"
        );
    }

    #[test]
    fn person_wake_uses_the_plus_one_lane_at_max() {
        let slots = WorkerSlots::new(2);
        let _a = slots.reserve(SlotKind::Launch).unwrap();
        let _b = slots.reserve(SlotKind::Launch).unwrap();
        let wake = slots
            .reserve(SlotKind::Wake { by_person: true })
            .expect("a person wake must succeed via the extra slot");
        assert!(wake.uses_human_lane());
        assert_eq!(slots.used(), 2, "the lane is not a regular slot");
        assert_eq!(slots.active(), 3, "max + 1 oversubscription");
    }

    #[test]
    fn launch_is_blocked_at_max_while_person_wake_succeeds() {
        let slots = WorkerSlots::new(3);
        // Bind every guard: dropping it would free the slot again.
        let held: Vec<_> = (0..3)
            .map(|_| slots.reserve(SlotKind::Launch).expect("slot under max"))
            .collect();
        assert_eq!(held.len(), 3);
        assert!(
            slots.reserve(SlotKind::Launch).is_err(),
            "launch blocked at max"
        );
        assert!(
            slots.reserve(SlotKind::Wake { by_person: false }).is_err(),
            "ci/bot wakes wait for normal slots"
        );
        assert!(
            slots.reserve(SlotKind::Wake { by_person: true }).is_ok(),
            "a person's wake never queues behind new work"
        );
    }

    #[test]
    fn the_human_lane_holds_only_one_wake() {
        let slots = WorkerSlots::new(1);
        let _a = slots.reserve(SlotKind::Launch).unwrap();
        let _p1 = slots.reserve(SlotKind::Wake { by_person: true }).unwrap();
        assert!(
            slots.reserve(SlotKind::Wake { by_person: true }).is_err(),
            "a second person wake at max+1 must wait like everyone else"
        );
        assert_eq!(slots.active(), 2);
    }

    #[test]
    fn person_wake_prefers_a_free_regular_slot() {
        let slots = WorkerSlots::new(2);
        let _a = slots.reserve(SlotKind::Launch).unwrap();
        let wake = slots.reserve(SlotKind::Wake { by_person: true }).unwrap();
        assert!(
            !wake.uses_human_lane(),
            "the lane stays free while regular slots exist"
        );
        assert_eq!(slots.used(), 2);
        assert_eq!(slots.active(), 2);
    }

    #[test]
    fn guard_drop_frees_the_occupied_lane() {
        let slots = WorkerSlots::new(1);
        let launch = slots.reserve(SlotKind::Launch).unwrap();
        let p1 = slots.reserve(SlotKind::Wake { by_person: true }).unwrap();
        assert!(slots.reserve(SlotKind::Wake { by_person: true }).is_err());
        drop(p1);
        assert_eq!(slots.active(), 1, "the lane freed with the guard");
        let p2 = slots.reserve(SlotKind::Wake { by_person: true }).unwrap();
        assert!(p2.uses_human_lane());
        drop(launch);
        assert_eq!(slots.used(), 0);
        assert!(slots.reserve(SlotKind::Launch).is_ok());
    }

    #[test]
    fn explicit_release_then_drop_does_not_double_count() {
        let slots = WorkerSlots::new(2);
        let guard = slots.reserve(SlotKind::Launch).unwrap();
        // `release` consumes the guard; a later `drop` would double-move.
        guard.release();
        assert_eq!(slots.used(), 0, "release must free exactly one slot");
    }

    #[test]
    fn guards_survive_their_granting_handle() {
        let guard = {
            let slots = WorkerSlots::new(1);
            slots.reserve(SlotKind::Launch).unwrap()
            // `slots` dropped here; the guard still holds the shared counters.
        };
        assert_eq!(guard.kind(), SlotKind::Launch);
        let shared = WorkerSlots::new(1);
        // A fresh instance is unaffected; releasing the orphan guard must not
        // underflow anyone else's counters.
        guard.release();
        assert_eq!(shared.used(), 0);
    }

    #[test]
    fn reservations_are_coordinated_across_threads() {
        let slots = Arc::new(WorkerSlots::new(2));
        let s2 = Arc::clone(&slots);
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let s = Arc::clone(&s2);
                // The guard moves to the joining thread, so a winner's slot
                // stays occupied until the assertions below finish — an early
                // drop must not hand capacity to a later racer.
                std::thread::spawn(move || s.reserve(SlotKind::Launch))
            })
            .collect();
        let mut granted = 0;
        let mut live_guards = Vec::new();
        for handle in handles {
            if let Ok(guard) = handle.join().expect("reservation thread did not panic") {
                granted += 1;
                live_guards.push(guard);
            }
        }
        assert_eq!(
            granted, 2,
            "exactly `max` of the four racing reservations win"
        );
        assert_eq!(slots.used(), 2);
        drop(live_guards);
    }

    #[test]
    fn slot_unavailable_renders_and_maps_into_phoenix_error() {
        let slots = WorkerSlots::new(1);
        let _a = slots.reserve(SlotKind::Launch).unwrap();
        let err = slots
            .reserve(SlotKind::Wake { by_person: false })
            .unwrap_err();
        let rendered = err.to_string();
        assert!(rendered.contains("wake(ci/bot)"), "{rendered}");
        let phoenix: phoenix_core::PhoenixError = err.into();
        assert!(phoenix.is_retryable(), "a freed slot makes retry plausible");
    }
}
