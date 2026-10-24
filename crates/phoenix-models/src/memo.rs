//! The bounded token-estimate memo.
//!
//! Ported from Hermes Agent's `agent/model_metadata_token_memo.py` and the
//! `_MSG_TOKENS_CACHE` it evicts for (MIT, © 2026 Nous Research). Token
//! estimates are recomputed constantly — per message, per compaction pass —
//! and the estimate for a given text never changes, so it is memoized.
//!
//! The upstream contract, kept here:
//!
//! * The cache is bounded, FIFO-evicting the oldest entry past the cap
//!   (4 096 rows). An eviction never changes an estimate: the next lookup
//!   recomputes the same value.
//! * Text tokens and image counts are cached separately, so a recalibrated
//!   per-image cost re-prices a message without invalidating its text row.
//! * Rows for a closed conversation are forgotten, returning memory rather
//!   than warming it forever. Hermes pins rows by object identity; Rust's
//!   ownership retires them by key, which is the same guarantee with none of
//!   the machinery.

use std::collections::VecDeque;
use std::hash::{Hash, Hasher};

/// The row cap past which the oldest entry is evicted.
pub const TOKENS_CACHE_MAX: usize = 4096;

/// One memoized estimate: the text-token count and the image count, kept
/// separate so a recalibrated per-image cost re-prices without invalidation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenEstimate {
    pub text_tokens: u64,
    pub images: u64,
}

/// A bounded FIFO memo from a content fingerprint to its estimate.
#[derive(Debug, Default)]
pub struct TokenMemo {
    entries: std::collections::HashMap<u64, TokenEstimate>,
    order: VecDeque<u64>,
    /// A text fingerprint to every row it produced, so forgetting a retired
    /// conversation's texts drops all of their image-count variants at once.
    by_text: std::collections::HashMap<u64, Vec<u64>>,
}

fn text_fingerprint(text: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

fn fingerprint(text: &str, images: u64) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text_fingerprint(text).hash(&mut hasher);
    images.hash(&mut hasher);
    hasher.finish()
}

impl TokenMemo {
    pub fn new() -> Self {
        Self::default()
    }

    /// The estimate for `(text, images)`, computing and memoizing it when
    /// absent. The estimate itself is the curated chars-per-token heuristic.
    pub fn get_or_estimate(&mut self, text: &str, images: u64) -> TokenEstimate {
        let key = fingerprint(text, images);
        if let Some(hit) = self.entries.get(&key) {
            return *hit;
        }
        let estimate = TokenEstimate {
            text_tokens: crate::metadata::estimate_tokens(text.chars().count()) as u64,
            images,
        };
        self.insert(text, key, estimate);
        estimate
    }

    fn insert(&mut self, text: &str, key: u64, estimate: TokenEstimate) {
        if self.entries.len() >= TOKENS_CACHE_MAX {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
                self.by_text.retain(|_, keys| {
                    keys.retain(|key| *key != oldest);
                    !keys.is_empty()
                });
            }
        }
        if self.entries.insert(key, estimate).is_none() {
            self.order.push_back(key);
            self.by_text
                .entry(text_fingerprint(text))
                .or_default()
                .push(key);
        }
    }

    /// Forget every row whose text was pinned by a conversation that closed.
    /// Every image-count variant of each text goes with it. Returns how many
    /// rows were dropped.
    pub fn forget(&mut self, texts: impl IntoIterator<Item = impl AsRef<str>>) -> usize {
        let mut dropped = 0;
        for text in texts {
            let text_key = text_fingerprint(text.as_ref());
            if let Some(keys) = self.by_text.remove(&text_key) {
                for key in keys {
                    if self.entries.remove(&key).is_some() {
                        dropped += 1;
                    }
                    self.order.retain(|entry| *entry != key);
                }
            }
        }
        dropped
    }

    /// How many rows the memo holds.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the memo holds nothing.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Drop every row.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.by_text.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_are_memoized_and_identical_after_eviction() {
        let mut memo = TokenMemo::new();
        let text = "a fairly long piece of conversation text".repeat(10);
        let first = memo.get_or_estimate(&text, 2);
        assert_eq!(
            first.text_tokens,
            crate::metadata::estimate_tokens(text.chars().count()) as u64
        );
        assert_eq!(first.images, 2);
        assert_eq!(memo.len(), 1);
        // A second lookup is the same value (a hit).
        assert_eq!(memo.get_or_estimate(&text, 2), first);
        assert_eq!(memo.len(), 1);
        // The image count is part of the key.
        let other = memo.get_or_estimate(&text, 3);
        assert_eq!(other.images, 3);
        assert_eq!(memo.len(), 2);
        // Forgetting the text drops both rows.
        let dropped = memo.forget([&text]);
        assert_eq!(dropped, 2);
        assert!(memo.is_empty());
        // The same estimate recomputes after the forget — eviction never
        // changes a value.
        assert_eq!(memo.get_or_estimate(&text, 2), first);
    }

    #[test]
    fn the_cap_evicts_the_oldest_row() {
        let mut memo = TokenMemo::new();
        let first = "first text".to_string();
        memo.get_or_estimate(&first, 0);
        for index in 0..TOKENS_CACHE_MAX {
            memo.get_or_estimate(&format!("message body {index}"), 0);
        }
        assert_eq!(memo.len(), TOKENS_CACHE_MAX);
        // `first` was the oldest: it is gone.
        let before = memo.len();
        memo.get_or_estimate(&first, 0);
        assert_eq!(memo.len(), before, "a re-insert replaces an evicted row");
        assert_eq!(memo.len(), TOKENS_CACHE_MAX);
    }
}
