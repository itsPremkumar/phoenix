//! Proactive Suggestion Inbox.
//!
//! Provides the operational interface for the user to review, approve,
//! dismiss, snooze, or convert recommendations into durable background tasks.

use crate::evidence::EvidenceItem;
use crate::mandate::AutonomyLevel;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionStatus {
    Pending,
    Approved,
    Rejected,
    Snoozed,
    Executed,
    /// Dismissed without a decision — the most honest signal of all.
    Ignored,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestionCard {
    pub id: String,
    pub title: String,
    pub description: String,
    pub source_event_id: String,
    pub recommended_action: String,
    pub autonomy_level: AutonomyLevel,
    pub confidence: f64,
    pub status: SuggestionStatus,
    pub created_at: DateTime<Utc>,
    pub snoozed_until: Option<DateTime<Utc>>,
    /// The arbitration priority at emission time, 0..=100.
    #[serde(default)]
    pub priority: f64,
    /// The scoring formula version behind `priority`.
    #[serde(default)]
    pub score_version: i64,
    /// Why this card exists, in one line the user can read.
    #[serde(default)]
    pub rationale: String,
    /// The evidence trail, oldest first. A card without evidence is a hunch.
    #[serde(default)]
    pub evidence: Vec<EvidenceItem>,
    /// When an unreviewed card expires and stops being pending.
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
    /// The signal kind's wire name the card came from, so feedback attributes
    /// learning to the right kind. `None` for host-created cards.
    #[serde(default)]
    pub signal_kind: Option<String>,
    /// Whether this card was recorded in shadow (`Observe`) mode and therefore
    /// must not trigger external execution or dispatching.
    #[serde(default)]
    pub shadow: bool,
    /// The policy version active when this card was created.
    #[serde(default)]
    pub policy_version: u64,
}

#[derive(Debug, Clone)]
pub struct SuggestionInbox {
    cards: Arc<RwLock<HashMap<String, SuggestionCard>>>,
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
        }
    }

    /// Submits a newly generated proactive suggestion.
    pub async fn push(&self, card: SuggestionCard) {
        let mut map = self.cards.write().await;
        map.insert(card.id.clone(), card);
    }

    /// User approves the suggestion.
    pub async fn approve(&self, id: &str) -> Result<SuggestionCard, String> {
        let mut map = self.cards.write().await;
        let card = map
            .get_mut(id)
            .ok_or_else(|| format!("Card {id} not found"))?;
        card.status = SuggestionStatus::Approved;
        Ok(card.clone())
    }

    /// User rejects the suggestion.
    pub async fn reject(&self, id: &str) -> Result<(), String> {
        let mut map = self.cards.write().await;
        let card = map
            .get_mut(id)
            .ok_or_else(|| format!("Card {id} not found"))?;
        card.status = SuggestionStatus::Rejected;
        Ok(())
    }

    /// User snoozes the suggestion for a given duration.
    pub async fn snooze(&self, id: &str, until: DateTime<Utc>) -> Result<(), String> {
        let mut map = self.cards.write().await;
        let card = map
            .get_mut(id)
            .ok_or_else(|| format!("Card {id} not found"))?;
        card.status = SuggestionStatus::Snoozed;
        card.snoozed_until = Some(until);
        Ok(())
    }

    /// Lists active pending suggestions that are not currently snoozed.
    pub async fn list_pending(&self) -> Vec<SuggestionCard> {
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

    /// The signatures of pending cards — the gate's duplicate-pending ledger.
    pub async fn pending_signatures(&self) -> Vec<String> {
        let map = self.cards.read().await;
        map.values()
            .filter(|card| card.status == SuggestionStatus::Pending)
            .map(|card| card.source_event_id.clone())
            .collect()
    }

    /// Every card regardless of status, newest first. The API listing.
    pub async fn list_all(&self) -> Vec<SuggestionCard> {
        let mut cards: Vec<SuggestionCard> = self.cards.read().await.values().cloned().collect();
        cards.sort_by_key(|card| std::cmp::Reverse(card.created_at));
        cards
    }

    /// Expire unreviewed cards past their expiry. Returns how many expired.
    pub async fn prune_expired(&self, now: DateTime<Utc>) -> usize {
        let mut map = self.cards.write().await;
        let before = map.len();
        map.retain(|_, card| match card.expires_at {
            Some(expires) if card.status == SuggestionStatus::Pending => now <= expires,
            _ => true,
        });
        before - map.len()
    }

    /// How many cards are pending right now.
    pub async fn pending_count(&self) -> usize {
        self.list_pending().await.len()
    }

    /// Record the user's decision as a status change. Returns whether the card
    /// existed. The engine folds this into learning.
    pub async fn decide(
        &self,
        id: &str,
        status: SuggestionStatus,
    ) -> Result<Option<SuggestionCard>, String> {
        let mut map = self.cards.write().await;
        match map.get_mut(id) {
            Some(card) => {
                card.status = status;
                Ok(Some(card.clone()))
            }
            None => Err(format!("Card {id} not found")),
        }
    }
}
