use crate::authority::{
    card_from_candidate, card_to_input, decision_for_status, outcome_for_decision, ProactiveScope,
};
use crate::evidence::EvidenceItem;
use crate::mandate::AutonomyLevel;
use chrono::{DateTime, Utc};
use phoenix_storage_surrealdb::ProactiveCandidateRepository;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// Hard cap on cards retained in memory. Long unattended runs must not grow
/// the inbox without bound just because decided cards are kept for inspection.
pub const MAX_RETAINED_CARDS: usize = 5_000;

/// How many durable candidates one read may return. The repository clamps to
/// its own limit; this only keeps the cache bounded.
const DURABLE_READ_LIMIT: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionStatus {
    Pending,
    Approved,
    Rejected,
    Snoozed,
    Executed,
    Ignored,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestionCard {
    pub id: String,
    pub title: String,
    pub description: String,
    pub source_event_id: String,
    #[serde(default)]
    pub project_id: Option<String>,
    pub recommended_action: String,
    pub autonomy_level: AutonomyLevel,
    pub confidence: f64,
    pub status: SuggestionStatus,
    pub created_at: DateTime<Utc>,
    pub snoozed_until: Option<DateTime<Utc>>,
    #[serde(default)]
    pub priority: f64,
    #[serde(default)]
    pub score_version: i64,
    #[serde(default)]
    pub rationale: String,
    #[serde(default)]
    pub evidence: Vec<EvidenceItem>,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub signal_kind: Option<String>,
    #[serde(default)]
    pub shadow: bool,
    #[serde(default)]
    pub policy_version: u64,
}

/// What happened when a card was offered to the inbox.
#[derive(Debug, Clone)]
pub enum PushOutcome {
    /// The card is stored (possibly deduplicated against an earlier signal).
    /// Boxed so the common no-op variant is not dwarfed by the card payload.
    Stored {
        card: Box<SuggestionCard>,
        deduplicated: bool,
    },
    /// The owner previously dismissed this signal; it must not be re-emitted.
    Suppressed,
}

/// The owner-scoped repository that is authoritative whenever it is attached.
#[derive(Clone)]
struct DurableInbox {
    repository: Arc<dyn ProactiveCandidateRepository>,
    scope: ProactiveScope,
}

impl std::fmt::Debug for DurableInbox {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DurableInbox")
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
pub struct SuggestionInbox {
    cards: Arc<RwLock<HashMap<String, SuggestionCard>>>,
    durable: Arc<RwLock<Option<DurableInbox>>>,
}

impl Default for SuggestionInbox {
    fn default() -> Self {
        Self::new()
    }
}

impl SuggestionInbox {
    pub fn new() -> Self {
        Self {
            cards: Arc::new(RwLock::new(HashMap::new())),
            durable: Arc::new(RwLock::new(None)),
        }
    }

    /// Make the owner-scoped repository authoritative for deduplication,
    /// approvals, snoozes and outcomes. The in-memory map stays as a cache.
    pub async fn attach_durable(
        &self,
        repository: Arc<dyn ProactiveCandidateRepository>,
        scope: ProactiveScope,
    ) -> Result<(), String> {
        if !scope.is_usable() {
            return Err("proactive owner/workspace scope is not resolved".to_string());
        }
        *self.durable.write().await = Some(DurableInbox { repository, scope });
        Ok(())
    }

    pub async fn durable_scope(&self) -> Option<ProactiveScope> {
        self.durable
            .read()
            .await
            .as_ref()
            .map(|durable| durable.scope.clone())
    }

    /// The owner-scoped repository and scope when a durable authority is
    /// attached. The engine uses it to close the loop from an accepted
    /// candidate to the board card it was dispatched to.
    pub async fn durable_authority(
        &self,
    ) -> Option<(Arc<dyn ProactiveCandidateRepository>, ProactiveScope)> {
        self.durable
            .read()
            .await
            .as_ref()
            .map(|durable| (Arc::clone(&durable.repository), durable.scope.clone()))
    }

    async fn remember(&self, cards: &[SuggestionCard]) {
        let mut cache = self.cards.write().await;
        for card in cards {
            cache.insert(card.id.clone(), card.clone());
        }
    }

    async fn durable_read_pending(
        &self,
        durable: &DurableInbox,
    ) -> Result<Vec<SuggestionCard>, String> {
        let candidates = durable
            .repository
            .list(
                durable.scope.owner_id(),
                Some("proposed"),
                None,
                DURABLE_READ_LIMIT,
            )
            .await
            .map_err(|error| error.to_string())?;
        let mut cards: Vec<SuggestionCard> = candidates
            .into_iter()
            .map(card_from_candidate)
            .filter(|card| card.status == SuggestionStatus::Pending)
            .collect();
        cards.sort_by(|a, b| {
            b.priority
                .partial_cmp(&a.priority)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.created_at.cmp(&b.created_at))
        });
        self.remember(&cards).await;
        Ok(cards)
    }

    /// Record a card. With a durable authority attached the signal is upserted
    /// there first; the returned card carries the durable id so the UI, the
    /// dispatcher and a later restart all address the same suggestion.
    pub async fn push(&self, card: SuggestionCard) -> Result<PushOutcome, String> {
        let durable = self.durable.read().await.clone();
        let Some(durable) = durable else {
            self.cards
                .write()
                .await
                .insert(card.id.clone(), card.clone());
            return Ok(PushOutcome::Stored {
                card: Box::new(card),
                deduplicated: false,
            });
        };
        let input = card_to_input(&durable.scope, &card)?;
        let upsert = durable
            .repository
            .upsert(&input)
            .await
            .map_err(|error| error.to_string())?;
        if upsert.suppressed {
            self.cards.write().await.remove(&card.id);
            return Ok(PushOutcome::Suppressed);
        }
        let Some(candidate) = upsert.candidate else {
            return Ok(PushOutcome::Suppressed);
        };
        let durable_card = card_from_candidate(candidate);
        let mut cache = self.cards.write().await;
        if durable_card.id != card.id {
            cache.remove(&card.id);
        }
        cache.insert(durable_card.id.clone(), durable_card.clone());
        Ok(PushOutcome::Stored {
            card: Box::new(durable_card),
            deduplicated: upsert.deduplicated,
        })
    }

    pub async fn approve(&self, id: &str) -> Result<SuggestionCard, String> {
        self.decide(id, SuggestionStatus::Approved)
            .await?
            .ok_or_else(|| format!("Card {id} not found"))
    }

    pub async fn reject(&self, id: &str) -> Result<(), String> {
        self.decide(id, SuggestionStatus::Rejected)
            .await?
            .map(|_| ())
            .ok_or_else(|| format!("Card {id} not found"))
    }

    pub async fn snooze(&self, id: &str, until: DateTime<Utc>) -> Result<(), String> {
        self.decide_until(id, SuggestionStatus::Snoozed, Some(until))
            .await?
            .map(|_| ())
            .ok_or_else(|| format!("Card {id} not found"))
    }

    pub async fn list_pending(&self) -> Vec<SuggestionCard> {
        let durable = self.durable.read().await.clone();
        if let Some(durable) = durable {
            match self.durable_read_pending(&durable).await {
                Ok(cards) => return cards,
                Err(error) => tracing::warn!(
                    %error,
                    "proactive repository read failed; serving the in-memory cache"
                ),
            }
        }
        let map = self.cards.read().await;
        let now = Utc::now();
        let mut cards: Vec<SuggestionCard> = map
            .values()
            .filter(|c| {
                if c.status == SuggestionStatus::Pending {
                    return c.expires_at.map(|expires| now <= expires).unwrap_or(true);
                }
                if c.status == SuggestionStatus::Snoozed {
                    if let Some(until) = c.snoozed_until {
                        return now >= until;
                    }
                }
                false
            })
            .cloned()
            .collect();
        cards.sort_by(|a, b| {
            b.priority
                .partial_cmp(&a.priority)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        cards
    }

    /// Signatures that must not produce a second suggestion. With a durable
    /// authority this is read from the repository, so it survives a restart.
    pub async fn pending_signatures(&self) -> Vec<String> {
        let durable = self.durable.read().await.clone();
        if let Some(durable) = durable {
            let mut signatures = Vec::new();
            let mut failed = false;
            for status in ["proposed", "snoozed"] {
                match durable
                    .repository
                    .list(
                        durable.scope.owner_id(),
                        Some(status),
                        None,
                        DURABLE_READ_LIMIT,
                    )
                    .await
                {
                    Ok(candidates) => signatures.extend(
                        candidates
                            .into_iter()
                            .map(|candidate| candidate.dedup_key)
                            .filter(|key| !key.trim().is_empty()),
                    ),
                    Err(error) => {
                        failed = true;
                        tracing::warn!(
                            %error,
                            "proactive dedup read failed; falling back to the in-memory cache"
                        );
                        break;
                    }
                }
            }
            if !failed {
                signatures.sort();
                signatures.dedup();
                return signatures;
            }
        }
        let map = self.cards.read().await;
        map.values()
            .filter(|card| {
                matches!(
                    card.status,
                    SuggestionStatus::Pending | SuggestionStatus::Snoozed
                )
            })
            .map(|card| card.source_event_id.clone())
            .collect()
    }

    /// Remove and return the pending card for a signal signature. The durable
    /// record is untouched: the repository owns it and its expiry event.
    pub async fn expire_signature(&self, signature: &str) -> Option<SuggestionCard> {
        let mut cards = self.cards.write().await;
        let id = cards
            .values()
            .find(|card| {
                card.status == SuggestionStatus::Pending && card.source_event_id == signature
            })
            .map(|card| card.id.clone())?;
        cards.remove(&id)
    }

    pub async fn list_all(&self) -> Vec<SuggestionCard> {
        let durable = self.durable.read().await.clone();
        if let Some(durable) = durable {
            match durable
                .repository
                .list(durable.scope.owner_id(), None, None, DURABLE_READ_LIMIT)
                .await
            {
                Ok(candidates) => {
                    let mut cards: Vec<SuggestionCard> =
                        candidates.into_iter().map(card_from_candidate).collect();
                    cards.sort_by_key(|card| std::cmp::Reverse(card.created_at));
                    self.remember(&cards).await;
                    return cards;
                }
                Err(error) => tracing::warn!(
                    %error,
                    "proactive repository read failed; serving the in-memory cache"
                ),
            }
        }
        let mut cards: Vec<SuggestionCard> = self.cards.read().await.values().cloned().collect();
        cards.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        cards
    }

    pub async fn prune_expired(&self, now: DateTime<Utc>) -> usize {
        let mut map = self.cards.write().await;
        let before = map.len();
        map.retain(|_, card| match card.expires_at {
            Some(expires) if card.status == SuggestionStatus::Pending => now <= expires,
            _ => true,
        });
        // Decided/snoozed cards are never re-emitted, so they used to live for
        // the whole process lifetime. Evict oldest terminal cards first, then
        // (only if a burst still exceeds the cap) oldest pending cards.
        if map.len() > MAX_RETAINED_CARDS {
            let mut excess = map.len() - MAX_RETAINED_CARDS;
            let mut terminal: Vec<(DateTime<Utc>, String)> = map
                .values()
                .filter(|card| card.status != SuggestionStatus::Pending)
                .map(|card| (card.created_at, card.id.clone()))
                .collect();
            terminal.sort_by_key(|(created_at, _)| *created_at);
            for (_, id) in terminal {
                if excess == 0 {
                    break;
                }
                map.remove(&id);
                excess -= 1;
            }
            if excess > 0 {
                let mut pending: Vec<(DateTime<Utc>, String)> = map
                    .values()
                    .filter(|card| card.status == SuggestionStatus::Pending)
                    .map(|card| (card.created_at, card.id.clone()))
                    .collect();
                pending.sort_by_key(|(created_at, _)| *created_at);
                for (_, id) in pending.into_iter().take(excess) {
                    map.remove(&id);
                }
            }
        }
        before - map.len()
    }

    pub async fn pending_count(&self) -> usize {
        self.list_pending().await.len()
    }

    pub async fn decide(
        &self,
        id: &str,
        status: SuggestionStatus,
    ) -> Result<Option<SuggestionCard>, String> {
        self.decide_until(id, status, None).await
    }

    /// Apply a decision. The durable repository is the authority when it is
    /// attached: the state transition, its audit event and the learning
    /// outcome are all recorded there before the cache is updated.
    pub async fn decide_until(
        &self,
        id: &str,
        status: SuggestionStatus,
        snoozed_until: Option<DateTime<Utc>>,
    ) -> Result<Option<SuggestionCard>, String> {
        let durable = self.durable.read().await.clone();
        let Some(durable) = durable else {
            let mut map = self.cards.write().await;
            let card = map
                .get_mut(id)
                .ok_or_else(|| format!("Card {id} not found"))?;
            card.status = status;
            if status == SuggestionStatus::Snoozed {
                card.snoozed_until = snoozed_until;
            }
            return Ok(Some(card.clone()));
        };
        let decision = decision_for_status(status)
            .ok_or_else(|| "a pending card is not a decision".to_string())?;
        let until = match (decision, snoozed_until) {
            (phoenix_storage_surrealdb::ProactiveCandidateDecision::Snooze, None) => {
                Some(Utc::now() + chrono::Duration::hours(1))
            }
            (_, until) => until,
        };
        let until_text = until.map(|time| time.to_rfc3339());
        let reason = match status {
            SuggestionStatus::Rejected => Some("rejected from the proactive inbox"),
            SuggestionStatus::Ignored => Some("ignored from the proactive inbox"),
            _ => None,
        };
        // A repeated click (or a retried request) must not fail the state
        // machine or create a second decision event.
        if let Some(current) = durable
            .repository
            .get(durable.scope.owner_id(), id)
            .await
            .map_err(|error| error.to_string())?
        {
            if current.status == crate::authority::target_status(decision) {
                let card = card_from_candidate(current);
                self.cards
                    .write()
                    .await
                    .insert(card.id.clone(), card.clone());
                return Ok(Some(card));
            }
        }
        let candidate = durable
            .repository
            .decide(
                durable.scope.owner_id(),
                id,
                decision,
                reason,
                until_text.as_deref(),
            )
            .await
            .map_err(|error| error.to_string())?;
        let Some(candidate) = candidate else {
            self.cards.write().await.remove(id);
            return Ok(None);
        };
        if let Some(outcome) =
            outcome_for_decision(decision, reason, Some(durable.scope.workspace_id()))
        {
            if let Err(error) = durable
                .repository
                .record_outcome(durable.scope.owner_id(), id, &outcome)
                .await
            {
                tracing::warn!(%error, candidate_id = id, "proactive outcome could not be recorded");
            }
        }
        let card = card_from_candidate(candidate);
        self.cards
            .write()
            .await
            .insert(card.id.clone(), card.clone());
        Ok(Some(card))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, signature: &str, expires_at: Option<DateTime<Utc>>) -> SuggestionCard {
        SuggestionCard {
            id: id.to_string(),
            title: "Candidate".to_string(),
            description: String::new(),
            source_event_id: signature.to_string(),
            project_id: None,
            recommended_action: String::new(),
            autonomy_level: AutonomyLevel::L1Inform,
            confidence: 0.5,
            status: SuggestionStatus::Pending,
            created_at: Utc::now(),
            snoozed_until: None,
            priority: 0.0,
            score_version: 1,
            rationale: String::new(),
            evidence: Vec::new(),
            expires_at,
            signal_kind: None,
            shadow: false,
            policy_version: 1,
        }
    }

    #[tokio::test]
    async fn expire_signature_removes_only_the_pending_card_for_that_signal() {
        let inbox = SuggestionInbox::new();
        inbox
            .push(card("pending", "sig-expire", None))
            .await
            .expect("memory push");
        let mut decided = card("decided", "sig-expire", None);
        decided.status = SuggestionStatus::Executed;
        inbox.push(decided).await.expect("memory push");

        let expired = inbox
            .expire_signature("sig-expire")
            .await
            .expect("the pending card expires");
        assert_eq!(expired.id, "pending");
        assert_eq!(expired.status, SuggestionStatus::Pending);
        assert!(
            inbox.expire_signature("sig-expire").await.is_none(),
            "a decided card is not a pending expiry target"
        );
        assert_eq!(inbox.list_all().await.len(), 1);
    }

    #[tokio::test]
    async fn expired_pending_signatures_stop_deduping_future_signals() {
        let inbox = SuggestionInbox::new();
        let now = Utc::now();
        inbox
            .push(card(
                "expired",
                "old-signature",
                Some(now - chrono::Duration::seconds(1)),
            ))
            .await
            .expect("memory push");
        inbox
            .push(card(
                "live",
                "live-signature",
                Some(now + chrono::Duration::seconds(60)),
            ))
            .await
            .expect("memory push");
        assert_eq!(inbox.prune_expired(now).await, 1);
        let signatures = inbox.pending_signatures().await;
        assert_eq!(signatures, vec!["live-signature".to_string()]);
    }

    #[tokio::test]
    async fn decided_cards_cannot_grow_the_inbox_without_bound() {
        let inbox = SuggestionInbox::new();
        for i in 0..(MAX_RETAINED_CARDS + 20) {
            let mut decided = card(&format!("decided-{i}"), &format!("sig-{i}"), None);
            decided.status = SuggestionStatus::Executed;
            decided.created_at = Utc::now() + chrono::Duration::seconds(i as i64);
            inbox.push(decided).await.expect("memory push");
        }
        assert!(inbox.prune_expired(Utc::now()).await >= 20);
        assert_eq!(inbox.list_all().await.len(), MAX_RETAINED_CARDS);
    }

    async fn durable_inbox(
        repository: &Arc<crate::test_support::FakeCandidateRepository>,
        owner: &str,
    ) -> SuggestionInbox {
        let inbox = SuggestionInbox::new();
        inbox
            .attach_durable(
                repository.clone(),
                ProactiveScope::new(owner, "workspace-a"),
            )
            .await
            .expect("durable authority attaches");
        inbox
    }

    fn stored(outcome: PushOutcome) -> (SuggestionCard, bool) {
        match outcome {
            PushOutcome::Stored { card, deduplicated } => (*card, deduplicated),
            PushOutcome::Suppressed => panic!("expected a stored suggestion"),
        }
    }

    #[tokio::test]
    async fn one_signal_yields_one_suggestion_across_live_sweep_and_restart() {
        let repository = Arc::new(crate::test_support::FakeCandidateRepository::new());
        let inbox = durable_inbox(&repository, "owner-a").await;
        let signature = "run-failed:durable-1";

        let (_, deduplicated) = stored(
            inbox
                .push(card("live-1", signature, None))
                .await
                .expect("live push"),
        );
        assert!(!deduplicated, "the first sighting creates the suggestion");
        let (_, deduplicated) = stored(
            inbox
                .push(card("live-2", signature, None))
                .await
                .expect("live replay"),
        );
        assert!(
            deduplicated,
            "the second live sighting is the same suggestion"
        );
        assert_eq!(inbox.list_pending().await.len(), 1);

        // The periodic sweep feeds the same signal through the repository.
        let scope = ProactiveScope::new("owner-a", "workspace-a");
        let sweep = crate::authority::card_to_input(&scope, &card("sweep-1", signature, None))
            .expect("sweep input");
        repository
            .enqueue_signal(&sweep)
            .await
            .expect("sweep enqueue");
        assert_eq!(
            repository
                .process_pending_signals(10)
                .await
                .expect("sweep pass"),
            1
        );

        // Restart: process memory is gone, the repository is not.
        let restarted = durable_inbox(&repository, "owner-a").await;
        let (_, deduplicated) = stored(
            restarted
                .push(card("live-3", signature, None))
                .await
                .expect("post-restart push"),
        );
        assert!(deduplicated, "a restart must not duplicate the suggestion");
        assert_eq!(restarted.list_pending().await.len(), 1);
        assert_eq!(
            restarted.pending_signatures().await,
            vec![signature.to_string()]
        );
    }

    #[tokio::test]
    async fn a_suggestion_created_under_one_owner_is_invisible_to_another() {
        let repository = Arc::new(crate::test_support::FakeCandidateRepository::new());
        let owner_a = durable_inbox(&repository, "owner-a").await;
        let owner_b = durable_inbox(&repository, "owner-b").await;

        let (card_a, _) = stored(
            owner_a
                .push(card("a-1", "run-failed:same-display-name", None))
                .await
                .expect("owner A push"),
        );
        assert_eq!(owner_a.list_pending().await.len(), 1);
        assert!(owner_b.list_pending().await.is_empty());
        assert!(owner_b.pending_signatures().await.is_empty());

        let decision = owner_b
            .decide(&card_a.id, SuggestionStatus::Approved)
            .await
            .expect("owner B cannot see the card, so decide is a no-op");
        assert!(decision.is_none());
        assert_eq!(
            owner_a.list_pending().await.len(),
            1,
            "owner A's suggestion is untouched by owner B"
        );
    }

    #[tokio::test]
    async fn snooze_and_dismiss_survive_a_restart() {
        let repository = Arc::new(crate::test_support::FakeCandidateRepository::new());
        let inbox = durable_inbox(&repository, "owner-a").await;
        let (snoozed_card, _) = stored(
            inbox
                .push(card("s-1", "sig-snooze", None))
                .await
                .expect("push"),
        );
        inbox
            .snooze(&snoozed_card.id, Utc::now() + chrono::Duration::hours(1))
            .await
            .expect("snooze persists");
        let (dismissed_card, _) = stored(
            inbox
                .push(card("s-2", "sig-dismiss", None))
                .await
                .expect("push"),
        );
        inbox
            .decide(&dismissed_card.id, SuggestionStatus::Rejected)
            .await
            .expect("dismiss persists");
        assert!(inbox.list_pending().await.is_empty());

        let restarted = durable_inbox(&repository, "owner-a").await;
        assert!(restarted.list_pending().await.is_empty());
        let all = restarted.list_all().await;
        assert!(all
            .iter()
            .any(|card| card.id == snoozed_card.id && card.status == SuggestionStatus::Snoozed));
        assert!(all
            .iter()
            .any(|card| card.id == dismissed_card.id && card.status == SuggestionStatus::Rejected));

        // Replaying a dismissed signal addresses the same durable candidate;
        // the engine skips dispatch on a deduplicated push, so it cannot
        // become a second interruption.
        let (replayed, deduplicated) = stored(
            restarted
                .push(card("s-3", "sig-dismiss", None))
                .await
                .expect("replay"),
        );
        assert!(deduplicated);
        assert_eq!(replayed.id, dismissed_card.id);
        assert!(restarted.list_pending().await.is_empty());
    }
}
