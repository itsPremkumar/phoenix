//! Company analytics.
//!
//! Read-only measurements over one company: throughput, cycle time, workload
//! balance and WIP pressure. Everything is derived from the board, the roster
//! and the automation counter, so no separate fact store is introduced.

use std::collections::BTreeMap;

use phoenix_kanban::{BoardMetrics, CardStatus, KanbanBoard};
use serde::{Deserialize, Serialize};

use crate::Bot;

/// One bot's load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotWorkload {
    /// Bot id.
    pub bot_id: String,
    /// Name.
    pub name: String,
    /// Cards currently assigned.
    pub active_cards: usize,
    /// The capacity used for the percentage.
    pub capacity: usize,
    /// Active over capacity, 0..=100.
    pub percent: u8,
}

/// Measurements for one company at one moment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyAnalytics {
    /// Board metrics.
    pub board: BoardMetrics,
    /// Cards completed.
    pub cards_done: usize,
    /// Average hours from creation to last update for done cards.
    pub average_cycle_hours: f64,
    /// Columns currently over their WIP limit.
    pub wip_breaches: Vec<String>,
    /// Automation actions applied since the workspace started.
    pub automation_runs: usize,
    /// Load per bot.
    pub workload: Vec<BotWorkload>,
    /// 0..=1 evenness of load; 1 means every bot carries the same.
    pub balance: f64,
}

/// Compute the measurements.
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
