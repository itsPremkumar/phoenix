use std::sync::atomic::{AtomicU64, Ordering};

/// Lightweight counters for recall/store activity. Swap for a real metrics crate
/// (Prometheus/OTel) by implementing the same surface.
#[derive(Default)]
pub struct MemoryMetrics {
    pub puts: AtomicU64,
    pub gets: AtomicU64,
    pub recalls: AtomicU64,
    pub forgets: AtomicU64,
    pub errors: AtomicU64,
}

impl MemoryMetrics {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn inc_put(&self) {
        self.puts.fetch_add(1, Ordering::Relaxed);
    }
    pub fn inc_get(&self) {
        self.gets.fetch_add(1, Ordering::Relaxed);
    }
    pub fn inc_recall(&self) {
        self.recalls.fetch_add(1, Ordering::Relaxed);
    }
    pub fn inc_forget(&self) {
        self.forgets.fetch_add(1, Ordering::Relaxed);
    }
    pub fn inc_error(&self) {
        self.errors.fetch_add(1, Ordering::Relaxed);
    }
}
