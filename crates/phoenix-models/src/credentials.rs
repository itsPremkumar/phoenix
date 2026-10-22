//! The credential pool.
//!
//! A provider that has one key has one point of failure. When it has several — a rotation
//! of keys, a set of accounts, a fallback across regions — the agent should use them in
//! order and step over the ones that are failing, rather than failing with the first one.
//!
//! Three rules:
//!
//! 1. **Priority is explicit.** A credential with a lower number is preferred. The pool
//!    never reorders a credential the operator placed.
//! 2. **A failure cools one credential down, not the provider.** The next request uses the
//!    next credential. A provider that is entirely down fails; a provider with one bad key
//!    keeps working.
//! 3. **A secret is never logged.** The pool reports an id, never the value.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// One credential.
#[derive(Clone, PartialEq, Eq)]
pub struct Credential {
    /// The credential's id, used in reports. Never the secret.
    pub id: String,
    /// The secret itself.
    pub secret: String,
    /// The preference order. A lower number is preferred.
    pub priority: u32,
}

impl std::fmt::Debug for Credential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The secret is never printed.
        f.debug_struct("Credential")
            .field("id", &self.id)
            .field("priority", &self.priority)
            .finish()
    }
}

/// The default cooldown a failed credential gets.
pub const DEFAULT_COOLDOWN: Duration = Duration::from_secs(60);

/// A pool of credentials for one provider.
#[derive(Debug, Default)]
pub struct CredentialPool {
    /// The credentials, in preference order.
    credentials: Vec<Credential>,
    /// When each credential may be used again.
    cooldowns: Mutex<HashMap<String, Instant>>,
    /// How long a failure cools a credential down.
    cooldown: Duration,
}

impl CredentialPool {
    /// Build a pool.
    ///
    /// The credentials are sorted by priority, so the caller's order does not matter.
    pub fn new(credentials: Vec<Credential>) -> Self {
        let mut credentials = credentials;
        credentials.sort_by_key(|credential| credential.priority);
        Self {
            credentials,
            cooldowns: Mutex::new(HashMap::new()),
            cooldown: DEFAULT_COOLDOWN,
        }
    }

    /// Build a pool with an explicit cooldown.
    pub fn with_cooldown(mut self, cooldown: Duration) -> Self {
        self.cooldown = cooldown;
        self
    }

    /// The credentials that may be used right now, in preference order.
    pub fn available(&self) -> Vec<&Credential> {
        let now = Instant::now();
        let cooldowns = self
            .cooldowns
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.credentials
            .iter()
            .filter(|credential| {
                cooldowns
                    .get(&credential.id)
                    .map(|until| *until > now)
                    .unwrap_or(false)
                    == false
            })
            .collect()
    }

    /// The credential to use now.
    pub fn acquire(&self) -> Option<&Credential> {
        self.available().into_iter().next()
    }

    /// Report that a credential failed.
    ///
    /// The credential goes into cooldown. The pool keeps working if another one is
    /// available.
    pub fn report_failure(&self, id: &str) {
        let mut cooldowns = self
            .cooldowns
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cooldowns.insert(id.to_string(), Instant::now() + self.cooldown);
    }

    /// Report that a credential worked.
    pub fn report_success(&self, id: &str) {
        let mut cooldowns = self
            .cooldowns
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cooldowns.remove(id);
    }

    /// How many credentials are cooling down.
    pub fn cooling_down(&self) -> usize {
        let now = Instant::now();
        let cooldowns = self
            .cooldowns
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cooldowns.values().filter(|until| **until > now).count()
    }

    /// The number of credentials in the pool.
    pub fn len(&self) -> usize {
        self.credentials.len()
    }

    /// Whether the pool holds no credentials.
    pub fn is_empty(&self) -> bool {
        self.credentials.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn credential(id: &str, priority: u32) -> Credential {
        Credential {
            id: id.into(),
            secret: format!("secret-{id}"),
            priority,
        }
    }

    #[test]
    fn the_credentials_are_used_in_priority_order() {
        let pool = CredentialPool::new(vec![credential("b", 2), credential("a", 1)]);
        assert_eq!(pool.acquire().unwrap().id, "a");
    }

    #[test]
    fn a_failed_credential_is_stepped_over() {
        let pool = CredentialPool::new(vec![credential("a", 1), credential("b", 2)]);
        pool.report_failure("a");
        assert_eq!(pool.acquire().unwrap().id, "b");
        assert_eq!(pool.cooling_down(), 1);
    }

    #[test]
    fn a_success_clears_the_cooldown() {
        let pool = CredentialPool::new(vec![credential("a", 1), credential("b", 2)]);
        pool.report_failure("a");
        pool.report_success("a");
        assert_eq!(pool.acquire().unwrap().id, "a");
        assert_eq!(pool.cooling_down(), 0);
    }

    #[test]
    fn a_pool_with_every_credential_cooling_down_has_nothing_to_offer() {
        let pool = CredentialPool::new(vec![credential("a", 1), credential("b", 2)]);
        pool.report_failure("a");
        pool.report_failure("b");
        assert!(pool.acquire().is_none());
        assert!(pool.available().is_empty());
    }

    #[test]
    fn a_secret_is_never_printed() {
        let credential = credential("a", 1);
        let printed = format!("{credential:?}");
        assert!(!printed.contains("secret-a"));
        assert!(printed.contains("a"));
    }

    #[test]
    fn an_empty_pool_has_nothing() {
        let pool = CredentialPool::new(Vec::new());
        assert!(pool.is_empty());
        assert!(pool.acquire().is_none());
    }

    #[test]
    fn the_pool_reports_its_size() {
        let pool = CredentialPool::new(vec![credential("a", 1), credential("b", 2)]);
        assert_eq!(pool.len(), 2);
    }
}
