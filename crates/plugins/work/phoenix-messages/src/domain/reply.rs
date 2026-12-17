//! Durable admission of bot replies.
//!
//! A bot reply is admitted once per `(group, source message, bot target)`.
//! The admission is recorded in the owner's key/value ledger before the reply
//! message is written, so a replayed admission (retry, duplicate mention,
//! crash recovery) cannot insert a second reply.
//!
//! The native room acknowledgement in
//! `phoenix-api-collaboration/src/collaboration/groups.rs` keeps its own
//! ledger namespace: an acknowledgement is not a reply and must not consume
//! the reply admission of the real bot for the same triple. The two crates
//! cannot share code (a host route crate and a plugin crate must not depend
//! on each other), so the reply key format is pinned by tests on both sides.

use std::collections::HashSet;
use std::future::Future;
use std::sync::{Mutex, OnceLock};

use phoenix_core::Result;
use serde::{Deserialize, Serialize};

/// Prefix of the reply-admission ledger. Only real bot replies use it.
pub const REPLY_ADMISSION_KEY_PREFIX: &str = "plugin.bot_reply.admission.v1:";

/// One bot reply admission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotReplyAdmission {
    pub group_id: String,
    pub message_id: String,
    pub bot_target: String,
}

impl BotReplyAdmission {
    pub fn new(
        group_id: impl Into<String>,
        message_id: impl Into<String>,
        bot_target: impl Into<String>,
    ) -> Self {
        Self {
            group_id: group_id.into(),
            message_id: message_id.into(),
            bot_target: bot_target.into(),
        }
    }

    /// Ledger key persisted before the reply message.
    ///
    /// Keep this format in sync with `bot_reply_admission_key` in
    /// `phoenix-api-collaboration/src/collaboration/groups.rs`.
    pub fn ledger_key(&self) -> String {
        format!(
            "{REPLY_ADMISSION_KEY_PREFIX}{}:{}:{}",
            self.group_id, self.message_id, self.bot_target
        )
    }

    /// Deterministic reply message id: a replay upserts the same row.
    ///
    /// Keep this algorithm in sync with `admission_message_id` in
    /// `phoenix-api-collaboration/src/collaboration/groups.rs`.
    pub fn reply_id(&self) -> String {
        let id = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, self.ledger_key().as_bytes());
        format!("reply_{}", id.simple())
    }
}

/// The durable key/value operations admission needs. Implemented for the
/// SurrealDB-backed owner store; an in-memory implementation backs the unit
/// tests of the exactly-once protocol.
#[async_trait::async_trait]
pub trait ReplyAdmissionLedger: Send + Sync {
    async fn admission_get(&self, key: &str) -> Result<Option<String>>;
    async fn admission_set(&self, key: &str, value: &str) -> Result<()>;
    async fn admission_delete(&self, key: &str) -> Result<()>;
}

/// In-process claims for reply admissions.
///
/// The durable ledger is read and then written, so two concurrent admissions
/// could both pass the read. This exclusive set closes that race inside the
/// server process; the durable ledger plus the deterministic reply id then
/// keep replays idempotent across restarts.
fn admission_claims() -> &'static Mutex<HashSet<String>> {
    static CLAIMS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    CLAIMS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn claim_admission(key: &str) -> bool {
    let mut claims = admission_claims()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    claims.insert(key.to_owned())
}

fn release_admission(key: &str) {
    let mut claims = admission_claims()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    claims.remove(key);
}

/// Admit one reply for `admission` and persist it at most once.
///
/// `persist` receives the deterministic reply id. The admission key is written
/// before the reply: a crash in between loses one reply but can never produce
/// a duplicate, and the deterministic id makes even a lost claim race upsert
/// the same row. A failed persist releases the key so the turn can be retried;
/// a replayed admission returns `Ok(None)` without calling `persist`.
pub async fn admit_reply_once<L, T, F, Fut>(
    ledger: &L,
    admission: &BotReplyAdmission,
    persist: F,
) -> Result<Option<T>>
where
    L: ReplyAdmissionLedger + ?Sized,
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<T>>,
{
    let key = admission.ledger_key();
    if !claim_admission(&key) {
        return Ok(None);
    }
    let outcome = admit_claimed_reply(ledger, admission, &key, persist).await;
    release_admission(&key);
    outcome
}

async fn admit_claimed_reply<L, T, F, Fut>(
    ledger: &L,
    admission: &BotReplyAdmission,
    key: &str,
    persist: F,
) -> Result<Option<T>>
where
    L: ReplyAdmissionLedger + ?Sized,
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<T>>,
{
    if ledger.admission_get(key).await?.is_some() {
        return Ok(None);
    }
    let reply_id = admission.reply_id();
    ledger.admission_set(key, &reply_id).await?;
    match persist(reply_id.clone()).await {
        Ok(value) => Ok(Some(value)),
        Err(error) => {
            // Only the claim holder writes this key; delete it only while it
            // still holds this reply's id.
            if ledger.admission_get(key).await?.as_deref() == Some(reply_id.as_str()) {
                ledger.admission_delete(key).await?;
            }
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::BotReplyAdmission;

    #[test]
    fn reply_ids_are_stable_and_distinct_per_admission() {
        let admission = BotReplyAdmission::new("grp_a", "gmsg_1", "architect");
        assert_eq!(admission.reply_id(), admission.clone().reply_id());
        assert_ne!(
            admission.reply_id(),
            BotReplyAdmission::new("grp_a", "gmsg_1", "coder").reply_id()
        );
        assert_ne!(
            admission.reply_id(),
            BotReplyAdmission::new("grp_a", "gmsg_2", "architect").reply_id()
        );
        assert_ne!(
            admission.reply_id(),
            BotReplyAdmission::new("grp_b", "gmsg_1", "architect").reply_id()
        );
    }

    #[test]
    fn ledger_keys_include_the_full_admission_triple() {
        let admission = BotReplyAdmission::new("grp_a", "gmsg_1", "architect");
        assert_eq!(
            admission.ledger_key(),
            "plugin.bot_reply.admission.v1:grp_a:gmsg_1:architect"
        );
    }

    /// Pinned so the native room path (a different crate) cannot drift from
    /// this algorithm without failing its own copy of this assertion.
    #[test]
    fn reply_ids_match_the_shared_cross_crate_convention() {
        assert_eq!(
            BotReplyAdmission::new("grp_a", "gmsg_1", "architect").reply_id(),
            "reply_b2b2d7313e0853d3a64f632a25f44dc5"
        );
    }

    use super::{admit_reply_once, ReplyAdmissionLedger};
    use phoenix_core::{PhoenixError, Result};
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct MemoryLedger {
        entries: Mutex<HashMap<String, String>>,
    }

    #[async_trait::async_trait]
    impl ReplyAdmissionLedger for MemoryLedger {
        async fn admission_get(&self, key: &str) -> Result<Option<String>> {
            Ok(self
                .entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(key)
                .cloned())
        }

        async fn admission_set(&self, key: &str, value: &str) -> Result<()> {
            self.entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(key.to_owned(), value.to_owned());
            Ok(())
        }

        async fn admission_delete(&self, key: &str) -> Result<()> {
            self.entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(key);
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_replayed_admission_persists_exactly_once() {
        let ledger = MemoryLedger::default();
        let admission = BotReplyAdmission::new("grp_replay", "gmsg_1", "architect");
        let writes = Arc::new(AtomicUsize::new(0));

        let first_writes = writes.clone();
        let first = admit_reply_once(&ledger, &admission, move |reply_id| async move {
            first_writes.fetch_add(1, Ordering::SeqCst);
            Ok(reply_id)
        })
        .await
        .expect("first admission");
        assert_eq!(first, Some(admission.reply_id()));

        let replay_writes = writes.clone();
        let replay = admit_reply_once(&ledger, &admission, move |reply_id| async move {
            replay_writes.fetch_add(1, Ordering::SeqCst);
            Ok(reply_id)
        })
        .await
        .expect("replayed admission");
        assert_eq!(replay, None);
        assert_eq!(
            writes.load(Ordering::SeqCst),
            1,
            "a replay must not persist"
        );
    }

    #[tokio::test]
    async fn concurrent_admissions_persist_exactly_once() {
        let ledger = MemoryLedger::default();
        let admission = BotReplyAdmission::new("grp_concurrent", "gmsg_1", "architect");
        let writes = Arc::new(AtomicUsize::new(0));

        let first_writes = writes.clone();
        let first = admit_reply_once(&ledger, &admission, move |reply_id| async move {
            first_writes.fetch_add(1, Ordering::SeqCst);
            Ok(reply_id)
        });
        let second_writes = writes.clone();
        let second = admit_reply_once(&ledger, &admission, move |reply_id| async move {
            second_writes.fetch_add(1, Ordering::SeqCst);
            Ok(reply_id)
        });
        let (first, second) = tokio::join!(first, second);
        let admitted = [first.expect("first"), second.expect("second")]
            .into_iter()
            .filter(Option::is_some)
            .count();
        assert_eq!(admitted, 1, "only one concurrent admission may win");
        assert_eq!(writes.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_failed_persist_releases_the_admission_for_retry() {
        let ledger = MemoryLedger::default();
        let admission = BotReplyAdmission::new("grp_retry", "gmsg_1", "architect");

        let failed: Result<Option<()>> = admit_reply_once(&ledger, &admission, |_reply_id| async {
            Err(PhoenixError::Unavailable("the provider is down".into()))
        })
        .await;
        assert!(
            failed.is_err(),
            "the failure must be reported, not swallowed"
        );

        let retried = admit_reply_once(&ledger, &admission, |reply_id| async move { Ok(reply_id) })
            .await
            .expect("retry after failure");
        assert_eq!(retried, Some(admission.reply_id()));
    }

    #[tokio::test]
    async fn a_claimed_but_unwritten_admission_is_never_replayed() {
        let ledger = MemoryLedger::default();
        let admission = BotReplyAdmission::new("grp_crash", "gmsg_1", "architect");
        ledger
            .admission_set(&admission.ledger_key(), &admission.reply_id())
            .await
            .expect("simulate the crash window after the key was written");

        let writes = Arc::new(AtomicUsize::new(0));
        let replay_writes = writes.clone();
        let replay = admit_reply_once(&ledger, &admission, move |reply_id| async move {
            replay_writes.fetch_add(1, Ordering::SeqCst);
            Ok(reply_id)
        })
        .await
        .expect("replay");
        assert_eq!(replay, None, "the durable key must refuse the replay");
        assert_eq!(writes.load(Ordering::SeqCst), 0);
    }
}
