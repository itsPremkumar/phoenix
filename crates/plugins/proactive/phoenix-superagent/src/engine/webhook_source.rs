//! Signed, replay-protected generic webhook source. The host supplies an
//! inbox and resolves the named signing secret from its secret store at use
//! time; no key bytes are stored in config, cursors, triggers, or logs.
//!
//! Signature format: `sha256=<64 hex chars>`, over the exact bytes
//! `timestamp_ms.delivery_id.body`. Signing the timestamp AND delivery id
//! prevents an attacker relabelling a captured body to defeat replay checks.
//! Cursor: `{version, inbox_cursor?, seen:[{id, timestamp_ms}]}`. Seen ids are
//! retained for the whole timestamp window, not evicted to admit a replay.
//! Overflow and malformed batches fail closed without advancing the cursor.

use std::collections::HashSet;
use std::sync::Arc;

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;

use crate::gate::Addressing;
use crate::ids;
use crate::sources::{
    EnvVar, PollCtx, PollResult, ScopeRule, SourceCfg, SourcePolicyPart, ThreadKey, Trigger, Trust,
    WorkSource,
};

const MAX_BATCH: usize = 100;
const MAX_BODY_BYTES: usize = 65_536;
const MAX_SEEN: usize = 1_024;
const MAX_TEXT_CHARS: usize = 4_000;
const MAX_WINDOW_MS: u64 = 900_000;

/// This envelope has no Deserialize implementation: authentication headers
/// are supplied by the host's inbox adapter, never reconstructed from body
/// fields supplied by a caller.
#[derive(Clone)]
pub struct WebhookDelivery {
    pub id: String,
    pub timestamp_ms: i64,
    pub signature: String,
    pub body: Vec<u8>,
}

#[derive(Default)]
pub struct WebhookBatch {
    pub deliveries: Vec<WebhookDelivery>,
    pub next_cursor: Option<String>,
}

#[async_trait::async_trait]
pub trait WebhookInbox: Send + Sync {
    /// Reading must be retryable: do not remove messages before the caller
    /// persists the returned cursor. Inbox I/O remains a host capability.
    async fn read(&self, after: Option<&str>, limit: usize) -> Result<WebhookBatch, String>;
    /// Resolve an OS-secret-store reference at use time. Error strings are
    /// deliberately not propagated (they can contain sensitive provider data).
    async fn signing_key(&self, secret_ref: &str) -> Result<Vec<u8>, String>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebhookSourceCfg {
    #[serde(default)]
    pub secret_ref: String,
    /// Identity attested by this inbox's signing key. A JSON body cannot
    /// relabel itself as an allowed human sender.
    #[serde(default = "default_actor")]
    pub actor_identity: String,
    #[serde(default = "default_window")]
    pub timestamp_window_ms: u64,
    #[serde(default = "default_batch")]
    pub batch_limit: usize,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

fn default_window() -> u64 {
    300_000
}
fn default_actor() -> String {
    "webhook".into()
}
fn default_batch() -> usize {
    MAX_BATCH
}
fn default_enabled() -> bool {
    true
}

impl Default for WebhookSourceCfg {
    fn default() -> Self {
        Self {
            secret_ref: String::new(),
            actor_identity: default_actor(),
            timestamp_window_ms: default_window(),
            batch_limit: default_batch(),
            enabled: true,
        }
    }
}

/// Body contract for a generic signed event. Fields default for old senders,
/// but validation refuses missing thread/text before anything reaches intake.
/// A payload cannot assert human identity or capabilities: all deliveries
/// remain machine-trusted, even a body saying `is_bot: false`.
#[derive(Debug, Default, Deserialize)]
struct WebhookEvent {
    #[serde(default)]
    thread_id: String,
    #[serde(default, alias = "prompt")]
    text: String,
    #[serde(default)]
    actor: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    metadata: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SeenDelivery {
    #[serde(default)]
    id: String,
    #[serde(default)]
    timestamp_ms: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct WebhookCursor {
    #[serde(default)]
    version: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inbox_cursor: Option<String>,
    #[serde(default)]
    seen: Vec<SeenDelivery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_poll_ms: Option<i64>,
}

/// Exact signed bytes for the generic delivery contract (also used by inbox
/// adapters). A delivery id must not contain `.` or control characters so the
/// separator encoding is unambiguous.
pub fn signed_bytes(delivery: &WebhookDelivery) -> Vec<u8> {
    let mut bytes = format!("{}.{}.", delivery.timestamp_ms, delivery.id).into_bytes();
    bytes.extend_from_slice(&delivery.body);
    bytes
}

/// RFC 2104 HMAC-SHA256; `verify_slice` performs the digest comparison in
/// constant time. Uses the existing workspace `hmac` + `sha2` dependencies.
pub fn verify_hmac_sha256(key: &[u8], message: &[u8], signature: &str) -> bool {
    if key.is_empty() {
        return false;
    }
    let Some(hex) = signature.strip_prefix("sha256=") else {
        return false;
    };
    if hex.len() != 64 {
        return false;
    }
    let mut digest = [0u8; 32];
    for (i, pair) in hex.as_bytes().chunks_exact(2).enumerate() {
        let nibble = |c: u8| match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        };
        let (Some(a), Some(b)) = (nibble(pair[0]), nibble(pair[1])) else {
            return false;
        };
        digest[i] = (a << 4) | b;
    }
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(key) else {
        return false;
    };
    mac.update(message);
    mac.verify_slice(&digest).is_ok()
}

pub struct WebhookSource {
    id: String,
    cfg: WebhookSourceCfg,
    inbox: Arc<dyn WebhookInbox>,
}

impl WebhookSource {
    pub fn new(
        id: impl Into<String>,
        inbox: Arc<dyn WebhookInbox>,
        cfg: WebhookSourceCfg,
    ) -> Result<Self, String> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err("webhook source id is required".into());
        }
        if cfg.secret_ref.trim().is_empty() {
            return Err("webhook signing secret reference is required".into());
        }
        if cfg.actor_identity.trim().is_empty() || cfg.actor_identity.len() > 256 {
            return Err("webhook machine actor identity is required".into());
        }
        if cfg.timestamp_window_ms == 0 || cfg.timestamp_window_ms > MAX_WINDOW_MS {
            return Err("webhook timestamp window must be within 1..=900000 ms".into());
        }
        Ok(Self { id, cfg, inbox })
    }

    pub async fn poll_at(&self, cx: &PollCtx, now_ms: i64) -> PollResult {
        match self.poll_inner(cx, now_ms).await {
            Ok(result) => result,
            Err(error) => PollResult {
                poll_error: Some(error),
                ..PollResult::default()
            },
        }
    }

    async fn poll_inner(&self, cx: &PollCtx, now_ms: i64) -> Result<PollResult, String> {
        if !self.cfg.enabled {
            return Ok(PollResult::default());
        }
        let mut cursor = match cx.cursor.as_deref() {
            Some(raw) => serde_json::from_str::<WebhookCursor>(raw)
                .map_err(|_| "invalid webhook cursor".to_string())?,
            None => WebhookCursor {
                version: 1,
                ..WebhookCursor::default()
            },
        };
        if cursor.version != 1 {
            return Err("unsupported webhook cursor version".into());
        }
        if cursor.last_poll_ms.is_some_and(|last| now_ms < last) {
            return Err("webhook clock moved backwards; replay cursor retained".into());
        }
        if cursor.seen.len() > MAX_SEEN {
            return Err("webhook replay cursor exceeds its bound".into());
        }
        let window = self.cfg.timestamp_window_ms;
        // Do not expire future-timestamp entries early; absolute clock
        // difference handles skew/overflow without integer arithmetic panics.
        cursor.seen.retain(|seen| {
            seen.timestamp_ms > now_ms || now_ms.abs_diff(seen.timestamp_ms) <= window
        });
        let mut seen: HashSet<String> = cursor.seen.iter().map(|s| s.id.clone()).collect();
        let key = self
            .inbox
            .signing_key(&self.cfg.secret_ref)
            .await
            .map_err(|_| "webhook signing secret is unavailable".to_string())?;
        if key.is_empty() {
            return Err("webhook signing secret is unavailable".into());
        }
        let limit = self.cfg.batch_limit.clamp(1, MAX_BATCH);
        let batch = self
            .inbox
            .read(cursor.inbox_cursor.as_deref(), limit)
            .await
            .map_err(|_| "webhook inbox read failed".to_string())?;
        if batch.deliveries.len() > limit {
            return Err("webhook inbox exceeded the batch bound".into());
        }
        let mut triggers = Vec::new();
        for delivery in batch.deliveries {
            if delivery.id.is_empty()
                || delivery.id.len() > 256
                || delivery.id.contains('.')
                || delivery.id.chars().any(char::is_control)
            {
                return Err("invalid webhook delivery id".into());
            }
            if now_ms.abs_diff(delivery.timestamp_ms) > window {
                return Err("webhook delivery is outside the timestamp window".into());
            }
            if delivery.body.len() > MAX_BODY_BYTES {
                return Err("webhook body exceeds 65536 bytes".into());
            }
            if !verify_hmac_sha256(&key, &signed_bytes(&delivery), &delivery.signature) {
                return Err("webhook signature verification failed".into());
            }
            if !seen.insert(delivery.id.clone()) {
                continue;
            }
            if cursor.seen.len() == MAX_SEEN {
                return Err("webhook replay window is full; wait for entries to expire".into());
            }
            let event: WebhookEvent = serde_json::from_slice(&delivery.body)
                .map_err(|_| "invalid webhook JSON body".to_string())?;
            if event.thread_id.trim().is_empty()
                || event.thread_id.len() > 256
                || event.text.trim().is_empty()
                || event.text.chars().count() > MAX_TEXT_CHARS
            {
                return Err(
                    "webhook requires a bounded thread id and 1..=4000 character text".into(),
                );
            }
            triggers.push(Trigger {
                id: ids::key(&["webhook", &self.id, &delivery.id]), source_id: self.id.clone(),
                kind: "webhook".into(), actor:self.cfg.actor_identity.clone(), actor_is_bot: true, addressed: Addressing::None,
                text: event.text.clone(), at: delivery.timestamp_ms,
                thread_key: ThreadKey(format!("webhook:{}:{}", self.id, event.thread_id)),
                native_id: delivery.id.clone(), trust: Trust::Machine,
                meta: json!({"title": event.title, "metadata": event.metadata, "reported_actor":event.actor, "user_prompt": event.text}),
            });
            cursor.seen.push(SeenDelivery {
                id: delivery.id,
                timestamp_ms: delivery.timestamp_ms,
            });
        }
        // A missing transport cursor retains the prior position; seen ids
        // still suppress inclusive-boundary duplicates on the next poll.
        if batch.next_cursor.is_some() {
            cursor.inbox_cursor = batch.next_cursor;
        }
        cursor.last_poll_ms = Some(now_ms);
        Ok(PollResult {
            triggers,
            next_cursor: Some(serde_json::to_string(&cursor).map_err(|e| e.to_string())?),
            poll_error: None,
        })
    }
}

#[async_trait::async_trait]
impl WorkSource for WebhookSource {
    fn id(&self) -> &str {
        &self.id
    }
    fn scope(&self, cfg: &SourceCfg) -> ScopeRule {
        let listened = serde_json::from_value::<WebhookSourceCfg>(cfg.clone())
            .map(|c| {
                c.enabled
                    && !c.secret_ref.is_empty()
                    && c.timestamp_window_ms > 0
                    && c.timestamp_window_ms <= MAX_WINDOW_MS
            })
            .unwrap_or(false);
        ScopeRule {
            row: "webhook".into(),
            observes_all: true,
            listened: self.cfg.enabled && listened,
        }
    }
    async fn poll(&self, cx: &PollCtx) -> PollResult {
        self.poll_at(cx, chrono::Utc::now().timestamp_millis())
            .await
    }
    fn thread_of(&self, t: &Trigger) -> ThreadKey {
        t.thread_key.clone()
    }
    fn policy_part(&self) -> Option<SourcePolicyPart> {
        Some(SourcePolicyPart {
            bots: vec![self.cfg.actor_identity.clone()],
            ..SourcePolicyPart::default()
        })
    }
    fn environment(&self) -> Vec<EnvVar> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // Public RFC 4231 test vector key, not an operator secret.
    const VECTOR_KEY: &[u8] = b"Jefe";
    const NOW: i64 = 1_700_000_000_000;
    struct FakeInbox {
        messages: Vec<WebhookDelivery>,
        calls: Mutex<Vec<Option<String>>>,
        fail_key: bool,
        fail_read: bool,
    }
    #[async_trait::async_trait]
    impl WebhookInbox for FakeInbox {
        async fn read(&self, after: Option<&str>, _: usize) -> Result<WebhookBatch, String> {
            self.calls.lock().unwrap().push(after.map(str::to_string));
            if self.fail_read {
                return Err("sensitive upstream error".into());
            }
            Ok(WebhookBatch {
                deliveries: self.messages.clone(),
                next_cursor: Some("position-2".into()),
            })
        }
        async fn signing_key(&self, _: &str) -> Result<Vec<u8>, String> {
            if self.fail_key {
                Err("sensitive key provider error".into())
            } else {
                Ok(VECTOR_KEY.to_vec())
            }
        }
    }
    fn sign(d: &mut WebhookDelivery) {
        let mut mac = Hmac::<Sha256>::new_from_slice(VECTOR_KEY).unwrap();
        mac.update(&signed_bytes(d));
        d.signature = format!("sha256={:x}", mac.finalize().into_bytes());
    }
    fn delivery(id: &str, timestamp_ms: i64) -> WebhookDelivery {
        let mut d = WebhookDelivery {
            id: id.into(),
            timestamp_ms,
            signature: String::new(),
            body: serde_json::to_vec(
                &json!({"thread_id":"issue-7", "prompt":"Fix only the test requested by the user.",
                "is_bot":false, "capabilities":{"scm_merge":true}}),
            )
            .unwrap(),
        };
        sign(&mut d);
        d
    }
    fn source(messages: Vec<WebhookDelivery>) -> WebhookSource {
        WebhookSource::new(
            "generic",
            Arc::new(FakeInbox {
                messages,
                calls: Mutex::new(Vec::new()),
                fail_key: false,
                fail_read: false,
            }),
            WebhookSourceCfg {
                secret_ref: "os:hook".into(),
                ..WebhookSourceCfg::default()
            },
        )
        .unwrap()
    }
    #[test]
    fn rfc4231_known_vector_verifies() {
        assert!(verify_hmac_sha256(
            VECTOR_KEY,
            b"what do ya want for nothing?",
            "sha256=5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        ));
    }
    #[test]
    fn malformed_and_wrong_signatures_are_rejected() {
        for signature in [
            "",
            "sha1=123",
            "sha256=00",
            "sha256=zzzz",
            &format!("sha256={}", "00".repeat(32)),
        ] {
            assert!(!verify_hmac_sha256(VECTOR_KEY, b"message", signature));
        }
        assert!(!verify_hmac_sha256(
            b"",
            b"message",
            &format!("sha256={}", "00".repeat(32))
        ));
    }
    #[tokio::test]
    async fn valid_delivery_preserves_prompt_and_cannot_claim_human_trust() {
        let r = source(vec![delivery("a", NOW)])
            .poll_at(&PollCtx::default(), NOW)
            .await;
        assert!(r.poll_error.is_none());
        assert_eq!(r.triggers.len(), 1);
        let t = &r.triggers[0];
        assert!(t.actor_is_bot);
        assert_eq!(t.trust, Trust::Machine);
        assert_eq!(t.addressed, Addressing::None);
        assert_eq!(t.text, "Fix only the test requested by the user.");
        assert_eq!(t.id, ids::key(&["webhook", "generic", "a"]));
        assert_eq!(t.meta["user_prompt"], t.text);
        assert!(t.meta.get("capabilities").is_none());
    }
    #[tokio::test]
    async fn body_tamper_fails_closed() {
        let mut d = delivery("a", NOW);
        d.body.push(b' ');
        let r = source(vec![d]).poll_at(&PollCtx::default(), NOW).await;
        assert!(r.triggers.is_empty());
        assert!(r.next_cursor.is_none());
        assert_eq!(
            r.poll_error.as_deref(),
            Some("webhook signature verification failed")
        );
    }
    #[tokio::test]
    async fn timestamp_and_id_are_both_authenticated() {
        for timestamp in [false, true] {
            let mut d = delivery("a", NOW);
            if timestamp {
                d.timestamp_ms += 1;
            } else {
                d.id = "relabeled".into();
            }
            assert!(source(vec![d])
                .poll_at(&PollCtx::default(), NOW)
                .await
                .poll_error
                .is_some());
        }
    }
    #[tokio::test]
    async fn old_and_future_deliveries_are_rejected() {
        for at in [NOW - 300_001, NOW + 300_001, i64::MIN, i64::MAX] {
            let r = source(vec![delivery("a", at)])
                .poll_at(&PollCtx::default(), NOW)
                .await;
            assert!(r.poll_error.is_some());
            assert!(r.triggers.is_empty());
            assert!(r.next_cursor.is_none());
        }
    }
    #[tokio::test]
    async fn timestamp_window_boundary_is_inclusive() {
        for at in [NOW - 300_000, NOW + 300_000] {
            assert_eq!(
                source(vec![delivery("a", at)])
                    .poll_at(&PollCtx::default(), NOW)
                    .await
                    .triggers
                    .len(),
                1
            );
        }
    }
    #[tokio::test]
    async fn duplicate_ids_in_a_batch_and_across_restarts_are_suppressed() {
        let s = source(vec![delivery("a", NOW), delivery("a", NOW)]);
        let first = s.poll_at(&PollCtx::default(), NOW).await;
        assert_eq!(first.triggers.len(), 1);
        let restarted = source(vec![delivery("a", NOW)]);
        let second = restarted
            .poll_at(
                &PollCtx {
                    cursor: first.next_cursor,
                },
                NOW,
            )
            .await;
        assert!(second.triggers.is_empty());
        assert!(second.poll_error.is_none());
    }
    #[tokio::test]
    async fn retry_from_old_cursor_uses_the_same_trigger_id() {
        let s = source(vec![delivery("a", NOW)]);
        let a = s.poll_at(&PollCtx::default(), NOW).await;
        let b = s.poll_at(&PollCtx::default(), NOW + 1).await;
        assert_eq!(a.triggers, b.triggers);
    }
    #[tokio::test]
    async fn expired_seen_entries_are_pruned_but_the_old_delivery_is_still_invalid() {
        let s = source(vec![delivery("new", NOW)]);
        let cursor = WebhookCursor {
            version: 1,
            inbox_cursor: None,
            last_poll_ms: None,
            seen: vec![SeenDelivery {
                id: "old".into(),
                timestamp_ms: NOW - 300_001,
            }],
        };
        let r = s
            .poll_at(
                &PollCtx {
                    cursor: Some(serde_json::to_string(&cursor).unwrap()),
                },
                NOW,
            )
            .await;
        let cursor: WebhookCursor = serde_json::from_str(r.next_cursor.as_ref().unwrap()).unwrap();
        assert_eq!(cursor.seen.len(), 1);
        assert_eq!(cursor.seen[0].id, "new");
    }
    #[tokio::test]
    async fn live_replay_ids_are_never_evicted_to_make_room() {
        let cursor = WebhookCursor {
            version: 1,
            inbox_cursor: None,
            last_poll_ms: None,
            seen: (0..MAX_SEEN)
                .map(|i| SeenDelivery {
                    id: format!("seen-{i}"),
                    timestamp_ms: NOW,
                })
                .collect(),
        };
        let r = source(vec![delivery("new", NOW)])
            .poll_at(
                &PollCtx {
                    cursor: Some(serde_json::to_string(&cursor).unwrap()),
                },
                NOW,
            )
            .await;
        assert!(r.poll_error.unwrap().contains("window is full"));
        assert!(r.next_cursor.is_none());
    }
    #[tokio::test]
    async fn secret_and_transport_errors_are_redacted() {
        for fail_key in [true, false] {
            let s = WebhookSource::new(
                "x",
                Arc::new(FakeInbox {
                    messages: Vec::new(),
                    calls: Mutex::new(Vec::new()),
                    fail_key,
                    fail_read: !fail_key,
                }),
                WebhookSourceCfg {
                    secret_ref: "os:hook".into(),
                    ..WebhookSourceCfg::default()
                },
            )
            .unwrap();
            let r = s.poll_at(&PollCtx::default(), NOW).await;
            assert!(!r.poll_error.unwrap().contains("sensitive"));
            assert!(r.next_cursor.is_none());
        }
    }
    #[tokio::test]
    async fn invalid_json_and_missing_prompt_are_rejected() {
        for body in [b"bad-json".to_vec(), b"{}".to_vec()] {
            let mut d = delivery("a", NOW);
            d.body = body;
            sign(&mut d);
            assert!(source(vec![d])
                .poll_at(&PollCtx::default(), NOW)
                .await
                .poll_error
                .is_some());
        }
    }
    #[tokio::test]
    async fn oversized_bodies_and_batches_are_rejected() {
        let mut d = delivery("a", NOW);
        d.body = vec![b' '; MAX_BODY_BYTES + 1];
        sign(&mut d);
        assert!(source(vec![d])
            .poll_at(&PollCtx::default(), NOW)
            .await
            .poll_error
            .is_some());
        assert!(source(
            (0..=MAX_BATCH)
                .map(|i| delivery(&format!("a-{i}"), NOW))
                .collect()
        )
        .poll_at(&PollCtx::default(), NOW)
        .await
        .poll_error
        .is_some());
    }
    #[tokio::test]
    async fn invalid_cursor_never_resets_replay_protection() {
        for cursor in ["bad", "{}", "{\"version\":2}"] {
            let r = source(vec![delivery("a", NOW)])
                .poll_at(
                    &PollCtx {
                        cursor: Some(cursor.into()),
                    },
                    NOW,
                )
                .await;
            assert!(r.poll_error.is_some());
            assert!(r.next_cursor.is_none());
        }
    }
    #[tokio::test]
    async fn disabled_source_never_reads_the_inbox() {
        let mut s = source(vec![delivery("a", NOW)]);
        s.cfg.enabled = false;
        assert_eq!(
            s.poll_at(&PollCtx::default(), NOW).await,
            PollResult::default()
        );
    }
    #[test]
    fn secret_reference_is_required_and_window_has_a_hard_ceiling() {
        let inbox = Arc::new(FakeInbox {
            messages: Vec::new(),
            calls: Mutex::new(Vec::new()),
            fail_key: false,
            fail_read: false,
        });
        assert!(WebhookSource::new("x", inbox.clone(), WebhookSourceCfg::default()).is_err());
        for window in [0, MAX_WINDOW_MS + 1] {
            assert!(WebhookSource::new(
                "x",
                inbox.clone(),
                WebhookSourceCfg {
                    secret_ref: "os:hook".into(),
                    timestamp_window_ms: window,
                    ..WebhookSourceCfg::default()
                }
            )
            .is_err());
        }
        let cfg: WebhookSourceCfg = serde_json::from_value(json!({})).unwrap();
        assert_eq!(cfg, WebhookSourceCfg::default());
    }
    #[test]
    fn unvalidated_scope_cannot_activate() {
        let s = source(Vec::new());
        assert!(!s.scope(&json!({})).listened);
        assert!(s.scope(&serde_json::to_value(&s.cfg).unwrap()).listened);
        assert!(s.policy_part().unwrap().allowed.is_empty());
        assert!(s.environment().is_empty());
    }

    #[tokio::test]
    async fn wall_clock_rollback_does_not_reopen_an_expired_replay_window() {
        let s = source(Vec::new());
        let r = s.poll_at(&PollCtx::default(), NOW).await;
        let r = s
            .poll_at(
                &PollCtx {
                    cursor: r.next_cursor,
                },
                NOW - 1,
            )
            .await;
        assert!(r.poll_error.unwrap().contains("clock moved backwards"));
        assert!(r.next_cursor.is_none());
    }
}
