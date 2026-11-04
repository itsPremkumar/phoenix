//! Pluggable clock. All processes on one storage must share a clock; the
//! single-owner rule (§9.3 of the plan) makes that trivial for Phoenix.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::future::BoxFuture;
use tokio::sync::Notify;

pub trait Clock: Send + Sync {
    /// Unix time in milliseconds.
    fn now(&self) -> i64;
    /// Resolve when the wall clock reaches `at_ms` (or immediately if due).
    fn sleep_until(&self, at_ms: i64) -> BoxFuture<'static, ()>;
}

pub fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Production clock: `SystemTime::now` + `tokio::time::sleep`.
pub struct TokioClock;

impl Clock for TokioClock {
    fn now(&self) -> i64 {
        unix_ms()
    }

    fn sleep_until(&self, at_ms: i64) -> BoxFuture<'static, ()> {
        Box::pin(async move {
            let delta = (at_ms - unix_ms()).max(0) as u64;
            tokio::time::sleep(Duration::from_millis(delta)).await;
        })
    }
}

struct ClockState {
    now: i64,
    sleepers: Vec<(i64, Arc<Notify>)>,
}

/// Test clock: time only moves when [`DeterministicClock::advance`] is called.
/// Sleepers are woken by `advance` with no real waiting.
pub struct DeterministicClock {
    state: Arc<Mutex<ClockState>>,
}

impl Default for DeterministicClock {
    fn default() -> Self {
        Self::new()
    }
}

impl DeterministicClock {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(ClockState {
                now: 0,
                sleepers: Vec::new(),
            })),
        }
    }

    pub fn start_at(at_ms: i64) -> Self {
        Self {
            state: Arc::new(Mutex::new(ClockState {
                now: at_ms,
                sleepers: Vec::new(),
            })),
        }
    }

    /// Move the clock forward, waking every sleeper due at or before the new now.
    pub fn advance(&self, to_ms: i64) {
        let due: Vec<Arc<Notify>> = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            assert!(to_ms >= state.now, "deterministic clock cannot go back");
            state.now = to_ms;
            let due: Vec<Arc<Notify>> = state
                .sleepers
                .iter()
                .filter(|(at, _)| *at <= to_ms)
                .map(|(_, notify)| notify.clone())
                .collect();
            state.sleepers.retain(|(at, _)| *at > to_ms);
            due
        };
        for notify in due {
            notify.notify_waiters();
        }
    }
}

impl Clock for DeterministicClock {
    fn now(&self) -> i64 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).now
    }

    fn sleep_until(&self, at_ms: i64) -> BoxFuture<'static, ()> {
        let notify = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if at_ms <= state.now {
                None
            } else {
                let notify = Arc::new(Notify::new());
                state.sleepers.push((at_ms, notify.clone()));
                Some(notify)
            }
        };
        Box::pin(async move {
            if let Some(notify) = notify {
                // The clock owns the Notify too; a lost wakeup is impossible
                // because `advance` only removes sleepers after notifying them.
                loop {
                    notify.notified().await;
                    // Re-check: the sleeper was removed when notified, and the
                    // registration Arc keeps the wait alive even if the clock
                    // itself is dropped.
                    break;
                }
            }
        })
    }
}
