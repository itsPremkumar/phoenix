use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

pub const MIN_WORKERS: usize = 1;

pub const MAX_WORKERS_CEILING: usize = 16;

pub const HUMAN_LANE_SLOTS: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SlotKind {
    Launch,
    Wake {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lane {
    Regular,
    HumanPriority,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("no worker slot available for {attempted}: {reason}")]
pub struct SlotUnavailable {
    pub attempted: SlotKind,
    pub reason: &'static str,
}

impl From<SlotUnavailable> for phoenix_core::PhoenixError {
    fn from(value: SlotUnavailable) -> Self {
        phoenix_core::PhoenixError::Unavailable(value.to_string())
    }
}

#[derive(Debug, Default)]
struct Inner {
    regular: usize,
    human_lane: usize,
}

#[derive(Debug)]
pub struct SlotGuard {
    inner: Arc<Mutex<Inner>>,
    lane: Lane,
    kind: SlotKind,
    released: bool,
}

impl SlotGuard {
    pub fn kind(&self) -> SlotKind {
        self.kind
    }

    pub fn uses_human_lane(&self) -> bool {
        matches!(self.lane, Lane::HumanPriority)
    }

    pub fn release(mut self) {
        self.release_now();
    }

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

fn lock_inner(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug, Clone)]
pub struct WorkerSlots {
    max: usize,
    inner: Arc<Mutex<Inner>>,
}

impl WorkerSlots {
    pub fn new(max_workers: usize) -> Self {
        Self {
            max: max_workers.clamp(MIN_WORKERS, MAX_WORKERS_CEILING),
            inner: Arc::default(),
        }
    }

    pub fn max(&self) -> usize {
        self.max
    }

    pub fn used(&self) -> usize {
        lock_inner(&self.inner).regular
    }

    pub fn active(&self) -> usize {
        let inner = lock_inner(&self.inner);
        inner.regular + inner.human_lane
    }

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
        guard.release();
        assert_eq!(slots.used(), 0, "release must free exactly one slot");
    }

    #[test]
    fn guards_survive_their_granting_handle() {
        let guard = {
            let slots = WorkerSlots::new(1);
            slots.reserve(SlotKind::Launch).unwrap()
        };
        assert_eq!(guard.kind(), SlotKind::Launch);
        let shared = WorkerSlots::new(1);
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
