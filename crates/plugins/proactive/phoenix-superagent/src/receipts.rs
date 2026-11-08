//! Durable outbox with receipts for the Phoenix superagent (plan §5.C C2).
//!
//! Every outbound message gets a **receipt** row in `superagent_outbox` before
//! it is delivered. Receipts are first-writer-wins by deterministic id: the
//! caller derives `id` from the message content (see `crate::ids::key` /
//! `crate::ids::receipt_key`), so the live event, a history backfill, and a
//! poll of the same message all produce one receipt — "the agent never spams
//! and never loses a reply" holds under crashes and retries.
//!
//! Per-conversation ordering: within one `(ticket_id, destination)`
//! conversation a receipt waits behind earlier pending receipts — unless those
//! are stuck (three or more failed send attempts), in which case they are
//! surfaced as a health problem and no longer block. A permanent drop happens
//! **only** through [`Outbox::drop`] with a provably-gone reason
//! (`channel_gone` | `channel_ignored`); a source being off means wait.
//! Withdrawal (question replacement) marks the receipt `withdrawn` and leaves
//! the queued delivery effect to be skipped by its worker.
//!
//! Delivery is driven by the effect queue: [`Outbox::send`] also enqueues a
//! `reply` effect (see [`OUTBOX_EFFECT_KIND`]) keyed by the receipt id, so the
//! durable-spine worker claims the effect, consults the receipt, sends, and
//! records the outcome back here.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};

use crate::durable_store::{DurableResult, DurableStore, OUTBOX_RECORD_PREFIX};
use crate::effects::Effects;

/// The effect kind the outbox enqueues to drive delivery of a pending
/// receipt. It is an ordered kind ([`crate::effects::ORDERED_KINDS`]), so
/// reply deliveries hold back behind earlier ones.
pub const OUTBOX_EFFECT_KIND: &str = "reply";

/// Pending send attempts after which a receipt stops blocking its
/// conversation and is surfaced as a health problem instead (plan C2: "a
/// message waits behind an earlier pending one until that fails 3x").
pub const OUTBOX_STUCK_ATTEMPTS: u32 = 3;

/// The only reasons a receipt may be permanently dropped: the channel is
/// provably gone (deleted issue, recalled message). A source being off is a
/// wait, never a drop.
pub const VALID_DROP_REASONS: &[&str] = &["channel_gone", "channel_ignored"];

/// How many pending receipts of one conversation
/// [`Outbox::next_sendable`] scans before giving up. A conversation with more
/// stuck receipts than this is pathological and is reported by
/// [`Outbox::stuck_receipts`].
pub const PENDING_SCAN_LIMIT: usize = 200;

/// Delivery state of a receipt, stored as lowercase strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptStatus {
    /// Waiting to be delivered.
    Pending,
    /// Delivered. Terminal: re-sending the same message never re-delivers.
    Sent,
    /// Permanently dropped with a validated [`VALID_DROP_REASONS`] reason.
    Dropped,
    /// Withdrawn (e.g. question replacement). Terminal.
    Withdrawn,
}

impl Default for ReceiptStatus {
    fn default() -> Self {
        Self::Pending
    }
}

impl ReceiptStatus {
    /// The lowercase string the status is stored as in the database (the
    /// serde representation, and what bound-parameter writes use).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Sent => "sent",
            Self::Dropped => "dropped",
            Self::Withdrawn => "withdrawn",
        }
    }
}

/// One outbound-message receipt (`superagent_outbox`). The record id is the
/// deterministic receipt id, so first-writer-wins is an id-level race.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxReceipt {
    /// Deterministic content-hash receipt id. Callers derive it from the
    /// message content (e.g. `crate::ids::receipt_key(domain, kind,
    /// native_id)`), so a retried send of the same logical message lands on
    /// this exact row instead of duplicating it. The caller supplies the id;
    /// this module never generates one.
    #[serde(default, deserialize_with = "deserialize_receipt_id")]
    pub id: String,
    /// The ticket this message belongs to (conversation key half 1).
    #[serde(default)]
    pub ticket_id: String,
    /// The channel address the message goes to (conversation key half 2).
    #[serde(default)]
    pub destination: String,
    /// Why the message exists (e.g. `ack`, `reply`, `notice`).
    #[serde(default)]
    pub purpose: String,
    /// Delivery state.
    #[serde(default)]
    pub status: ReceiptStatus,
    /// Per-conversation ordering position, assigned by the caller (e.g. the
    /// ticket's message counter).
    #[serde(default)]
    pub seq: i64,
    /// Failed send attempts recorded so far.
    #[serde(default)]
    pub attempts: u32,
    /// Set only when the receipt was dropped with a validated reason.
    /// Skipped when absent: the SCHEMAFULL column is `option<string>`, and
    /// SurrealDB rejects an explicit JSON `null` for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_reason: Option<String>,
}

/// Decode a receipt id from a decoded row. The record's implicit `id` field
/// decodes as `superagent_outbox:<id>` (the SQL rendering of the record id);
/// callers use the bare receipt id — also carried in the `receipt_id` column —
/// so the table prefix is stripped here.
fn deserialize_receipt_id<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = String::deserialize(deserializer)?;
    Ok(match raw.strip_prefix(OUTBOX_RECORD_PREFIX) {
        Some(stripped) => stripped.to_string(),
        None => raw,
    })
}

/// What [`Outbox::send`] must do given a row that may already exist under the
/// draft's deterministic id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendDecision {
    /// No row exists: store the draft as a fresh pending receipt.
    Insert,
    /// A pending row already exists: first writer wins on content — keep the
    /// stored row (the caller's draft is discarded) and re-arm the delivery
    /// effect. This heals a crash between the receipt insert and the effect
    /// enqueue, and re-arms a backed-off effect.
    KeepPending,
    /// A terminal row (sent/dropped/withdrawn) already exists: keep it, never
    /// re-deliver, never re-enqueue the delivery effect.
    KeepTerminal,
}

/// Decide what a send does with a possibly-existing stored receipt.
pub fn send_decision(existing: Option<&OutboxReceipt>) -> SendDecision {
    match existing {
        None => SendDecision::Insert,
        Some(receipt) => match receipt.status {
            ReceiptStatus::Pending => SendDecision::KeepPending,
            ReceiptStatus::Sent | ReceiptStatus::Dropped | ReceiptStatus::Withdrawn => {
                SendDecision::KeepTerminal
            }
        },
    }
}

/// Whether a receipt may be permanently dropped with this reason.
pub fn is_valid_drop_reason(reason: &str) -> bool {
    VALID_DROP_REASONS.contains(&reason)
}

/// Pick the sendable receipt out of a conversation's pending receipts,
/// ordered oldest (`seq ASC`) first — the pure form of the C2 ordering rule:
///
/// > return the oldest pending receipt only if no earlier pending one exists,
/// > unless that earlier one has [`OUTBOX_STUCK_ATTEMPTS`] failed attempts —
/// > then it is surfaced as a health problem and no longer blocks.
///
/// Concretely: the first pending receipt with `attempts < OUTBOX_STUCK_ATTEMPTS`
/// is returned. The oldest pending receipt trivially has no earlier pending
/// one, so it is sendable unless it is itself stuck. Every receipt it skips
/// has hit the stuck threshold: those are surfaced by [`Outbox::stuck_receipts`]
/// (a health problem) instead of blocking the conversation forever. If every
/// pending receipt is stuck, nothing is sendable.
pub fn sendable_head_index(pending_in_seq_order: &[OutboxReceipt]) -> Option<usize> {
    pending_in_seq_order
        .iter()
        .position(|receipt| receipt.attempts < OUTBOX_STUCK_ATTEMPTS)
}

/// What an [`Outbox::send`] call did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendOutcome {
    /// The receipt now stored under the draft's id: the freshly inserted row,
    /// or the pre-existing row (first writer wins on content).
    pub receipt: OutboxReceipt,
    /// `true` when this call created the row; `false` when a row already
    /// existed under the deterministic id.
    pub created: bool,
}

/// Handle on the durable outbox. Cheap to clone.
#[derive(Clone)]
pub struct Outbox {
    store: DurableStore,
    effects: Effects,
}

impl Outbox {
    /// Build an outbox on the shared durable store and effect queue.
    pub fn new(store: DurableStore, effects: Effects) -> Self {
        Self { store, effects }
    }

    /// The underlying store (for schema wiring and composition).
    pub fn store(&self) -> &DurableStore {
        &self.store
    }

    /// The delivery-effect queue the outbox enqueues into.
    pub fn effects(&self) -> &Effects {
        &self.effects
    }

    /// Record an outbound message: first-writer-wins receipt insert by the
    /// draft's deterministic id (an existing row is returned unchanged — the
    /// caller's draft never overwrites stored state), plus a `reply` delivery
    /// effect keyed by the receipt id.
    ///
    /// Ordering: the receipt and its effect are **two calls, not one
    /// transaction**. The receipt is the durable fact and the dedupe point;
    /// the effect is only the delivery trigger. The crate holds no
    /// transaction idiom spanning both stores, and
    /// `phoenix-storage-surrealdb`'s scheduler warns that holding an
    /// interactive transaction open across unrelated writes blocks every
    /// other query on the embedded engine. A crash between the two calls
    /// leaves a receipt without an effect, which the next send of the same
    /// message heals: the deterministic id finds the pending receipt
    /// ([`SendDecision::KeepPending`]) and the enqueue inserts the missing
    /// effect row. A terminal receipt never re-enqueues — the same message is
    /// never delivered twice.
    ///
    /// The draft is normalized on insert: status `pending`, zero attempts, no
    /// drop reason. An existing pending row's stored `seq` wins over the
    /// draft's, so conversation order is assigned once, by the first writer.
    pub async fn send(&self, draft: &OutboxReceipt) -> DurableResult<SendOutcome> {
        let stored = OutboxReceipt {
            id: draft.id.clone(),
            ticket_id: draft.ticket_id.clone(),
            destination: draft.destination.clone(),
            purpose: draft.purpose.clone(),
            status: ReceiptStatus::Pending,
            seq: draft.seq,
            attempts: 0,
            drop_reason: None,
        };
        let (receipt, created) = self.store.insert_receipt_first_wins(&stored).await?;

        let decision = if created {
            SendDecision::Insert
        } else {
            send_decision(Some(&receipt))
        };
        if matches!(decision, SendDecision::Insert | SendDecision::KeepPending) {
            // The effect is keyed by the receipt id itself: the caller derived
            // that id deterministically from the message content (via
            // crate::ids::receipt_key), so the effect key is equally
            // deterministic and stable across retries. Re-sends of a pending
            // receipt coalesce onto the same effect row (same key) instead of
            // duplicating it.
            let payload: JsonValue = json!({
                "receipt_id": receipt.id,
                "ticket_id": receipt.ticket_id,
                "destination": receipt.destination,
                "purpose": receipt.purpose,
            });
            self.effects
                .enqueue(OUTBOX_EFFECT_KIND, &receipt.id, payload)
                .await?;
        }

        Ok(SendOutcome { receipt, created })
    }

    /// Read one receipt by its deterministic id.
    pub async fn get_receipt(&self, id: &str) -> DurableResult<Option<OutboxReceipt>> {
        self.store.select_receipt(id).await
    }

    /// Mark a pending receipt sent after a successful delivery. Returns
    /// `false` when the receipt is not pending (a withdrawn receipt is never
    /// resurrected into "sent").
    pub async fn mark_sent(&self, id: &str) -> DurableResult<bool> {
        self.store.mark_receipt_sent(id).await
    }

    /// Permanently drop a pending receipt. Only a provably-gone channel
    /// justifies a drop — [`VALID_DROP_REASONS`] — anything else is an error,
    /// so "source off" can never silently discard a reply. Returns `false`
    /// when the receipt is not pending.
    pub async fn drop(&self, id: &str, reason: &str) -> DurableResult<bool> {
        if !is_valid_drop_reason(reason) {
            return Err(format!(
                "invalid drop reason {reason:?}: only {VALID_DROP_REASONS:?} are allowed"
            ));
        }
        self.store.drop_receipt(id, reason).await
    }

    /// Mark a pending receipt withdrawn (question replacement). The receipt's
    /// queued delivery effect is ignored, not mutated: the worker claims it,
    /// consults the receipt (now `withdrawn`), and completes it without
    /// sending. If the orchestrator later wants the effect row itself
    /// cancelled eagerly, that wiring belongs beside the effect worker.
    /// Returns `false` when the receipt is not pending.
    pub async fn withdraw(&self, id: &str) -> DurableResult<bool> {
        self.store.withdraw_receipt(id).await
    }

    /// Count one failed send attempt against a pending receipt. The new
    /// attempt count is returned; `None` means the receipt is not pending.
    /// At [`OUTBOX_STUCK_ATTEMPTS`] the receipt stops blocking its
    /// conversation ([`Outbox::next_sendable`]) and shows up as stuck.
    pub async fn record_send_failure(&self, id: &str) -> DurableResult<Option<u32>> {
        self.store.record_receipt_failure(id).await
    }

    /// The conversation's next sendable receipt, or `None` when nothing is
    /// sendable. Implements the C2 ordering rule — see
    /// [`sendable_head_index`] for the exact predicate. The oldest pending
    /// receipt is returned as-is (its `attempts` are the worker's problem);
    /// stuck receipts before it are surfaced by [`Outbox::stuck_receipts`].
    pub async fn next_sendable(
        &self,
        ticket_id: &str,
        destination: &str,
    ) -> DurableResult<Option<OutboxReceipt>> {
        let pending = self
            .store
            .select_pending_receipts(ticket_id, destination, PENDING_SCAN_LIMIT)
            .await?;
        Ok(sendable_head_index(&pending).map(|index| pending[index].clone()))
    }

    /// The conversation's stuck receipts: pending rows with
    /// [`OUTBOX_STUCK_ATTEMPTS`] or more failed attempts, oldest first.
    /// Surfacing these is the health problem the ordering rule promises;
    /// resolving one is a human decision ([`Outbox::drop`] with a proven
    /// reason, or re-attempting delivery).
    pub async fn stuck_receipts(
        &self,
        ticket_id: &str,
        destination: &str,
    ) -> DurableResult<Vec<OutboxReceipt>> {
        self.store
            .select_stuck_receipts(ticket_id, destination, OUTBOX_STUCK_ATTEMPTS)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::ORDERED_KINDS;
    use phoenix_storage_surrealdb::SurrealEngine;
    use serde_json::from_value;
    use std::sync::Arc;

    async fn test_outbox() -> Outbox {
        let engine = Arc::new(
            SurrealEngine::open_in_memory()
                .await
                .expect("in-memory surreal open failed"),
        );
        let store = DurableStore::new(engine);
        store.apply_schema().await.expect("schema apply failed");
        let effects = Effects::new(store.clone());
        Outbox::new(store, effects)
    }

    fn draft(id: &str, seq: i64) -> OutboxReceipt {
        OutboxReceipt {
            id: id.to_string(),
            ticket_id: "t1".to_string(),
            destination: "github:issue/7".to_string(),
            purpose: "reply".to_string(),
            status: ReceiptStatus::Pending,
            seq,
            attempts: 0,
            drop_reason: None,
        }
    }

    fn now_ms() -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    // ------------------------------------------------------------------
    // Pure logic (no database)
    // ------------------------------------------------------------------

    #[test]
    fn sendable_head_returns_the_oldest_unstuck_receipt() {
        let receipt = |id: &str, seq: i64, attempts: u32| OutboxReceipt {
            attempts,
            seq,
            id: id.to_string(),
            ..draft(id, seq)
        };

        // The oldest receipt is sendable: it has no earlier pending one.
        let pending = vec![receipt("a", 1, 0), receipt("b", 2, 0)];
        assert_eq!(sendable_head_index(&pending), Some(0));

        // A stuck head no longer blocks: the next unstuck receipt is returned.
        let pending = vec![receipt("a", 1, 3), receipt("b", 2, 0)];
        assert_eq!(sendable_head_index(&pending), Some(1));

        // Multiple stuck heads: skip them all.
        let pending = vec![receipt("a", 1, 3), receipt("b", 2, 5), receipt("c", 3, 0)];
        assert_eq!(sendable_head_index(&pending), Some(2));

        // Everything stuck: nothing is sendable.
        let pending = vec![receipt("a", 1, 3), receipt("b", 2, 3)];
        assert_eq!(sendable_head_index(&pending), None);

        // Exactly at the threshold counts as stuck.
        let pending = vec![receipt("a", 1, OUTBOX_STUCK_ATTEMPTS)];
        assert_eq!(sendable_head_index(&pending), None);
    }

    #[test]
    fn drop_reasons_are_restricted_to_provably_gone_channels() {
        assert!(is_valid_drop_reason("channel_gone"));
        assert!(is_valid_drop_reason("channel_ignored"));
        assert!(
            !is_valid_drop_reason("source_off"),
            "source off means wait, never drop"
        );
        assert!(!is_valid_drop_reason(""));
        assert!(
            !is_valid_drop_reason("CHANNEL_GONE"),
            "reasons are exact lowercase"
        );
    }

    #[test]
    fn send_decision_keeps_terminal_rows_and_rearms_pending_ones() {
        assert_eq!(send_decision(None), SendDecision::Insert);

        let pending = draft("r1", 1);
        assert_eq!(send_decision(Some(&pending)), SendDecision::KeepPending);

        for status in [
            ReceiptStatus::Sent,
            ReceiptStatus::Dropped,
            ReceiptStatus::Withdrawn,
        ] {
            let terminal = OutboxReceipt {
                status,
                ..draft("r1", 1)
            };
            assert_eq!(
                send_decision(Some(&terminal)),
                SendDecision::KeepTerminal,
                "{status:?} receipts must never re-deliver"
            );
        }
    }

    #[test]
    fn receipt_id_survives_the_record_id_prefix() {
        let row: OutboxReceipt = from_value(json!({
            "id": "superagent_outbox:abc123",
            "receipt_id": "abc123",
            "ticket_id": "t1",
            "destination": "github:issue/7",
            "purpose": "reply",
            "status": "pending",
            "seq": 7,
            "attempts": 2,
            "drop_reason": null
        }))
        .expect("decode receipt row");
        assert_eq!(row.id, "abc123", "the table prefix is stripped back off");
        assert_eq!(row.status, ReceiptStatus::Pending);
        assert_eq!(row.drop_reason, None);
        assert_eq!(row.attempts, 2);
    }

    #[test]
    fn reply_is_the_delivery_effect_kind_and_is_ordered() {
        assert!(ORDERED_KINDS.contains(&OUTBOX_EFFECT_KIND));
    }

    // ------------------------------------------------------------------
    // Database path (in-memory SurrealDB engine)
    // ------------------------------------------------------------------

    #[tokio::test]
    async fn send_is_first_writer_wins_and_enqueues_one_delivery_effect() {
        let outbox = test_outbox().await;

        let first = outbox.send(&draft("r1", 1)).await.expect("first send");
        assert!(first.created);
        assert_eq!(first.receipt.status, ReceiptStatus::Pending);

        // A different draft under the same deterministic id loses the race:
        // the stored row wins (first writer wins on content).
        let second = outbox
            .send(&OutboxReceipt {
                seq: 999,
                ..draft("r1", 999)
            })
            .await
            .expect("second send");
        assert!(!second.created);
        assert_eq!(
            second.receipt.seq, 1,
            "the stored seq wins over a late draft"
        );
        assert_eq!(second.receipt, first.receipt);

        // Exactly one delivery effect exists for the receipt, keyed by its id.
        // Claim with a clock at or after the enqueue (its `due` is the
        // enqueue-time clock).
        let claimed = outbox
            .effects()
            .claim(OUTBOX_EFFECT_KIND, 10, now_ms())
            .await
            .expect("claim delivery effect");
        assert_eq!(claimed.len(), 1, "re-sends must not duplicate the effect");
        assert_eq!(claimed[0].key, "r1");
        assert_eq!(claimed[0].payload["receipt_id"], json!("r1"));
    }

    #[tokio::test]
    async fn resend_of_a_pending_receipt_rearms_a_backed_off_effect() {
        let outbox = test_outbox().await;

        outbox.send(&draft("r1", 1)).await.expect("send");
        let now = now_ms();

        // Push the delivery effect into a backoff window (as a failed send
        // would), then re-send the same message: the pending receipt keeps
        // the coalescing rule alive and the effect becomes due immediately
        // again, with its queue position preserved.
        let effect = outbox
            .effects()
            .claim(OUTBOX_EFFECT_KIND, 1, now)
            .await
            .expect("claim effect")
            .remove(0);
        outbox
            .effects()
            .fail(
                &effect.key,
                effect.generation,
                &crate::effects::EffectError::Retry("send failed".into()),
                now,
                crate::effects::DEFAULT_BACKOFF,
            )
            .await
            .expect("fail effect");

        outbox.send(&draft("r1", 1)).await.expect("resend");

        // The resend's coalesce made the effect due at the resend-time clock.
        let rearmed = outbox
            .effects()
            .claim(OUTBOX_EFFECT_KIND, 1, now_ms())
            .await
            .expect("claim rearmed effect");
        assert_eq!(
            rearmed.len(),
            1,
            "the resend must make the effect due again"
        );
        assert_eq!(
            rearmed[0].seq, effect.seq,
            "coalescing preserves the queue position"
        );
    }

    #[tokio::test]
    async fn terminal_receipts_never_reenqueue_the_delivery_effect() {
        let outbox = test_outbox().await;

        outbox.send(&draft("r1", 1)).await.expect("send");

        // The worker skips the effect (receipt resolved elsewhere)...
        let effect = outbox
            .effects()
            .claim(OUTBOX_EFFECT_KIND, 1, now_ms())
            .await
            .expect("claim effect")
            .remove(0);
        outbox
            .effects()
            .complete(&effect.key, effect.generation)
            .await
            .expect("complete effect");

        // ...the receipt is marked sent...
        assert!(outbox.mark_sent("r1").await.expect("mark sent"));

        // ...and a late re-send of the same message must not re-deliver.
        outbox.send(&draft("r1", 1)).await.expect("resend");
        let claimed = outbox
            .effects()
            .claim(OUTBOX_EFFECT_KIND, 10, now_ms())
            .await
            .expect("claim after resend");
        assert!(claimed.is_empty(), "sent receipts must never re-deliver");
    }

    #[tokio::test]
    async fn drop_validates_its_reason_and_marks_pending_only() {
        let outbox = test_outbox().await;
        outbox.send(&draft("r1", 1)).await.expect("send");

        let error = outbox
            .drop("r1", "source_off")
            .await
            .expect_err("a source being off must not justify a drop");
        assert!(
            error.contains("drop reason"),
            "error names the rule: {error}"
        );

        assert!(outbox.drop("r1", "channel_gone").await.expect("drop"));
        let receipt = outbox
            .get_receipt("r1")
            .await
            .expect("read")
            .expect("exists");
        assert_eq!(receipt.status, ReceiptStatus::Dropped);
        assert_eq!(receipt.drop_reason.as_deref(), Some("channel_gone"));

        // Already dropped: not pending anymore.
        assert!(!outbox
            .drop("r1", "channel_ignored")
            .await
            .expect("second drop"));
    }

    #[tokio::test]
    async fn withdraw_marks_pending_only_and_blocks_mark_sent() {
        let outbox = test_outbox().await;
        outbox.send(&draft("r1", 1)).await.expect("send");

        assert!(outbox.withdraw("r1").await.expect("withdraw"));
        let receipt = outbox
            .get_receipt("r1")
            .await
            .expect("read")
            .expect("exists");
        assert_eq!(receipt.status, ReceiptStatus::Withdrawn);
        assert!(!outbox.withdraw("r1").await.expect("second withdraw"));
        assert!(
            !outbox.mark_sent("r1").await.expect("mark sent"),
            "a withdrawn receipt is never sent"
        );
    }

    #[tokio::test]
    async fn next_sendable_skips_stuck_heads_and_surfaces_them() {
        let outbox = test_outbox().await;
        outbox.send(&draft("a", 1)).await.expect("send a");
        outbox.send(&draft("b", 2)).await.expect("send b");

        // The oldest pending receipt is sendable.
        let head = outbox
            .next_sendable("t1", "github:issue/7")
            .await
            .expect("next sendable")
            .expect("head exists");
        assert_eq!(head.id, "a");

        // Three failed sends make "a" stuck: it stops blocking "b" and is
        // surfaced as a health problem instead.
        for _ in 0..OUTBOX_STUCK_ATTEMPTS {
            outbox
                .record_send_failure("a")
                .await
                .expect("record failure");
        }
        let stuck_a = outbox
            .get_receipt("a")
            .await
            .expect("read")
            .expect("exists");
        assert_eq!(stuck_a.attempts, OUTBOX_STUCK_ATTEMPTS);

        let head = outbox
            .next_sendable("t1", "github:issue/7")
            .await
            .expect("next sendable")
            .expect("b is now sendable");
        assert_eq!(head.id, "b");

        let stuck = outbox
            .stuck_receipts("t1", "github:issue/7")
            .await
            .expect("stuck receipts");
        assert_eq!(stuck.len(), 1);
        assert_eq!(stuck[0].id, "a");

        // Once "b" is stuck too, nothing is sendable.
        for _ in 0..OUTBOX_STUCK_ATTEMPTS {
            outbox
                .record_send_failure("b")
                .await
                .expect("record failure");
        }
        assert!(
            outbox
                .next_sendable("t1", "github:issue/7")
                .await
                .expect("next sendable")
                .is_none(),
            "a fully stuck conversation sends nothing"
        );
        let stuck = outbox
            .stuck_receipts("t1", "github:issue/7")
            .await
            .expect("stuck receipts");
        assert_eq!(
            stuck.len(),
            2,
            "both stuck receipts are surfaced, oldest first"
        );
        assert_eq!(stuck[0].id, "a");
        assert_eq!(stuck[1].id, "b");
    }

    #[tokio::test]
    async fn record_send_failure_counts_only_pending_receipts() {
        let outbox = test_outbox().await;
        outbox.send(&draft("r1", 1)).await.expect("send");

        assert_eq!(
            outbox.record_send_failure("r1").await.expect("failure"),
            Some(1)
        );
        assert_eq!(
            outbox.record_send_failure("r1").await.expect("failure"),
            Some(2)
        );

        assert!(outbox.mark_sent("r1").await.expect("mark sent"));
        assert_eq!(
            outbox.record_send_failure("r1").await.expect("failure"),
            None,
            "a sent receipt no longer counts attempts"
        );

        // The receipt keeps its total attempt count (the worker's diagnostics
        // and the stuck rule both read it) and its terminal status.
        let receipt = outbox
            .get_receipt("r1")
            .await
            .expect("read")
            .expect("exists");
        assert_eq!(receipt.attempts, 2);
        assert_eq!(receipt.status, ReceiptStatus::Sent);
        assert_eq!(receipt.drop_reason, None);
    }
}
