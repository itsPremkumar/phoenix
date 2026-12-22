use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::future::BoxFuture;
use tokio::sync::Notify;

pub trait Clock: Send + Sync {
    fn now(&self) -> i64;
    fn sleep_until(&self, at_ms: i64) -> BoxFuture<'static, ()>;
}

#[must_use]
pub fn unix_ms() -> i64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH);
    let millis = elapsed.map_or(0, |duration| duration.as_millis());
    i64::try_from(millis).unwrap_or(i64::MAX)
}

#[derive(Debug)]
pub struct TokioClock;

impl Clock for TokioClock {
    fn now(&self) -> i64 {
        unix_ms()
    }

    fn sleep_until(&self, at_ms: i64) -> BoxFuture<'static, ()> {
        Box::pin(async move {
            let delta = (at_ms - unix_ms()).max(0).unsigned_abs();
            tokio::time::sleep(Duration::from_millis(delta)).await;
        })
    }
}

struct ClockState {
    now: i64,
    sleepers: Vec<(i64, Arc<Notify>)>,
}

pub struct DeterministicClock {
    state: Arc<Mutex<ClockState>>,
}

impl std::fmt::Debug for DeterministicClock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeterministicClock")
            .field(
                "now",
                &self
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .now,
            )
            .finish_non_exhaustive()
    }
}

impl Default for DeterministicClock {
    fn default() -> Self {
        Self::new()
    }
}

impl DeterministicClock {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(ClockState {
                now: 0,
                sleepers: Vec::new(),
            })),
        }
    }

    #[must_use]
    pub fn start_at(at_ms: i64) -> Self {
        Self {
            state: Arc::new(Mutex::new(ClockState {
                now: at_ms,
                sleepers: Vec::new(),
            })),
        }
    }

    /// Moves the clock forward to `to_ms` and wakes every due sleeper.
    ///
    /// # Panics
    ///
    /// Panics when `to_ms` is before the current time; the clock never runs
    /// backwards.
    pub fn advance(&self, to_ms: i64) {
        let due: Vec<Arc<Notify>> = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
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
            notify.notify_one();
        }
    }
}

impl Clock for DeterministicClock {
    fn now(&self) -> i64 {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .now
    }

    fn sleep_until(&self, at_ms: i64) -> BoxFuture<'static, ()> {
        let notify = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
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
                notify.notified().await;
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Clock, DeterministicClock};
    use std::time::Duration;

    #[tokio::test]
    async fn an_advance_before_the_sleep_future_is_polled_is_not_lost() {
        let clock = DeterministicClock::new();
        let sleep = clock.sleep_until(10);

        clock.advance(10);

        tokio::time::timeout(Duration::from_secs(1), sleep)
            .await
            .expect("advance should leave a notification permit for the sleeper");
    }

    #[tokio::test]
    async fn sleeping_until_an_already_due_time_returns_immediately() {
        let clock = DeterministicClock::start_at(10);

        tokio::time::timeout(Duration::from_secs(1), clock.sleep_until(10))
            .await
            .expect("already-due sleep should not register a waiter");
    }
}
