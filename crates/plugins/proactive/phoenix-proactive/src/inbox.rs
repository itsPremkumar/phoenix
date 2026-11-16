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

    pub async fn push(&self, card: SuggestionCard) {
        let mut map = self.cards.write().await;
        map.insert(card.id.clone(), card);
    }

    pub async fn approve(&self, id: &str) -> Result<SuggestionCard, String> {
        let mut map = self.cards.write().await;
        let card = map
            .get_mut(id)
            .ok_or_else(|| format!("Card {id} not found"))?;
        card.status = SuggestionStatus::Approved;
        Ok(card.clone())
    }

    pub async fn reject(&self, id: &str) -> Result<(), String> {
        let mut map = self.cards.write().await;
        let card = map
            .get_mut(id)
            .ok_or_else(|| format!("Card {id} not found"))?;
        card.status = SuggestionStatus::Rejected;
        Ok(())
    }

    pub async fn snooze(&self, id: &str, until: DateTime<Utc>) -> Result<(), String> {
        let mut map = self.cards.write().await;
        let card = map
            .get_mut(id)
            .ok_or_else(|| format!("Card {id} not found"))?;
        card.status = SuggestionStatus::Snoozed;
        card.snoozed_until = Some(until);
        Ok(())
    }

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

    pub async fn pending_signatures(&self) -> Vec<String> {
        let map = self.cards.read().await;
        map.values()
            .filter(|card| card.status == SuggestionStatus::Pending)
            .map(|card| card.source_event_id.clone())
            .collect()
    }

    pub async fn list_all(&self) -> Vec<SuggestionCard> {
        let mut cards: Vec<SuggestionCard> = self.cards.read().await.values().cloned().collect();
        cards.sort_by_key(|card| std::cmp::Reverse(card.created_at));
        cards
    }

    pub async fn prune_expired(&self, now: DateTime<Utc>) -> usize {
        let mut map = self.cards.write().await;
        let before = map.len();
        map.retain(|_, card| match card.expires_at {
            Some(expires) if card.status == SuggestionStatus::Pending => now <= expires,
            _ => true,
        });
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
