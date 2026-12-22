//! Credential pools: deterministic key selection with failover and cooldown.
//!
//! A pool holds loggable [`SecretRef`] handles, never values. `next` picks a
//! key, `report_failure` puts a key into an exponential-backoff cooldown for
//! authentication and rate-limit failures, and `report_success` clears it.
//! Time comes from an injected [`Clock`], so the logic is pure and testable.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::secret_source::{system_clock, Clock, SecretRef};

/// Base cooldown for a rejected credential (HTTP 401).
pub const UNAUTHORIZED_COOLDOWN: Duration = Duration::from_secs(60);

/// Base cooldown for a throttled credential (HTTP 429).
pub const RATE_LIMITED_COOLDOWN: Duration = Duration::from_secs(5);

/// Hard ceiling for any cooldown, whatever the failure count.
pub const MAX_COOLDOWN: Duration = Duration::from_secs(15 * 60);

/// How a pool picks the next key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PoolStrategy {
    /// Cycle through the healthy keys in declaration order.
    #[default]
    RoundRobin,
    /// Always prefer the first healthy key; move on only when it cools down.
    Failover,
}

/// Why a key failed. Only authentication and rate-limit failures cool a key
/// down; the others are surfaced to the caller but do not remove the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Unauthorized,
    RateLimited,
    ServerError,
    Timeout,
    Other,
}

impl FailureKind {
    fn cooldown_base(self) -> Option<Duration> {
        match self {
            Self::Unauthorized => Some(UNAUTHORIZED_COOLDOWN),
            Self::RateLimited => Some(RATE_LIMITED_COOLDOWN),
            Self::ServerError | Self::Timeout | Self::Other => None,
        }
    }
}

#[derive(Debug)]
struct Cooldown {
    until: Instant,
    failures: u32,
}

#[derive(Debug, Default)]
struct PoolState {
    cursor: usize,
    cooldowns: HashMap<SecretRef, Cooldown>,
}

/// A pool of interchangeable credentials for one provider.
pub struct CredentialPool {
    provider: String,
    keys: Vec<SecretRef>,
    strategy: PoolStrategy,
    clock: Clock,
    state: Mutex<PoolState>,
}

impl std::fmt::Debug for CredentialPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialPool")
            .field("provider", &self.provider)
            .field("keys", &self.keys)
            .field("strategy", &self.strategy)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl CredentialPool {
    pub fn new(provider: impl Into<String>, keys: Vec<SecretRef>) -> Self {
        Self {
            provider: provider.into(),
            keys,
            strategy: PoolStrategy::default(),
            clock: system_clock(),
            state: Mutex::new(PoolState::default()),
        }
    }

    #[must_use]
    pub fn with_strategy(mut self, strategy: PoolStrategy) -> Self {
        self.strategy = strategy;
        self
    }

    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn keys(&self) -> &[SecretRef] {
        &self.keys
    }

    pub fn strategy(&self) -> PoolStrategy {
        self.strategy
    }

    /// The next healthy key, or `None` when every key is cooling down (or the
    /// pool is empty).
    pub fn next(&self) -> Option<&SecretRef> {
        let now = (self.clock)();
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let index = self.select(&mut state, now)?;
        drop(state);
        self.keys.get(index)
    }

    /// Record a failure. Authentication and rate-limit failures cool the key
    /// down with exponential backoff; unknown keys are ignored.
    pub fn report_failure(&self, key: &SecretRef, kind: FailureKind) {
        let Some(base) = kind.cooldown_base() else {
            return;
        };
        if !self.keys.iter().any(|candidate| candidate == key) {
            return;
        }
        let now = (self.clock)();
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let cooldown = state.cooldowns.entry(key.clone()).or_insert(Cooldown {
            until: now,
            failures: 0,
        });
        cooldown.failures = cooldown.failures.saturating_add(1);
        let exponent = cooldown.failures.saturating_sub(1).min(16);
        let backoff = base.saturating_mul(1u32 << exponent).min(MAX_COOLDOWN);
        cooldown.until = now + backoff;
    }

    /// Clear a key's cooldown after a successful call.
    pub fn report_success(&self, key: &SecretRef) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .cooldowns
            .remove(key);
    }

    /// How long `key` is still cooling down, if at all.
    pub fn cooldown_remaining(&self, key: &SecretRef) -> Option<Duration> {
        let now = (self.clock)();
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.cooldowns.get(key).and_then(|cooldown| {
            (cooldown.until > now).then(|| cooldown.until.saturating_duration_since(now))
        })
    }

    /// Number of keys that are not cooling down right now.
    pub fn available(&self) -> usize {
        let now = (self.clock)();
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        self.keys
            .iter()
            .filter(|key| state.is_available(key, now))
            .count()
    }

    fn select(&self, state: &mut PoolState, now: Instant) -> Option<usize> {
        let len = self.keys.len();
        if len == 0 {
            return None;
        }
        match self.strategy {
            PoolStrategy::RoundRobin => {
                for step in 0..len {
                    let index = (state.cursor + step) % len;
                    let Some(key) = self.keys.get(index) else {
                        continue;
                    };
                    if state.is_available(key, now) {
                        state.cursor = (index + 1) % len;
                        return Some(index);
                    }
                }
                None
            }
            PoolStrategy::Failover => (0..len).find(|&index| {
                self.keys
                    .get(index)
                    .is_some_and(|key| state.is_available(key, now))
            }),
        }
    }
}

impl PoolState {
    fn is_available(&self, key: &SecretRef, now: Instant) -> bool {
        self.cooldowns
            .get(key)
            .is_none_or(|cooldown| cooldown.until <= now)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    use super::*;

    struct FakeClock {
        base: Instant,
        offset_ms: AtomicU64,
    }

    impl FakeClock {
        fn new() -> Self {
            Self {
                base: Instant::now(),
                offset_ms: AtomicU64::new(0),
            }
        }

        fn advance(&self, duration: Duration) {
            self.offset_ms.fetch_add(
                u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
                Ordering::SeqCst,
            );
        }

        fn now(&self) -> Instant {
            self.base + Duration::from_millis(self.offset_ms.load(Ordering::SeqCst))
        }
    }

    fn pool_with_clock(keys: Vec<SecretRef>) -> (CredentialPool, Arc<FakeClock>) {
        let clock = Arc::new(FakeClock::new());
        let handle: Clock = {
            let clock = Arc::clone(&clock);
            Arc::new(move || clock.now())
        };
        (
            CredentialPool::new("test-provider", keys).with_clock(handle),
            clock,
        )
    }

    fn keys() -> Vec<SecretRef> {
        vec![
            SecretRef::env("KEY_A"),
            SecretRef::env("KEY_B"),
            SecretRef::env("KEY_C"),
        ]
    }

    #[test]
    fn empty_pool_has_no_key() {
        let pool = CredentialPool::new("empty", Vec::new());
        assert!(pool.next().is_none());
    }

    #[test]
    fn round_robin_cycles_in_declaration_order() {
        let (pool, _clock) = pool_with_clock(keys());
        let selected: Vec<String> = (0..4).map(|_| pool.next().unwrap().name.clone()).collect();
        assert_eq!(selected, ["KEY_A", "KEY_B", "KEY_C", "KEY_A"]);
    }

    #[test]
    fn failover_prefers_the_first_healthy_key() {
        let (pool, _clock) = pool_with_clock(keys());
        let pool = pool.with_strategy(PoolStrategy::Failover);
        assert_eq!(pool.next().unwrap().name, "KEY_A");
        assert_eq!(pool.next().unwrap().name, "KEY_A");
        pool.report_failure(&SecretRef::env("KEY_A"), FailureKind::Unauthorized);
        assert_eq!(pool.next().unwrap().name, "KEY_B");
    }

    #[test]
    fn round_robin_skips_a_cooling_key() {
        let (pool, clock) = pool_with_clock(keys());
        assert_eq!(pool.next().unwrap().name, "KEY_A");
        pool.report_failure(&SecretRef::env("KEY_B"), FailureKind::Unauthorized);
        assert_eq!(pool.next().unwrap().name, "KEY_C");
        assert_eq!(pool.next().unwrap().name, "KEY_A");
        clock.advance(UNAUTHORIZED_COOLDOWN);
        assert_eq!(pool.next().unwrap().name, "KEY_B");
    }

    #[test]
    fn unauthorized_backoff_doubles_and_caps() {
        let (pool, clock) = pool_with_clock(vec![SecretRef::env("ONLY")]);
        let key = SecretRef::env("ONLY");

        pool.report_failure(&key, FailureKind::Unauthorized);
        assert_eq!(pool.cooldown_remaining(&key), Some(UNAUTHORIZED_COOLDOWN));
        assert!(pool.next().is_none());

        clock.advance(UNAUTHORIZED_COOLDOWN);
        assert!(pool.next().is_some());
        pool.report_failure(&key, FailureKind::Unauthorized);
        assert_eq!(
            pool.cooldown_remaining(&key),
            Some(UNAUTHORIZED_COOLDOWN * 2)
        );

        for _ in 0..8 {
            clock.advance(MAX_COOLDOWN);
            pool.report_failure(&key, FailureKind::Unauthorized);
        }
        assert_eq!(pool.cooldown_remaining(&key), Some(MAX_COOLDOWN));
    }

    #[test]
    fn rate_limited_uses_its_own_shorter_base() {
        let (pool, _clock) = pool_with_clock(vec![SecretRef::env("ONLY")]);
        let key = SecretRef::env("ONLY");
        pool.report_failure(&key, FailureKind::RateLimited);
        assert_eq!(pool.cooldown_remaining(&key), Some(RATE_LIMITED_COOLDOWN));
    }

    #[test]
    fn transient_failures_do_not_cool_a_key_down() {
        let (pool, _clock) = pool_with_clock(vec![SecretRef::env("ONLY")]);
        let key = SecretRef::env("ONLY");
        pool.report_failure(&key, FailureKind::ServerError);
        pool.report_failure(&key, FailureKind::Timeout);
        pool.report_failure(&key, FailureKind::Other);
        assert_eq!(pool.cooldown_remaining(&key), None);
        assert!(pool.next().is_some());
    }

    #[test]
    fn success_resets_the_backoff() {
        let (pool, clock) = pool_with_clock(vec![SecretRef::env("ONLY")]);
        let key = SecretRef::env("ONLY");
        pool.report_failure(&key, FailureKind::Unauthorized);
        clock.advance(UNAUTHORIZED_COOLDOWN);
        pool.report_failure(&key, FailureKind::Unauthorized);
        assert_eq!(
            pool.cooldown_remaining(&key),
            Some(UNAUTHORIZED_COOLDOWN * 2)
        );

        pool.report_success(&key);
        assert_eq!(pool.cooldown_remaining(&key), None);
        pool.report_failure(&key, FailureKind::Unauthorized);
        assert_eq!(pool.cooldown_remaining(&key), Some(UNAUTHORIZED_COOLDOWN));
    }

    #[test]
    fn all_keys_cooling_returns_none_until_one_expires() {
        let (pool, clock) =
            pool_with_clock(vec![SecretRef::env("ONLY_A"), SecretRef::env("ONLY_B")]);
        pool.report_failure(&SecretRef::env("ONLY_A"), FailureKind::RateLimited);
        pool.report_failure(&SecretRef::env("ONLY_B"), FailureKind::RateLimited);
        assert!(pool.next().is_none());
        assert_eq!(pool.available(), 0);
        clock.advance(RATE_LIMITED_COOLDOWN);
        assert!(pool.next().is_some());
        assert_eq!(pool.available(), 2);
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let (pool, _clock) = pool_with_clock(vec![SecretRef::env("ONLY")]);
        pool.report_failure(&SecretRef::env("NOT_IN_POOL"), FailureKind::Unauthorized);
        assert_eq!(
            pool.cooldown_remaining(&SecretRef::env("NOT_IN_POOL")),
            None
        );
        assert!(pool.next().is_some());
    }

    #[test]
    fn shared_pool_round_robins_deterministically_across_threads() {
        let pool = Arc::new(CredentialPool::new("threaded", keys()));
        let mut handles = Vec::new();
        for _ in 0..3 {
            let pool = Arc::clone(&pool);
            handles.push(std::thread::spawn(move || {
                (0..30)
                    .map(|_| pool.next().expect("a healthy key").name.clone())
                    .collect::<Vec<_>>()
            }));
        }
        let mut counts: HashMap<String, usize> = HashMap::new();
        for handle in handles {
            for name in handle.join().unwrap() {
                *counts.entry(name).or_default() += 1;
            }
        }
        assert_eq!(counts.get("KEY_A"), Some(&30));
        assert_eq!(counts.get("KEY_B"), Some(&30));
        assert_eq!(counts.get("KEY_C"), Some(&30));
    }
}
