use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};

use crate::durable_store::{DurableResult, DurableStore, OUTBOX_RECORD_PREFIX};
use crate::effects::Effects;

pub const OUTBOX_EFFECT_KIND: &str = "reply";

pub const OUTBOX_STUCK_ATTEMPTS: u32 = 3;

pub const VALID_DROP_REASONS: &[&str] = &["channel_gone", "channel_ignored"];

pub const PENDING_SCAN_LIMIT: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptStatus {
    Pending,
    Sent,
    Dropped,
    Withdrawn,
}

impl Default for ReceiptStatus {
    fn default() -> Self {
        Self::Pending
    }
}

impl ReceiptStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Sent => "sent",
            Self::Dropped => "dropped",
            Self::Withdrawn => "withdrawn",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxReceipt {
    #[serde(default, deserialize_with = "deserialize_receipt_id")]
    pub id: String,
    #[serde(default)]
    pub ticket_id: String,
    #[serde(default)]
    pub destination: String,
    #[serde(default)]
    pub purpose: String,
    #[serde(default)]
    pub status: ReceiptStatus,
    #[serde(default)]
    pub seq: i64,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_reason: Option<String>,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendDecision {
    Insert,
    KeepPending,
    KeepTerminal,
}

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

pub fn is_valid_drop_reason(reason: &str) -> bool {
    VALID_DROP_REASONS.contains(&reason)
}

pub fn sendable_head_index(pending_in_seq_order: &[OutboxReceipt]) -> Option<usize> {
    pending_in_seq_order
        .iter()
        .position(|receipt| receipt.attempts < OUTBOX_STUCK_ATTEMPTS)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendOutcome {
    pub receipt: OutboxReceipt,
    pub created: bool,
}

#[derive(Clone)]
pub struct Outbox {
    store: DurableStore,
    effects: Effects,
}

impl Outbox {
    pub fn new(store: DurableStore, effects: Effects) -> Self {
        Self { store, effects }
    }

    pub fn store(&self) -> &DurableStore {
        &self.store
    }

    pub fn effects(&self) -> &Effects {
        &self.effects
    }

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

    pub async fn get_receipt(&self, id: &str) -> DurableResult<Option<OutboxReceipt>> {
        self.store.select_receipt(id).await
    }

    pub async fn mark_sent(&self, id: &str) -> DurableResult<bool> {
        self.store.mark_receipt_sent(id).await
    }

    pub async fn drop(&self, id: &str, reason: &str) -> DurableResult<bool> {
        if !is_valid_drop_reason(reason) {
            return Err(format!(
                "invalid drop reason {reason:?}: only {VALID_DROP_REASONS:?} are allowed"
            ));
        }
        self.store.drop_receipt(id, reason).await
    }

    pub async fn withdraw(&self, id: &str) -> DurableResult<bool> {
        self.store.withdraw_receipt(id).await
    }

    pub async fn record_send_failure(&self, id: &str) -> DurableResult<Option<u32>> {
        self.store.record_receipt_failure(id).await
    }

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

    #[test]
    fn sendable_head_returns_the_oldest_unstuck_receipt() {
        let receipt = |id: &str, seq: i64, attempts: u32| OutboxReceipt {
            attempts,
            seq,
            id: id.to_string(),
            ..draft(id, seq)
        };

        let pending = vec![receipt("a", 1, 0), receipt("b", 2, 0)];
        assert_eq!(sendable_head_index(&pending), Some(0));

        let pending = vec![receipt("a", 1, 3), receipt("b", 2, 0)];
        assert_eq!(sendable_head_index(&pending), Some(1));

        let pending = vec![receipt("a", 1, 3), receipt("b", 2, 5), receipt("c", 3, 0)];
        assert_eq!(sendable_head_index(&pending), Some(2));

        let pending = vec![receipt("a", 1, 3), receipt("b", 2, 3)];
        assert_eq!(sendable_head_index(&pending), None);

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

    #[tokio::test]
    async fn send_is_first_writer_wins_and_enqueues_one_delivery_effect() {
        let outbox = test_outbox().await;

        let first = outbox.send(&draft("r1", 1)).await.expect("first send");
        assert!(first.created);
        assert_eq!(first.receipt.status, ReceiptStatus::Pending);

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

        assert!(outbox.mark_sent("r1").await.expect("mark sent"));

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

        let head = outbox
            .next_sendable("t1", "github:issue/7")
            .await
            .expect("next sendable")
            .expect("head exists");
        assert_eq!(head.id, "a");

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
