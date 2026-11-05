//! Kanban Board domain aggregate.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::card::{CardStatus, KanbanCard};
use super::column::{default_columns, KanbanColumn};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardMetrics {
    pub total_cards: usize,
    pub done_cards: usize,
    pub in_progress_cards: usize,
    pub blocked_cards: usize,
    pub review_cards: usize,
    pub completion_ratio: f64,
    pub by_column: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KanbanBoard {
    pub id: String,
    pub name: String,
    pub columns: Vec<KanbanColumn>,
    pub cards: Vec<KanbanCard>,
}

impl KanbanBoard {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            columns: default_columns(),
            cards: Vec::new(),
        }
    }

    pub fn metrics(&self) -> BoardMetrics {
        let mut by_column = BTreeMap::new();
        for col in &self.columns {
            by_column.insert(col.id.clone(), 0);
        }

        let mut done = 0;
        let mut in_progress = 0;
        let mut blocked = 0;
        let mut review = 0;

        for card in &self.cards {
            let col = card.status.as_str().to_string();
            *by_column.entry(col).or_default() += 1;

            match card.status {
                CardStatus::Done => done += 1,
                CardStatus::InProgress => in_progress += 1,
                CardStatus::Blocked => blocked += 1,
                CardStatus::Review => review += 1,
                _ => {}
            }
        }

        let total = self.cards.len();
        let completion_ratio = if total == 0 {
            0.0
        } else {
            done as f64 / total as f64
        };

        BoardMetrics {
            total_cards: total,
            done_cards: done,
            in_progress_cards: in_progress,
            blocked_cards: blocked,
            review_cards: review,
            completion_ratio,
            by_column,
        }
    }
}
