use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use phoenix_core::{PhoenixError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Closed,
    Open { opened_at: Instant },
    HalfOpen,
}

struct Inner {
    state: State,
    failures: u32,
    threshold: u32,
    cooldown: Duration,
    // Half-open admits exactly one probe; other callers are rejected until it
    // resolves, so a still-broken provider is not flooded with a burst.
    probe_in_flight: bool,
}

#[derive(Clone)]
pub struct CircuitBreaker {
    inner: Arc<Mutex<Inner>>,
}

impl CircuitBreaker {
    pub fn new(threshold: u32, cooldown: Duration) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                state: State::Closed,
                failures: 0,
                threshold,
                cooldown,
                probe_in_flight: false,
            })),
        }
    }

    pub async fn call<F, Fut, T>(&self, f: F) -> Result<T>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        if !self.allow() {
            return Err(PhoenixError::Unavailable(
                "circuit breaker is open; dependency is unhealthy".into(),
            ));
        }
        let result = f().await;
        match &result {
            Ok(_) => self.record_success(),
            Err(_) => self.record_failure(),
        }
        result
    }

    pub fn allow(&self) -> bool {
        let mut g = self.inner.lock();
        match g.state {
            State::Closed => true,
            State::Open { opened_at } => {
                if opened_at.elapsed() >= g.cooldown {
                    g.state = State::HalfOpen;
                    g.probe_in_flight = true;
                    true
                } else {
                    false
                }
            }
            State::HalfOpen => {
                // Only one probe at a time.
                if g.probe_in_flight {
                    false
                } else {
                    g.probe_in_flight = true;
                    true
                }
            }
        }
    }

    pub fn record_success(&self) {
        let mut g = self.inner.lock();
        g.failures = 0;
        g.state = State::Closed;
        g.probe_in_flight = false;
    }

    pub fn record_failure(&self) {
        let mut g = self.inner.lock();
        let was_half_open = g.state == State::HalfOpen;
        g.probe_in_flight = false;
        if was_half_open {
            // A failed probe means the dependency is still down — re-open
            // immediately instead of waiting for `threshold` more failures.
            g.state = State::Open {
                opened_at: Instant::now(),
            };
            g.failures = 0;
            return;
        }
        g.failures += 1;
        if g.failures >= g.threshold {
            g.state = State::Open {
                opened_at: Instant::now(),
            };
            g.failures = 0;
        }
    }

    pub fn trip(&self) {
        let mut g = self.inner.lock();
        g.state = State::Open {
            opened_at: Instant::now(),
        };
        g.probe_in_flight = false;
    }

    pub fn is_open(&self) -> bool {
        // A pure read — calling `allow()` here would silently half-open the
        // breaker on any health check after the cooldown elapsed.
        let g = self.inner.lock();
        match g.state {
            State::Closed | State::HalfOpen => false,
            State::Open { .. } => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    #[tokio::test]
    async fn breaker_trips_after_threshold_then_recovers() {
        let cb = CircuitBreaker::new(2, Duration::from_millis(10));
        let calls = Arc::new(AtomicU32::new(0));
        let c = calls.clone();
        let fail = || {
            let c = c.clone();
            async move {
                c.fetch_add(1, Ordering::SeqCst);
                Err::<(), PhoenixError>(PhoenixError::provider("p", "boom"))
            }
        };
        let _ = cb.call(|| fail()).await;
        let _ = cb.call(|| fail()).await;
        let r = cb.call(|| fail()).await;
        assert!(r.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        tokio::time::sleep(Duration::from_millis(15)).await;
        let ok = cb.call(|| async { Ok::<(), PhoenixError>(()) }).await;
        assert!(ok.is_ok());
    }
}
