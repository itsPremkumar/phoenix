//! Working Memory & Ephemeral Scratchpad.
//!
//! Tracks active in-flight context, scratch notes, token budgets, and detects
//! when context spillover to episodic storage is necessary to avoid truncation.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScratchpadEntry {
    pub key: String,
    pub value: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkingMemory {
    pub ticket_id: String,
    pub current_goal: String,
    pub scratchpad: HashMap<String, ScratchpadEntry>,
    pub max_tokens: usize,
    pub estimated_tokens: usize,
    pub updated_at: DateTime<Utc>,
}

impl WorkingMemory {
    pub fn new(ticket_id: impl Into<String>, max_tokens: usize) -> Self {
        Self {
            ticket_id: ticket_id.into(),
            current_goal: String::new(),
            scratchpad: HashMap::new(),
            max_tokens,
            estimated_tokens: 0,
            updated_at: Utc::now(),
        }
    }

    pub fn set_goal(&mut self, goal: impl Into<String>) {
        self.current_goal = goal.into();
        self.recompute_tokens();
    }

    pub fn put_scratch(&mut self, key: impl Into<String>, value: impl Into<String>) {
        let key = key.into();
        let value = value.into();
        let entry = ScratchpadEntry {
            key: key.clone(),
            value,
            created_at: Utc::now(),
        };
        self.scratchpad.insert(key, entry);
        self.recompute_tokens();
    }

    pub fn get_scratch(&self, key: &str) -> Option<&str> {
        self.scratchpad.get(key).map(|e| e.value.as_str())
    }

    pub fn remove_scratch(&mut self, key: &str) -> Option<String> {
        let removed = self.scratchpad.remove(key).map(|e| e.value);
        self.recompute_tokens();
        removed
    }

    /// Fast heuristic token counter (approx. 4 characters per token).
    fn recompute_tokens(&mut self) {
        let mut char_count = self.current_goal.len();
        for (k, v) in &self.scratchpad {
            char_count += k.len() + v.value.len();
        }
        self.estimated_tokens = (char_count + 3) / 4;
        self.updated_at = Utc::now();
    }

    /// Checks if the active working memory is overflowing its allocated token budget.
    pub fn needs_spill(&self) -> bool {
        self.estimated_tokens >= (self.max_tokens * 85 / 100)
    }

    /// Spills oldest or least critical entries to external memory when overflow looms.
    pub fn spill_entries(&mut self, target_tokens: usize) -> Vec<(String, String)> {
        let mut evicted = Vec::new();
        while self.estimated_tokens > target_tokens && !self.scratchpad.is_empty() {
            // Find oldest entry
            let oldest_key = self
                .scratchpad
                .iter()
                .min_by_key(|(_, e)| e.created_at)
                .map(|(k, _)| k.clone());

            if let Some(key) = oldest_key {
                if let Some(entry) = self.scratchpad.remove(&key) {
                    evicted.push((key, entry.value));
                }
            } else {
                break;
            }
            self.recompute_tokens();
        }
        evicted
    }
}
