//! Slot Allocation and Concurrency Pool Manager ($N + 1$ Reserved Human Slot).

use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::Mutex;
use tracing::{info, warn};

use crate::domain::limits::{DEFAULT_WORKER_CONCURRENCY, RESERVED_HUMAN_SLOT_COUNT};

#[derive(Debug, Clone)]
pub struct SlotManager {
    max_worker_slots: usize,
    reserved_human_slots: usize,
    active_worker_tickets: Arc<Mutex<HashSet<String>>>,
    active_human_tickets: Arc<Mutex<HashSet<String>>>,
}

impl Default for SlotManager {
    fn default() -> Self {
        Self::new(DEFAULT_WORKER_CONCURRENCY, RESERVED_HUMAN_SLOT_COUNT)
    }
}

impl SlotManager {
    pub fn new(max_worker_slots: usize, reserved_human_slots: usize) -> Self {
        Self {
            max_worker_slots,
            reserved_human_slots,
            active_worker_tickets: Arc::new(Mutex::new(HashSet::new())),
            active_human_tickets: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    /// Attempts to acquire a slot for a ticket.
    /// If `is_human_wake` is true, can utilize the dedicated reserved human slot.
    pub async fn try_acquire_slot(&self, ticket_id: &str, is_human_wake: bool) -> bool {
        let mut workers = self.active_worker_tickets.lock().await;
        let mut humans = self.active_human_tickets.lock().await;

        if workers.contains(ticket_id) || humans.contains(ticket_id) {
            return true; // Already holds a slot
        }

        // 1. Try standard worker slot
        if workers.len() < self.max_worker_slots {
            workers.insert(ticket_id.to_string());
            info!(
                ticket_id = %ticket_id,
                active_workers = workers.len(),
                max = self.max_worker_slots,
                "allocated normal worker slot"
            );
            return true;
        }

        // 2. If human wake and standard slots full, try reserved human slot
        if is_human_wake && humans.len() < self.reserved_human_slots {
            humans.insert(ticket_id.to_string());
            info!(
                ticket_id = %ticket_id,
                active_human_slots = humans.len(),
                "allocated dedicated reserved human slot (normal pool full)"
            );
            return true;
        }

        warn!(
            ticket_id = %ticket_id,
            is_human_wake,
            active_workers = workers.len(),
            "slot allocation failed, ticket queued"
        );
        false
    }

    /// Releases any held slot when a turn ends or ticket moves to idle/blocked.
    pub async fn release_slot(&self, ticket_id: &str) {
        let mut workers = self.active_worker_tickets.lock().await;
        let mut humans = self.active_human_tickets.lock().await;

        let released_worker = workers.remove(ticket_id);
        let released_human = humans.remove(ticket_id);

        if released_worker || released_human {
            info!(
                ticket_id = %ticket_id,
                remaining_workers = workers.len(),
                remaining_humans = humans.len(),
                "released worker execution slot"
            );
        }
    }

    /// Returns count of active executing tickets.
    pub async fn active_count(&self) -> (usize, usize) {
        let workers = self.active_worker_tickets.lock().await;
        let humans = self.active_human_tickets.lock().await;
        (workers.len(), humans.len())
    }
}
