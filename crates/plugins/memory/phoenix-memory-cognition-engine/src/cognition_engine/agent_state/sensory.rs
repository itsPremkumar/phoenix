use std::collections::VecDeque;

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{CognitionResult, SensoryEntry};

#[derive(Debug, Clone)]
pub struct SensoryBuffer {
    entries: VecDeque<SensoryEntry>,
    capacity: usize,
    dropped: i64,
}

const ATTENTION_HALF_LIFE_MS: f64 = 30_000.0;

impl SensoryBuffer {
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::with_capacity(capacity.max(1)),
            capacity: capacity.max(1),
            dropped: 0,
        }
    }

    pub fn push(&mut self, text: &str, modality: &str, source: &str, now_ms: i64, attention: f32) {
        if self.entries.len() >= self.capacity {
            self.entries.pop_front();
            self.dropped += 1;
        }
        self.entries.push_back(SensoryEntry {
            text: text.to_string(),
            modality: modality.to_string(),
            source: source.to_string(),
            received_at_ms: now_ms,
            attention: attention.clamp(0.0, 1.0),
        });
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn dropped(&self) -> i64 {
        self.dropped
    }

    pub fn attend(&self, query_terms: &[String], top_k: usize, now_ms: i64) -> Vec<SensoryEntry> {
        let terms: Vec<&str> = query_terms
            .iter()
            .map(|term| term.as_str())
            .filter(|term| !term.is_empty())
            .collect();
        let mut scored: Vec<(f64, &SensoryEntry)> = self
            .entries
            .iter()
            .map(|entry| {
                let lower = entry.text.to_lowercase();
                let hits = terms.iter().filter(|term| lower.contains(*term)).count();
                let overlap = if terms.is_empty() {
                    0.0
                } else {
                    hits as f64 / terms.len() as f64
                };
                let age = (now_ms - entry.received_at_ms).max(0) as f64;
                let recency = 0.5f64.powf(age / ATTENTION_HALF_LIFE_MS);
                let score = 0.6 * overlap + 0.3 * recency + 0.1 * entry.attention as f64;
                (score, entry)
            })
            .collect();
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        scored
            .into_iter()
            .take(top_k)
            .map(|(_, entry)| entry.clone())
            .collect()
    }

    pub fn promote(
        &mut self,
        query_terms: &[String],
        top_k: usize,
        now_ms: i64,
    ) -> Vec<SensoryEntry> {
        let promoted = self.attend(query_terms, top_k, now_ms);
        let promoted_ms: std::collections::HashSet<i64> =
            promoted.iter().map(|entry| entry.received_at_ms).collect();
        self.entries
            .retain(|entry| !promoted_ms.contains(&entry.received_at_ms));
        promoted
    }

    pub async fn snapshot(
        &self,
        repo: &CognitionRepo,
        owner_id: &str,
        agent_id: &str,
    ) -> CognitionResult<()> {
        let entries: Vec<SensoryEntry> = self.entries.iter().cloned().collect();
        repo.save_sensory_snapshot(owner_id, agent_id, &entries, self.dropped)
            .await
    }
}

pub fn render(entries: &[SensoryEntry], budget_bytes: usize) -> String {
    let mut out = String::new();
    let mut used = 0usize;
    for entry in entries {
        let text = entry.text.trim();
        if used + text.len() > budget_bytes {
            break;
        }
        used += text.len();
        out.push_str(&format!("[{}] {}\n", entry.modality, text));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_drops_the_oldest_entry_when_full() {
        let mut buffer = SensoryBuffer::new(2);
        buffer.push("one", "text", "s", 1_000, 0.5);
        buffer.push("two", "text", "s", 2_000, 0.5);
        buffer.push("three", "text", "s", 3_000, 0.5);
        assert_eq!(buffer.len(), 2);
        assert_eq!(buffer.dropped(), 1);
        let texts: Vec<&str> = buffer.entries.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, vec!["two", "three"]);
    }

    #[test]
    fn attend_prefers_term_overlap_and_recency() {
        let mut buffer = SensoryBuffer::new(8);
        let now = 100_000;
        buffer.push(
            "rocksdb compaction finished",
            "tool_output",
            "t",
            now - 60_000,
            0.2,
        );
        buffer.push("unrelated chatter", "system", "s", now - 1_000, 0.5);
        buffer.push(
            "rocksdb write amp noted",
            "tool_output",
            "t",
            now - 2_000,
            0.5,
        );
        let hits = buffer.attend(&["rocksdb".to_string()], 2, now);
        assert_eq!(hits.len(), 2);
        assert!(
            hits[0].text.contains("write amp"),
            "recent matching entry first"
        );
        assert!(hits.iter().all(|e| e.text.contains("rocksdb")));
    }

    #[test]
    fn old_entries_lose_to_fresh_ones_without_terms() {
        let mut buffer = SensoryBuffer::new(8);
        let now = 1_000_000;
        buffer.push("stale", "text", "s", now - 120_000, 0.5);
        buffer.push("fresh", "text", "s", now - 1_000, 0.5);
        let hits = buffer.attend(&[], 1, now);
        assert_eq!(hits[0].text, "fresh");
    }

    #[test]
    fn promote_removes_what_it_returns() {
        let mut buffer = SensoryBuffer::new(8);
        let now = 10_000;
        buffer.push("target alpha", "text", "s", now - 100, 0.9);
        buffer.push("noise", "text", "s", now - 50, 0.1);
        let promoted = buffer.promote(&["alpha".to_string()], 1, now);
        assert_eq!(promoted.len(), 1);
        assert_eq!(promoted[0].text, "target alpha");
        assert_eq!(buffer.len(), 1);
        assert_eq!(buffer.entries[0].text, "noise");
    }

    #[test]
    fn render_fits_the_budget() {
        let entries = vec![
            SensoryEntry {
                text: "short".into(),
                modality: "text".into(),
                received_at_ms: 0,
                attention: 0.5,
                source: "s".into(),
            },
            SensoryEntry {
                text: "longer entry".into(),
                modality: "text".into(),
                received_at_ms: 1,
                attention: 0.5,
                source: "s".into(),
            },
        ];
        let text = render(&entries, 10);
        assert!(text.contains("short"));
        assert!(!text.contains("longer"));
    }
}
