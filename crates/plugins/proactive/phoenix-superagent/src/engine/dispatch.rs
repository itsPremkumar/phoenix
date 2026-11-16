use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use tracing::info;

use crate::domain::limits::{DEFAULT_WORKER_CONCURRENCY, RESERVED_HUMAN_SLOT_COUNT};
use crate::slots::{SlotGuard, SlotKind, SlotUnavailable, WorkerSlots};

#[derive(Debug, Clone)]
pub struct SlotManager {
    workers: WorkerSlots,
    held: Arc<Mutex<HashMap<String, SlotGuard>>>,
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

    pub fn max_workers(&self) -> usize {
        self.workers.max()
    }

    pub fn used(&self) -> usize {
        self.workers.used()
    }

    pub fn active(&self) -> usize {
        self.workers.active()
    }

    pub async fn try_acquire_slot(&self, ticket_id: &str, is_human_wake: bool) -> bool {
        self.try_acquire_kind(ticket_id, map_kind(is_human_wake))
            .is_ok()
    }

    pub fn try_acquire_kind(&self, ticket_id: &str, kind: SlotKind) -> Result<(), SlotUnavailable> {
        let mut held = lock_held(&self.held);
        if held.contains_key(ticket_id) {
            return Ok(());
        }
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

    pub async fn active_count(&self) -> (usize, usize) {
        let regular = self.workers.used();
        let total = self.workers.active();
        (regular, total.saturating_sub(regular))
    }
}

fn map_kind(is_human_wake: bool) -> SlotKind {
    if is_human_wake {
        SlotKind::Wake { by_person: true }
    } else {
        SlotKind::Launch
    }
}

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
