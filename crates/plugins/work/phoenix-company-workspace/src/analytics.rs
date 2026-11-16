use std::collections::BTreeMap;

use phoenix_kanban::{BoardMetrics, CardStatus, KanbanBoard};
use serde::{Deserialize, Serialize};

use crate::Bot;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotWorkload {
    pub bot_id: String,
    pub name: String,
    pub active_cards: usize,
    pub capacity: usize,
    pub percent: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyAnalytics {
    pub board: BoardMetrics,
    pub cards_done: usize,
    pub average_cycle_hours: f64,
    pub wip_breaches: Vec<String>,
    pub automation_runs: usize,
    pub workload: Vec<BotWorkload>,
    pub balance: f64,
}

pub fn analyze(
    board: &KanbanBoard,
    bots: &[Bot],
    wip_limits: &BTreeMap<String, usize>,
    automation_runs: usize,
) -> CompanyAnalytics {
    let metrics = board.metrics();
    let done: Vec<&phoenix_kanban::KanbanCard> = board
        .cards
        .iter()
        .filter(|card| card.status == CardStatus::Done)
        .collect();
    let average_cycle_hours = if done.is_empty() {
        0.0
    } else {
        let total: f64 = done
            .iter()
            .map(|card| {
                let delta = card.updated_at.signed_duration_since(card.created_at);
                delta.num_minutes() as f64 / 60.0
            })
            .sum();
        total / done.len() as f64
    };

    let mut wip_breaches = Vec::new();
    for (column, limit) in wip_limits {
        let count = board
            .cards
            .iter()
            .filter(|card| card.status.as_str() == column && card.status != CardStatus::Done)
            .count();
        if count > *limit {
            wip_breaches.push(column.clone());
        }
    }

    let workload: Vec<BotWorkload> = bots
        .iter()
        .map(|bot| BotWorkload {
            bot_id: bot.id.clone(),
            name: bot.name.clone(),
            active_cards: bot.active_cards,
            capacity: crate::BOT_CAPACITY,
            percent: bot.workload_percent,
        })
        .collect();
    let balance = if workload.is_empty() {
        1.0
    } else {
        let mean = workload
            .iter()
            .map(|entry| entry.active_cards as f64)
            .sum::<f64>()
            / workload.len() as f64;
        if mean == 0.0 {
            1.0
        } else {
            let variance = workload
                .iter()
                .map(|entry| {
                    let delta = entry.active_cards as f64 - mean;
                    delta * delta
                })
                .sum::<f64>()
                / workload.len() as f64;
            (1.0 - variance.sqrt() / mean).clamp(0.0, 1.0)
        }
    };

    CompanyAnalytics {
        cards_done: metrics.done_cards,
        board: metrics,
        average_cycle_hours,
        wip_breaches,
        automation_runs,
        workload,
        balance,
    }
}
