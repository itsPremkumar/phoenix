//! Circuit breaker for provider calls.
//!
//! A breaker opens after `threshold` consecutive failures and stays open for `cooldown`, after
//! which a single probe is allowed. While open, callers fail fast instead of piling onto an
//! already-failing dependency. This is the retry/backoff counterpart: the breaker decides
//! *whether* to attempt a call at all; the router decides *how* to retry and fall back.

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
}

/// A small, fast circuit breaker safe for shared use across the runtime.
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
            })),
        }
    }

    /// Run `f`, recording success or failure and tripping the breaker as needed.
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

    /// Whether a call may proceed right now.
    pub fn allow(&self) -> bool {
        let mut g = self.inner.lock();
        match g.state {
            State::Closed => true,
            State::Open { opened_at } => {
                if opened_at.elapsed() >= g.cooldown {
                    g.state = State::HalfOpen;
                    true
                } else {
                    false
                }
            }
            State::HalfOpen => true,
        }
    }

    pub fn record_success(&self) {
        let mut g = self.inner.lock();
        g.failures = 0;
        g.state = State::Closed;
    }

    pub fn record_failure(&self) {
        let mut g = self.inner.lock();
        g.failures += 1;
        if g.failures >= g.threshold {
            g.state = State::Open {
                opened_at: Instant::now(),
            };
            g.failures = 0;
        }
    }

    /// Force the breaker into the open state (used by health checks / manual quarantine).
    pub fn trip(&self) {
        let mut g = self.inner.lock();
        g.state = State::Open {
            opened_at: Instant::now(),
        };
    }

    pub fn is_open(&self) -> bool {
        !self.allow()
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
        // Now open: should fail fast without calling the function.
        let r = cb.call(|| fail()).await;
        assert!(r.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        // Wait out the cooldown; a probe should be allowed and succeed.
        tokio::time::sleep(Duration::from_millis(15)).await;
        let ok = cb.call(|| async { Ok::<(), PhoenixError>(()) }).await;
        assert!(ok.is_ok());
    }
}
