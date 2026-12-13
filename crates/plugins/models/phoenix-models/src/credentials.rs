use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq, Eq)]
pub struct Credential {
    pub id: String,
    pub secret: String,
    pub priority: u32,
}

impl std::fmt::Debug for Credential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credential")
            .field("id", &self.id)
            .field("priority", &self.priority)
            .finish()
    }
}

/// Base cooldown after a rejected credential. The security crate owns the
/// policy value, so both credential pools cool down for the same duration.
pub const DEFAULT_COOLDOWN: Duration =
    phoenix_security::credential_pool::UNAUTHORIZED_COOLDOWN;

#[derive(Debug, Default)]
pub struct CredentialPool {
    credentials: Vec<Credential>,
    cooldowns: Mutex<HashMap<String, Instant>>,
    cooldown: Duration,
}

impl CredentialPool {
    pub fn new(credentials: Vec<Credential>) -> Self {
        let mut credentials = credentials;
        credentials.sort_by_key(|credential| credential.priority);
        Self {
            credentials,
            cooldowns: Mutex::new(HashMap::new()),
            cooldown: DEFAULT_COOLDOWN,
        }
    }

    pub fn with_cooldown(mut self, cooldown: Duration) -> Self {
        self.cooldown = cooldown;
        self
    }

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

    pub fn acquire(&self) -> Option<&Credential> {
        self.available().into_iter().next()
    }

    pub fn report_failure(&self, id: &str) {
        let mut cooldowns = self
            .cooldowns
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cooldowns.insert(id.to_string(), Instant::now() + self.cooldown);
    }

    pub fn report_success(&self, id: &str) {
        let mut cooldowns = self
            .cooldowns
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cooldowns.remove(id);
    }

    pub fn cooling_down(&self) -> usize {
        let now = Instant::now();
        let cooldowns = self
            .cooldowns
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cooldowns.values().filter(|until| **until > now).count()
    }

    pub fn len(&self) -> usize {
        self.credentials.len()
    }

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
