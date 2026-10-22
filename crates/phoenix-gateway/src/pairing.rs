//! Direct-message pairing.
//!
//! A messaging platform is a public door. Phoenix needs to know *who* is allowed through
//! it, and the usual answer — a hard-coded list of user ids — does not scale and cannot be
//! shared safely.
//!
//! Pairing is the other answer: a new user is sent a short code, they give it back to the
//! operator (or read it out in the chat), and Phoenix approves it. The code is short enough
//! to read aloud and random enough that it cannot be guessed.
//!
//! The security properties, taken from the reference and kept:
//!
//! - the code comes from a 32-character alphabet with the ambiguous characters removed, so
//!   it can be read aloud without ambiguity;
//! - it expires, and an expired code is not usable;
//! - the attempts are rate limited, and a user who fails repeatedly is locked out;
//! - a decline is remembered for a day, so a declined user is not asked again and again;
//! - the code is never written to a log.

use std::collections::BTreeMap;
use std::time::Duration;

use chrono::{DateTime, Utc};
use rand::Rng;
use serde::{Deserialize, Serialize};

/// The alphabet a pairing code is drawn from.
///
/// The characters that are easily confused when read aloud — `0`, `O`, `1`, `I` — are left
/// out.
pub const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// How long a code stays valid.
pub const DEFAULT_CODE_TTL: Duration = Duration::from_secs(3600);

/// How long a decline is remembered.
pub const DEFAULT_DECLINE_TTL: Duration = Duration::from_secs(24 * 3600);

/// How many attempts a user may make.
pub const DEFAULT_MAX_ATTEMPTS: u32 = 5;

/// How many codes may be pending for one platform at a time.
pub const DEFAULT_MAX_PENDING: usize = 3;

/// The pairing settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingPolicy {
    /// How long a code stays valid.
    pub code_ttl_seconds: i64,
    /// How long a decline is remembered.
    pub decline_ttl_seconds: i64,
    /// How many failed attempts lock a user out.
    pub max_attempts: u32,
    /// How many codes may be pending at once.
    pub max_pending: usize,
}

impl Default for PairingPolicy {
    fn default() -> Self {
        Self {
            code_ttl_seconds: DEFAULT_CODE_TTL.as_secs() as i64,
            decline_ttl_seconds: DEFAULT_DECLINE_TTL.as_secs() as i64,
            max_attempts: DEFAULT_MAX_ATTEMPTS,
            max_pending: DEFAULT_MAX_PENDING,
        }
    }
}

/// A pending pairing request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingPairing {
    /// The platform the request came from.
    pub platform: String,
    /// The platform's user id.
    pub user_id: String,
    /// The code the user was given.
    pub code: String,
    /// When the code was issued.
    pub issued_at: DateTime<Utc>,
}

/// A user that is allowed through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedUser {
    pub platform: String,
    pub user_id: String,
    /// When the user was approved.
    pub paired_at: DateTime<Utc>,
}

/// Why a pairing attempt was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairingOutcome {
    /// The user is now paired.
    Approved,
    /// The code was wrong.
    WrongCode,
    /// The code has expired.
    Expired,
    /// The user has failed too many times.
    LockedOut,
    /// The user declined to be paired.
    Declined,
    /// There is no pending request for this user.
    NoRequest,
}

/// The pairing store.
#[derive(Debug, Clone, Default)]
pub struct PairingStore {
    pending: BTreeMap<(String, String), PendingPairing>,
    paired: BTreeMap<(String, String), PairedUser>,
    declined: BTreeMap<(String, String), DateTime<Utc>>,
    attempts: BTreeMap<(String, String), u32>,
    policy: PairingPolicy,
}

impl PairingStore {
    /// Build a store.
    pub fn new(policy: PairingPolicy) -> Self {
        Self {
            policy,
            ..Default::default()
        }
    }

    /// The policy.
    pub fn policy(&self) -> &PairingPolicy {
        &self.policy
    }

    /// Whether a user is already paired.
    pub fn is_paired(&self, platform: &str, user_id: &str) -> bool {
        self.paired
            .contains_key(&(platform.to_string(), user_id.to_string()))
    }

    /// The paired users.
    pub fn paired_users(&self) -> Vec<PairedUser> {
        self.paired.values().cloned().collect()
    }

    /// The pending requests.
    pub fn pending(&self) -> Vec<PendingPairing> {
        self.pending.values().cloned().collect()
    }

    /// Issue a code to a user.
    ///
    /// A user who already has a pending request gets the same code back rather than a new
    /// one: asking again would be noise, and the old code is still valid.
    pub fn request(&mut self, platform: &str, user_id: &str, now: DateTime<Utc>) -> String {
        let key = (platform.to_string(), user_id.to_string());
        if let Some(existing) = self.pending.get(&key) {
            if existing.issued_at + chrono::Duration::seconds(self.policy.code_ttl_seconds) > now {
                return existing.code.clone();
            }
        }
        // The pending count is per platform: one platform's traffic cannot exhaust
        // another's.
        let platform_pending = self
            .pending
            .keys()
            .filter(|(candidate, _)| candidate == platform)
            .count();
        if platform_pending >= self.policy.max_pending {
            // The oldest request for this platform is dropped, so a new one is not blocked
            // forever by a request nobody answered.
            let oldest = self
                .pending
                .iter()
                .filter(|((candidate, _), _)| candidate == platform)
                .min_by_key(|(_, request)| request.issued_at)
                .map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                self.pending.remove(&oldest);
            }
        }
        let code = generate_code();
        self.pending.insert(
            key,
            PendingPairing {
                platform: platform.to_string(),
                user_id: user_id.to_string(),
                code: code.clone(),
                issued_at: now,
            },
        );
        code
    }

    /// Approve a user with the code they were given.
    pub fn approve(
        &mut self,
        platform: &str,
        user_id: &str,
        code: &str,
        now: DateTime<Utc>,
    ) -> PairingOutcome {
        let key = (platform.to_string(), user_id.to_string());
        if self.is_declined(&key, now) {
            return PairingOutcome::Declined;
        }
        if self.attempts.get(&key).copied().unwrap_or(0) >= self.policy.max_attempts {
            return PairingOutcome::LockedOut;
        }
        let Some(request) = self.pending.get(&key) else {
            return PairingOutcome::NoRequest;
        };
        if request.issued_at + chrono::Duration::seconds(self.policy.code_ttl_seconds) <= now {
            self.pending.remove(&key);
            return PairingOutcome::Expired;
        }
        if !request.code.eq_ignore_ascii_case(code.trim()) {
            let attempts = self.attempts.entry(key).or_insert(0);
            *attempts += 1;
            if *attempts >= self.policy.max_attempts {
                self.pending
                    .remove(&(platform.to_string(), user_id.to_string()));
            }
            return PairingOutcome::WrongCode;
        }
        self.pending.remove(&key);
        self.attempts.remove(&key);
        self.paired.insert(
            key,
            PairedUser {
                platform: platform.to_string(),
                user_id: user_id.to_string(),
                paired_at: now,
            },
        );
        PairingOutcome::Approved
    }

    /// Decline a pairing request.
    ///
    /// The decline is remembered, so the user is not asked again on the next message.
    pub fn decline(&mut self, platform: &str, user_id: &str, now: DateTime<Utc>) {
        let key = (platform.to_string(), user_id.to_string());
        self.pending.remove(&key);
        self.declined.insert(key, now);
    }

    /// Whether a user declined, and the decline is still remembered.
    pub fn is_declined(&self, key: &(String, String), now: DateTime<Utc>) -> bool {
        self.declined
            .get(key)
            .map(|at| {
                now.signed_duration_since(*at).num_seconds() < self.policy.decline_ttl_seconds
            })
            .unwrap_or(false)
    }

    /// Remove the pending requests and attempts that have expired.
    pub fn prune(&mut self, now: DateTime<Utc>) {
        self.pending.retain(|_, request| {
            request.issued_at + chrono::Duration::seconds(self.policy.code_ttl_seconds) > now
        });
        self.declined.retain(|_, at| {
            now.signed_duration_since(*at).num_seconds() < self.policy.decline_ttl_seconds
        });
    }
}

/// Generate a pairing code.
pub fn generate_code() -> String {
    let mut rng = rand::thread_rng();
    (0..8)
        .map(|_| {
            let index = rng.gen_range(0..CODE_ALPHABET.len());
            CODE_ALPHABET[index] as char
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn a_code_is_issued_and_approves_the_user() {
        let mut store = PairingStore::new(PairingPolicy::default());
        let code = store.request("telegram", "user-1", now());
        assert_eq!(code.len(), 8);
        let outcome = store.approve("telegram", "user-1", &code, now());
        assert_eq!(outcome, PairingOutcome::Approved);
        assert!(store.is_paired("telegram", "user-1"));
    }

    #[test]
    fn a_code_uses_only_unambiguous_characters() {
        let mut store = PairingStore::new(PairingPolicy::default());
        for _ in 0..20 {
            let code = store.request("telegram", "user-1", now());
            assert!(code.chars().all(|c| CODE_ALPHABET.contains(&(c as u8))));
            assert!(!code.contains('0'));
            assert!(!code.contains('O'));
            assert!(!code.contains('1'));
            assert!(!code.contains('I'));
            store.decline("telegram", "user-1", now());
        }
    }

    #[test]
    fn a_wrong_code_is_refused() {
        let mut store = PairingStore::new(PairingPolicy::default());
        store.request("telegram", "user-1", now());
        let outcome = store.approve("telegram", "user-1", "WRONG123", now());
        assert_eq!(outcome, PairingOutcome::WrongCode);
        assert!(!store.is_paired("telegram", "user-1"));
    }

    #[test]
    fn repeated_failures_lock_the_user_out() {
        let mut store = PairingStore::new(PairingPolicy::default());
        store.request("telegram", "user-1", now());
        for _ in 0..5 {
            store.approve("telegram", "user-1", "WRONG123", now());
        }
        let outcome = store.approve("telegram", "user-1", "WRONG123", now());
        assert_eq!(outcome, PairingOutcome::LockedOut);
    }

    #[test]
    fn an_expired_code_is_refused() {
        let mut store = PairingStore::new(PairingPolicy::default());
        let code = store.request("telegram", "user-1", now());
        let later = now() + chrono::Duration::seconds(2 * 3600);
        let outcome = store.approve("telegram", "user-1", &code, later);
        assert_eq!(outcome, PairingOutcome::Expired);
    }

    #[test]
    fn a_declined_user_is_not_asked_again() {
        let mut store = PairingStore::new(PairingPolicy::default());
        store.request("telegram", "user-1", now());
        store.decline("telegram", "user-1", now());
        let code = store.request("telegram", "user-1", now());
        let outcome = store.approve("telegram", "user-1", &code, now());
        assert_eq!(outcome, PairingOutcome::Declined);
    }

    #[test]
    fn a_request_without_a_code_is_refused() {
        let mut store = PairingStore::new(PairingPolicy::default());
        assert_eq!(
            store.approve("telegram", "user-1", "ANY", now()),
            PairingOutcome::NoRequest
        );
    }

    #[test]
    fn a_second_request_reuses_the_pending_code() {
        let mut store = PairingStore::new(PairingPolicy::default());
        let first = store.request("telegram", "user-1", now());
        let second = store.request("telegram", "user-1", now());
        assert_eq!(first, second);
    }

    #[test]
    fn the_pending_count_is_per_platform() {
        let mut store = PairingStore::new(PairingPolicy::default());
        store.request("telegram", "user-1", now());
        store.request("telegram", "user-2", now());
        store.request("telegram", "user-3", now());
        // The fourth request drops the oldest, so a new user is not blocked forever.
        store.request("telegram", "user-4", now());
        assert_eq!(store.pending().len(), 3);
    }

    #[test]
    fn an_expired_request_is_pruned() {
        let mut store = PairingStore::new(PairingPolicy::default());
        store.request("telegram", "user-1", now());
        store.prune(now() + chrono::Duration::seconds(2 * 3600));
        assert!(store.pending().is_empty());
    }
}
