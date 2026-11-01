//! Proactive Suggestion Inbox.
//!
//! Provides the operational interface for the user to review, approve,
//! dismiss, snooze, or convert recommendations into durable background tasks.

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
        let card = map.get_mut(id).ok_or_else(|| format!("Card {id} not found"))?;
        card.status = SuggestionStatus::Approved;
        Ok(card.clone())
    }

    /// User rejects the suggestion.
    pub async fn reject(&self, id: &str) -> Result<(), String> {
        let mut map = self.cards.write().await;
        let card = map.get_mut(id).ok_or_else(|| format!("Card {id} not found"))?;
        card.status = SuggestionStatus::Rejected;
        Ok(())
    }

    /// User snoozes the suggestion for a given duration.
    pub async fn snooze(&self, id: &str, until: DateTime<Utc>) -> Result<(), String> {
        let mut map = self.cards.write().await;
        let card = map.get_mut(id).ok_or_else(|| format!("Card {id} not found"))?;
        card.status = SuggestionStatus::Snoozed;
        card.snoozed_until = Some(until);
        Ok(())
    }

    /// Lists active pending suggestions that are not currently snoozed.
    pub async fn list_pending(&self) -> Vec<SuggestionCard> {
        let map = self.cards.read().await;
        let now = Utc::now();
        map.values()
            .filter(|c| {
                if c.status == SuggestionStatus::Pending {
                    return true;
                }
                if c.status == SuggestionStatus::Snoozed {
                    if let Some(until) = c.snoozed_until {
                        return now >= until;
                    }
                }
                false
            })
            .cloned()
            .collect()
    }
}
