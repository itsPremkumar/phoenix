//! Slot Allocation and Concurrency Pool Manager.
//!
//! This is the engine's **single slot authority bridge**: the public
//! `SlotManager` API is unchanged (ticket-keyed, async, `(workers, humans)`
//! counting), but the accounting underneath is [`crate::slots::WorkerSlots`]
//! (plan §5.B B4 — "worker slots with the human-priority lane"). There is now
//! exactly ONE slot semantics in the crate; this wrapper only translates.
//!
//! # Kind mapping
//!
//! * `try_acquire_slot(ticket_id, is_human_wake = false)` — a **launch** of new
//!   work → [`SlotKind::Launch`]. Needs a free regular slot; refused at `max`.
//! * `try_acquire_slot(ticket_id, is_human_wake = true)` — a **wake** caused by
//!   a person's message → [`SlotKind::Wake { by_person: true }`]. Prefers a
//!   free regular slot, falls back to the single +1 human-priority lane
//!   ([`HUMAN_LANE_SLOTS`]), so people never queue behind new work.
//! * A wake for CI/bot input would map to [`SlotKind::Wake { by_person: false }]`;
//!   the historical boolean API cannot express it, so callers that need it
//!   should move to `reserve_slot_kind` (additive, below).
//!
//! # Compatibility notes
//!
//! * `SlotManager::new(max_worker_slots, reserved_human_slots)` keeps its
//!   signature. `reserved_human_slots` is **advisory** from now on: the
//!   human-priority lane is fixed at [`HUMAN_LANE_SLOTS`] (1) by the single
//!   slot semantics, which matches the historical default
//!   (`RESERVED_HUMAN_SLOT_COUNT == 1`) and every in-repo caller.
//! * `max_worker_slots` is clamped into the plan bounds 1..=16 by
//!   [`WorkerSlots::new`].
//! * Reservation stays synchronous where it matters: [`WorkerSlots::reserve`]
//!   is a single mutex-guarded call with no `await`, so two callers racing for
//!   the last slot cannot both win. The ticket→guard map is a `std::sync::Mutex`
//!   that is never held across an `await`.
//! * Guards release on drop, including unwinds, so a crashed launch cannot
//!   leak its slot (same guarantee as before, now from [`SlotGuard`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use tracing::info;

use crate::domain::limits::{DEFAULT_WORKER_CONCURRENCY, RESERVED_HUMAN_SLOT_COUNT};
use crate::slots::{SlotGuard, SlotKind, SlotUnavailable, WorkerSlots};

/// Ticket-keyed slot manager bridging onto the crate's single slot
/// implementation ([`WorkerSlots`]).
#[derive(Debug, Clone)]
pub struct SlotManager {
    workers: WorkerSlots,
    /// Ticket id → live guard. Dropping/removing the guard frees the slot.
    held: Arc<Mutex<HashMap<String, SlotGuard>>>,
    /// Retained for API compatibility only; see the module docs.
    reserved_human_slots: usize,
}

impl Default for SlotManager {
    fn default() -> Self {
        Self::new(DEFAULT_WORKER_CONCURRENCY, RESERVED_HUMAN_SLOT_COUNT)
    }
}

impl SlotManager {
    pub fn new(max_worker_slots: usize, reserved_human_slots: usize) -> Self {
        Self {
            workers: WorkerSlots::new(max_worker_slots),
            held: Arc::default(),
            reserved_human_slots,
        }
    }

    /// The configured (clamped) maximum number of regular worker slots.
    /// Additive accessor over the single slot semantics.
    pub fn max_workers(&self) -> usize {
        self.workers.max()
    }

    /// Number of regular slots currently occupied. Additive accessor.
    pub fn used(&self) -> usize {
        self.workers.used()
    }

    /// Total live executions including the human-priority lane (may reach
    /// `max + 1` while a person wake holds the lane). Additive accessor.
    pub fn active(&self) -> usize {
        self.workers.active()
    }

    /// Attempts to acquire a slot for a ticket.
    /// If `is_human_wake` is true, the reservation may use the single +1
    /// human-priority lane when all regular slots are occupied (plan §5.B B4).
    /// A ticket that already holds a slot keeps it (idempotent re-acquire).
    pub async fn try_acquire_slot(&self, ticket_id: &str, is_human_wake: bool) -> bool {
        self.try_acquire_kind(ticket_id, map_kind(is_human_wake))
            .is_ok()
    }

    /// Additive kind-explicit reservation: the wake boolean cannot express
    /// `SlotKind::Wake { by_person: false }` (a CI/bot wake), so callers that
    /// know the trigger's origin reserve by [`SlotKind`] directly. Same
    /// semantics and accounting as [`SlotManager::try_acquire_slot`].
    pub fn try_acquire_kind(&self, ticket_id: &str, kind: SlotKind) -> Result<(), SlotUnavailable> {
        let mut held = lock_held(&self.held);
        if held.contains_key(ticket_id) {
            return Ok(()); // Already holds a slot.
        }
        // Synchronous check-and-count inside WorkerSlots: no `await` between
        // the availability check and the counter bump (plan §5.B B4).
        let guard = self.workers.reserve(kind)?;
        held.insert(ticket_id.to_string(), guard);
        info!(
            ticket_id = %ticket_id,
            kind = %kind,
            active = self.workers.active(),
            max = self.workers.max(),
            "allocated worker slot"
        );
        Ok(())
    }

    /// Releases any held slot when a turn ends or ticket moves to idle/blocked.
    /// Ticket-keyed: whichever lane the ticket occupies is freed.
    pub async fn release_slot(&self, ticket_id: &str) {
        let released = lock_held(&self.held).remove(ticket_id).is_some();
        if released {
            info!(
                ticket_id = %ticket_id,
                active = self.workers.active(),
                used = self.workers.used(),
                "released worker execution slot"
            );
        }
    }

    /// Returns count of active executing tickets as `(regular, human_lane)`.
    /// The historical `(workers, humans)` shape: `human_lane` is the +1
    /// oversubscription lane occupancy (0 or 1).
    pub async fn active_count(&self) -> (usize, usize) {
        let regular = self.workers.used();
        let total = self.workers.active();
        (regular, total.saturating_sub(regular))
    }
}

/// Map the legacy wake boolean onto the single slot semantics.
///
/// `is_human_wake == true` → [`SlotKind::Wake { by_person: true }`] (a person's
/// message; eligible for the +1 lane). `false` → [`SlotKind::Launch`] (new
/// work; CI/bot inputs wait for normal slots exactly like launches).
fn map_kind(is_human_wake: bool) -> SlotKind {
    if is_human_wake {
        SlotKind::Wake { by_person: true }
    } else {
        SlotKind::Launch
    }
}

/// Lock the ticket→guard map, surviving a poisoned mutex (a panicked holder
/// must not wedge the slot accounting; removing an entry is the only mutation
/// besides insertion and both are single guarded steps).
fn lock_held(
    held: &Mutex<HashMap<String, SlotGuard>>,
) -> MutexGuard<'_, HashMap<String, SlotGuard>> {
    held.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn slot_bridging_person_wake_at_max() {
        // Pins the legacy (2, 1) contract end-to-end over WorkerSlots: two
        // launches fill max, a third launch is refused, the same ticket as a
        // person wake bridges into the +1 lane, a second person wake waits,
        // and a ticket-keyed release frees a regular slot.
        let slots = SlotManager::new(2, 1);

        assert!(slots.try_acquire_slot("t1", false).await);
        assert!(slots.try_acquire_slot("t2", false).await);
        assert_eq!(slots.active_count().await, (2, 0));
        assert!(
            !slots.try_acquire_slot("t3", false).await,
            "launches are refused at max"
        );

        assert!(
            slots.try_acquire_slot("t3", true).await,
            "a person wake must use the +1 human-priority lane at max"
        );
        assert_eq!(
            slots.active_count().await,
            (2, 1),
            "the lane is not a regular slot"
        );
        assert_eq!(slots.active(), 3, "max + 1 oversubscription");

        assert!(
            !slots.try_acquire_slot("t4", true).await,
            "the lane holds only one wake; a second waits like everyone else"
        );

        slots.release_slot("t1").await;
        assert!(
            slots.try_acquire_slot("t4", false).await,
            "a freed regular slot accepts launches again"
        );
    }

    #[tokio::test]
    async fn person_wake_prefers_a_free_regular_slot() {
        let slots = SlotManager::new(2, 1);
        assert!(slots.try_acquire_slot("t1", false).await);
        assert!(slots.try_acquire_slot("t2", true).await);
        assert_eq!(
            slots.active_count().await,
            (2, 0),
            "the lane stays free while regular slots exist"
        );
    }

    #[tokio::test]
    async fn ticket_keyed_release_frees_the_lane() {
        let slots = SlotManager::new(1, 1);
        assert!(slots.try_acquire_slot("t1", false).await);
        assert!(slots.try_acquire_slot("t2", true).await);
        assert!(!slots.try_acquire_slot("t3", true).await);

        slots.release_slot("t2").await;
        assert!(
            slots.try_acquire_slot("t3", true).await,
            "releasing the lane ticket frees the human-priority lane"
        );
        assert_eq!(slots.active_count().await, (1, 1));
    }

    #[tokio::test]
    async fn reacquiring_a_held_ticket_does_not_double_count() {
        let slots = SlotManager::new(2, 1);
        assert!(slots.try_acquire_slot("t1", false).await);
        assert!(
            slots.try_acquire_slot("t1", false).await,
            "a ticket already holding a slot keeps it"
        );
        assert!(slots.try_acquire_slot("t1", true).await);
        assert_eq!(slots.active_count().await, (1, 0), "no double reservation");
    }

    #[tokio::test]
    async fn release_of_an_unknown_ticket_is_a_noop() {
        let slots = SlotManager::new(1, 1);
        slots.release_slot("ghost").await;
        assert_eq!(slots.active_count().await, (0, 0));
    }

    #[test]
    fn max_workers_are_clamped_through_the_bridge() {
        assert_eq!(SlotManager::new(0, 0).max_workers(), 1);
        assert_eq!(SlotManager::new(99, 0).max_workers(), 16);
        assert_eq!(SlotManager::new(5, 2).max_workers(), 5);
        // The legacy default keeps the historical pool size.
        assert_eq!(
            SlotManager::default().max_workers(),
            DEFAULT_WORKER_CONCURRENCY
        );
        assert_eq!(
            SlotManager::default().reserved_human_slots,
            RESERVED_HUMAN_SLOT_COUNT
        );
    }

    #[test]
    fn ci_bot_wakes_are_expressible_through_the_kind_api() {
        let slots = SlotManager::new(1, 1);
        let _a = slots.try_acquire_kind("t1", SlotKind::Launch).unwrap();
        assert!(
            slots
                .try_acquire_kind("t2", SlotKind::Wake { by_person: false })
                .is_err(),
            "CI/bot wakes wait for normal slots (never use the human lane)"
        );
        assert!(
            slots
                .try_acquire_kind("t3", SlotKind::Wake { by_person: true })
                .is_ok(),
            "person wakes still bridge into the lane"
        );
    }

    #[test]
    fn kind_mapping_is_documented_and_total() {
        assert_eq!(map_kind(false), SlotKind::Launch);
        assert_eq!(map_kind(true), SlotKind::Wake { by_person: true });
        assert_eq!(map_kind(true).to_string(), "wake(person)");
        assert_eq!(map_kind(false).to_string(), "launch");
    }

    #[test]
    fn guards_survive_their_granting_manager_clone() {
        // Clones share one accounting source of truth (Arc'd counters + map).
        let slots = SlotManager::new(1, 1);
        let clone = slots.clone();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            assert!(clone.try_acquire_slot("t1", false).await);
            assert!(
                !slots.try_acquire_slot("t2", false).await,
                "shared counters"
            );
            slots.release_slot("t1").await;
            assert!(clone.try_acquire_slot("t2", false).await);
        });
    }
}
