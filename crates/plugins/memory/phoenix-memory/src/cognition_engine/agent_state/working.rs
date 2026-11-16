use surrealdb::types::SurrealValue;

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{CognitionError, CognitionResult, WorkingEntry};

pub fn estimate_tokens(text: &str) -> i64 {
    (text.len() as i64) / 4 + 1
}

#[derive(Debug, Clone, Default)]
pub struct WorkingSet {
    pub agent_id: String,
    pub task_id: String,
    pub pages: Vec<Vec<WorkingEntry>>,
    pub pinned_tokens: i64,
}

impl WorkingSet {
    pub fn new(agent_id: &str, task_id: &str) -> Self {
        Self {
            agent_id: agent_id.to_string(),
            task_id: task_id.to_string(),
            pages: vec![Vec::new()],
            pinned_tokens: 0,
        }
    }

    pub fn push(
        &mut self,
        key: &str,
        text: &str,
        pinned: bool,
        budget_bytes: usize,
    ) -> Vec<WorkingEntry> {
        let entry = WorkingEntry {
            key: key.to_string(),
            text: text.to_string(),
            token_estimate: estimate_tokens(text),
            pinned,
        };
        if pinned {
            self.pinned_tokens += entry.token_estimate;
        }
        self.pages
            .last_mut()
            .expect("the set always has a page")
            .push(entry);
        let mut evicted = Vec::new();
        while self.estimate_bytes() > budget_bytes as i64 {
            let victim = self
                .pages
                .iter()
                .enumerate()
                .flat_map(|(page_no, page)| page.iter().enumerate().map(move |(i, _)| (page_no, i)))
                .find(|&(page_no, i)| !self.pages[page_no][i].pinned);
            match victim {
                Some((page_no, i)) => {
                    let removed = self.pages[page_no].remove(i);
                    if self.pages[page_no].is_empty() && self.pages.len() > 1 {
                        self.pages.remove(page_no);
                    }
                    evicted.push(removed);
                }
                None => break,
            }
        }
        evicted
    }

    fn estimate_bytes(&self) -> i64 {
        self.total_tokens() * 4
    }

    pub fn total_tokens(&self) -> i64 {
        self.pages
            .iter()
            .flat_map(|page| page.iter())
            .map(|entry| entry.token_estimate)
            .sum()
    }

    pub fn render(&self, budget_bytes: usize) -> String {
        let lines: Vec<String> = self
            .pages
            .iter()
            .flat_map(|page| page.iter())
            .map(|entry| {
                format!(
                    "- [{}] {}: {}",
                    if entry.pinned { "pinned" } else { "note" },
                    entry.key,
                    entry.text.trim()
                )
            })
            .collect();
        let mut out = String::new();
        for line in lines {
            if out.len() + line.len() + 1 > budget_bytes {
                break;
            }
            out.push_str(&line);
            out.push('\n');
        }
        out
    }
}

pub async fn save(repo: &CognitionRepo, owner_id: &str, set: &WorkingSet) -> CognitionResult<()> {
    for (page_no, page) in set.pages.iter().enumerate() {
        if page.is_empty() {
            continue;
        }
        let pinned = page.iter().all(|entry| entry.pinned);
        let tokens: i64 = page.iter().map(|entry| entry.token_estimate).sum();
        repo.save_working_page(
            owner_id,
            &set.agent_id,
            &set.task_id,
            page_no as i64,
            page,
            tokens,
            pinned,
        )
        .await?;
    }
    Ok(())
}

pub async fn load(
    repo: &CognitionRepo,
    owner_id: &str,
    agent_id: &str,
    task_id: &str,
    max_pages: usize,
) -> CognitionResult<WorkingSet> {
    #[derive(SurrealValue, serde::Deserialize)]
    struct Row {
        page_no: i64,
        entries: Vec<WorkingEntry>,
        #[allow(dead_code)]
        pinned: bool,
        #[allow(dead_code)]
        token_estimate: i64,
    }
    let rows: Vec<Row> = repo
        .engine()
        .query_with(
            "SELECT page_no, entries, pinned, token_estimate FROM memory_working_page \
             WHERE owner_id = $owner AND agent_id = $agent AND task_id = $task \
             ORDER BY page_no ASC LIMIT $max;",
            vec![
                (
                    "owner",
                    phoenix_storage_surrealdb::engine::value(owner_id.to_string()),
                ),
                (
                    "agent",
                    phoenix_storage_surrealdb::engine::value(agent_id.to_string()),
                ),
                (
                    "task",
                    phoenix_storage_surrealdb::engine::value(task_id.to_string()),
                ),
                (
                    "max",
                    phoenix_storage_surrealdb::engine::value(max_pages as u32),
                ),
            ],
        )
        .await
        .map_err(|error| CognitionError::Storage(error.to_string()))?;
    let mut set = WorkingSet::new(agent_id, task_id);
    set.pages.clear();
    for row in rows {
        set.pinned_tokens += row
            .entries
            .iter()
            .filter(|entry| entry.pinned)
            .map(|entry| entry.token_estimate)
            .sum::<i64>();
        set.pages.push(row.entries);
    }
    if set.pages.is_empty() {
        set.pages.push(Vec::new());
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_tokens_is_roughly_four_bytes() {
        assert_eq!(estimate_tokens(""), 1);
        assert_eq!(estimate_tokens("abcd"), 2);
        assert_eq!(estimate_tokens("a".repeat(400).as_str()), 101);
    }

    #[test]
    fn push_evicts_oldest_unpinned_when_over_budget() {
        let mut set = WorkingSet::new("agent", "task");
        let evicted = set.push("first", &"x".repeat(400), false, 1024);
        assert!(evicted.is_empty());
        let evicted = set.push("second", &"y".repeat(400), false, 1024);
        assert!(evicted.is_empty());
        let evicted = set.push("third", &"z".repeat(400), false, 1024);
        assert_eq!(evicted.len(), 1);
        assert_eq!(evicted[0].key, "first");
        let keys: Vec<&str> = set
            .pages
            .iter()
            .flat_map(|p| p.iter())
            .map(|e| e.key.as_str())
            .collect();
        assert_eq!(keys, vec!["second", "third"]);
    }

    #[test]
    fn pinned_entries_survive_the_budget() {
        let mut set = WorkingSet::new("agent", "task");
        set.push("invariant", "never delete the migration", true, 128);
        let evicted = set.push("noise", &"n".repeat(400), false, 128);
        let keys: Vec<&str> = set
            .pages
            .iter()
            .flat_map(|p| p.iter())
            .map(|e| e.key.as_str())
            .collect();
        assert!(keys.contains(&"invariant"));
        assert!(set.pinned_tokens > 0);
        assert!(!evicted.iter().any(|e| e.key == "invariant"));
    }

    #[test]
    fn render_marks_pins_and_fits_the_budget() {
        let mut set = WorkingSet::new("agent", "task");
        set.push("pin", "hold this", true, 4096);
        set.push("note", &"body ", false, 4096);
        let text = set.render(4096);
        assert!(text.contains("- [pinned] pin: hold this"));
        assert!(text.contains("- [note] note: body"));
        let trimmed = set.render(20);
        assert!(trimmed.len() <= 20);
    }

    #[test]
    fn total_tokens_sums_across_pages() {
        let mut set = WorkingSet::new("agent", "task");
        set.push("a", "12345678", false, 1_000_000);
        set.pages.push(Vec::new());
        set.push("b", "12345678", false, 1_000_000);
        assert_eq!(set.total_tokens(), 6);
    }
}
