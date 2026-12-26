use serde::{Deserialize, Serialize};

use super::{
    age_in_days, clamp01, now_rfc3339, shift_days, storage_error, JobResult, MemoryRecord,
    Substrate,
};

pub const SCAN_HALF_LIVES: f64 = 3.0;

pub const FORGETTING_SCAN_LIMIT: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ForgettingPolicy {
    #[serde(default = "default_half_life_days")]
    pub half_life_days: f64,
    #[serde(default = "default_salience_extension")]
    pub salience_extension: f64,
    #[serde(default = "default_min_keep")]
    pub min_keep: usize,
    #[serde(default = "default_reinforcement_window_days")]
    pub reinforcement_window_days: u32,
}

fn default_half_life_days() -> f64 {
    30.0
}

fn default_salience_extension() -> f64 {
    1.0
}

fn default_min_keep() -> usize {
    10
}

fn default_reinforcement_window_days() -> u32 {
    30
}

impl Default for ForgettingPolicy {
    fn default() -> Self {
        Self {
            half_life_days: default_half_life_days(),
            salience_extension: default_salience_extension(),
            min_keep: default_min_keep(),
            reinforcement_window_days: default_reinforcement_window_days(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForgettingAction {
    Forget,
    KeepAndRefresh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForgettingDecision {
    pub action: ForgettingAction,
    pub refresh: bool,
}

pub fn effective_half_life_days(policy: &ForgettingPolicy, salience: f64) -> f64 {
    let base = if policy.half_life_days.is_finite() && policy.half_life_days > 0.0 {
        policy.half_life_days
    } else {
        ForgettingPolicy::default().half_life_days
    };
    let extension = if policy.salience_extension.is_finite() {
        policy.salience_extension.max(0.0)
    } else {
        0.0
    };
    base * (1.0 + extension * clamp01(salience))
}

pub fn forgetting_decision(
    policy: &ForgettingPolicy,
    record: &MemoryRecord,
    now: &str,
    reinforcement: u32,
) -> ForgettingDecision {
    if reinforcement > 0 {
        return ForgettingDecision {
            action: ForgettingAction::KeepAndRefresh,
            refresh: true,
        };
    }
    let age = age_in_days(record.created_at.as_str(), now);
    let half_life = effective_half_life_days(policy, record.salience);
    if age > half_life {
        ForgettingDecision {
            action: ForgettingAction::Forget,
            refresh: false,
        }
    } else {
        ForgettingDecision {
            action: ForgettingAction::KeepAndRefresh,
            refresh: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ForgettingReport {
    #[serde(default)]
    pub candidates: usize,
    #[serde(default)]
    pub forgotten: usize,
    #[serde(default)]
    pub forgotten_ids: Vec<String>,
    #[serde(default)]
    pub kept: usize,
    #[serde(default)]
    pub min_keep_protected: usize,
}

pub async fn run_forgetting(
    substrate: &Substrate,
    owner: &str,
    policy: &ForgettingPolicy,
) -> JobResult<ForgettingReport> {
    let now = now_rfc3339();
    let scan_days = (SCAN_HALF_LIVES * effective_half_life_days(policy, 1.0))
        .ceil()
        .max(1.0) as i64;
    let cutoff = shift_days(&now, -scan_days);

    let mut candidates = substrate
        .stale(owner, &cutoff, 1, FORGETTING_SCAN_LIMIT)
        .await
        .map_err(|error| storage_error(format!("forgetter: stale scan: {error}")))?;
    retain_active_candidates(&mut candidates);

    let mut report = ForgettingReport {
        candidates: candidates.len(),
        ..ForgettingReport::default()
    };

    let mut active_total = substrate
        .active_records(&super::RecordSelector::active(owner, ""))
        .await
        .map_err(|error| storage_error(format!("forgetter: active count: {error}")))?
        .len();

    candidates.sort_by(|a, b| {
        let salience = a
            .salience
            .partial_cmp(&b.salience)
            .unwrap_or(std::cmp::Ordering::Equal);
        if salience.is_eq() {
            b.created_at.cmp(&a.created_at)
        } else {
            salience
        }
    });

    for (index, record) in candidates.iter().enumerate() {
        let reinforcement = match substrate
            .reinforcement(&record.id, policy.reinforcement_window_days)
            .await
        {
            Ok(count) => count,
            Err(error) => {
                tracing::warn!(
                    record_id = %record.id,
                    %error,
                    "forgetter: reinforcement read failed; keeping the record"
                );
                report.kept += 1;
                continue;
            }
        };
        let decision = forgetting_decision(policy, record, &now, reinforcement);
        match decision.action {
            ForgettingAction::Forget => {
                if active_total.saturating_sub(1) < policy.min_keep {
                    report.min_keep_protected += candidates.len() - index;
                    break;
                }
                let forgotten = substrate
                    .forget(&record.id)
                    .await
                    .map_err(|error| storage_error(format!("forgetter: forgetting: {error}")))?;
                if forgotten {
                    report.forgotten += 1;
                    report.forgotten_ids.push(record.id.clone());
                    active_total = active_total.saturating_sub(1);
                }
            }
            ForgettingAction::KeepAndRefresh => {
                if decision.refresh {
                    let _ = substrate.touch(&record.id).await;
                }
                report.kept += 1;
            }
        }
    }

    Ok(report)
}

fn retain_active_candidates(candidates: &mut Vec<MemoryRecord>) {
    candidates.retain(|record| record.state == super::states::ACTIVE);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::lifecycle_jobs::mock::MockSubstrate;

    const NOW: &str = "2026-03-01T00:00:00+00:00";

    fn record_created_days_ago(id: &str, days: i64, salience: f64) -> MemoryRecord {
        let created = shift_days(NOW, -days);
        let mut record = MemoryRecord {
            id: id.to_string(),
            memory_type: "semantic".to_string(),
            content: format!("record {id}"),
            summary: None,
            pillar: "experiential".to_string(),
            category: "knowledge".to_string(),
            about: Some("topic".to_string()),
            confidence: 0.6,
            trust: 0.5,
            salience,
            asserted_at: created.clone(),
            valid_from: created.clone(),
            valid_until: None,
            supersedes: None,
            state: "active".to_string(),
            workspace: "test".to_string(),
            project: "test".to_string(),
            created_at: created,
            embedding: None,
            trigger_when: None,
            success_count: 0,
            fail_count: 0,
        };
        record.workspace = "test".to_string();
        record
    }

    #[test]
    fn unreinforced_past_half_life_is_forgotten() {
        let policy = ForgettingPolicy::default();
        let record = record_created_days_ago("old", 90, 0.0);
        let decision = forgetting_decision(&policy, &record, NOW, 0);
        assert_eq!(decision.action, ForgettingAction::Forget);
    }

    #[test]
    fn reinforced_records_keep_and_refresh() {
        let policy = ForgettingPolicy::default();
        let record = record_created_days_ago("used", 365, 0.0);
        let decision = forgetting_decision(&policy, &record, NOW, 2);
        assert_eq!(decision.action, ForgettingAction::KeepAndRefresh);
        assert!(decision.refresh);
    }

    #[test]
    fn salience_extends_the_half_life() {
        let policy = ForgettingPolicy::default();
        let flat = record_created_days_ago("flat", 40, 0.0);
        assert_eq!(
            forgetting_decision(&policy, &flat, NOW, 0).action,
            ForgettingAction::Forget
        );
        let vivid = record_created_days_ago("vivid", 40, 1.0);
        assert!((effective_half_life_days(&policy, 1.0) - 60.0).abs() < 1e-9);
        assert_eq!(
            forgetting_decision(&policy, &vivid, NOW, 0).action,
            ForgettingAction::KeepAndRefresh
        );
    }

    #[test]
    fn degenerate_policies_never_mass_forget() {
        let policy = ForgettingPolicy {
            half_life_days: 0.0,
            ..ForgettingPolicy::default()
        };
        let record = record_created_days_ago("young", 1, 0.0);
        assert_eq!(
            forgetting_decision(&policy, &record, NOW, 0).action,
            ForgettingAction::KeepAndRefresh
        );
        let nan_policy = ForgettingPolicy {
            salience_extension: f64::NAN,
            ..ForgettingPolicy::default()
        };
        assert!(
            (effective_half_life_days(&nan_policy, 1.0) - policy.half_life_days.max(30.0)).abs()
                < 1e-9
        );
    }

    #[tokio::test]
    async fn the_pass_forgets_the_stale_and_keeps_the_fresh() {
        let mock = Arc::new(MockSubstrate::new());
        {
            let mut state = mock.lock();
            let ancient = record_created_days_ago("ancient_flat", 120, 0.0);
            let recent = record_created_days_ago("recent", 5, 0.0);
            state.records.push(ancient.clone());
            state.records.push(recent.clone());
            state
                .records
                .push(record_created_days_ago("anchor", 1, 0.0));
            state.stale_rows = vec![ancient, recent];
            state.reinforcement_counts.insert("recent".to_string(), 3);
        }
        let substrate: Substrate = mock.clone();
        let policy = ForgettingPolicy {
            min_keep: 0,
            ..ForgettingPolicy::default()
        };
        let report = run_forgetting(&substrate, "owner-a", &policy)
            .await
            .unwrap();

        assert_eq!(report.candidates, 2);
        assert_eq!(report.forgotten, 1);
        assert_eq!(report.forgotten_ids, vec!["ancient_flat".to_string()]);
        assert_eq!(report.kept, 1, "the reinforced row keeps");

        let state = mock.lock();
        assert_eq!(state.state_of("ancient_flat").as_deref(), Some("forgotten"));
        assert_eq!(state.state_of("recent").as_deref(), Some("active"));
        assert!(state.calls.iter().any(|call| *call == "touch:recent"));
    }

    #[tokio::test]
    async fn a_failed_reinforcement_read_never_forgets() {
        let mock = Arc::new(MockSubstrate::new());
        {
            let mut state = mock.lock();
            let ancient = record_created_days_ago("ancient_unread", 120, 0.0);
            state.records.push(ancient.clone());
            state.stale_rows = vec![ancient];
            state
                .fail_reinforcement
                .insert("ancient_unread".to_string());
        }
        let substrate: Substrate = mock.clone();
        let policy = ForgettingPolicy {
            min_keep: 0,
            ..ForgettingPolicy::default()
        };
        let report = run_forgetting(&substrate, "owner-a", &policy)
            .await
            .unwrap();

        assert_eq!(
            report.forgotten, 0,
            "an unreadable reinforcement count must never drive forgetting"
        );
        assert_eq!(report.kept, 1);
        let state = mock.lock();
        assert_eq!(state.state_of("ancient_unread").as_deref(), Some("active"));
    }

    #[tokio::test]
    async fn min_keep_protects_the_most_salient_survivors() {
        let mock = Arc::new(MockSubstrate::new());
        {
            let mut state = mock.lock();
            state.stale_rows = vec![
                record_created_days_ago("stale_low", 120, 0.0),
                record_created_days_ago("stale_mid", 120, 0.4),
                record_created_days_ago("stale_high", 120, 0.9),
            ];
            state.records.push(record_created_days_ago("fresh", 1, 0.5));
            state
                .records
                .push(record_created_days_ago("stale_low", 120, 0.0));
            state
                .records
                .push(record_created_days_ago("stale_mid", 120, 0.4));
            state
                .records
                .push(record_created_days_ago("stale_high", 120, 0.9));
        }
        let substrate: Substrate = mock.clone();
        let policy = ForgettingPolicy {
            min_keep: 3,
            ..ForgettingPolicy::default()
        };
        let report = run_forgetting(&substrate, "owner-a", &policy)
            .await
            .unwrap();

        assert_eq!(report.forgotten, 1);
        assert_eq!(report.forgotten_ids, vec!["stale_low".to_string()]);
        assert_eq!(report.min_keep_protected, 2);

        let state = mock.lock();
        assert_eq!(state.state_of("stale_low").as_deref(), Some("forgotten"));
        assert_eq!(state.state_of("stale_mid").as_deref(), Some("active"));
        assert_eq!(state.state_of("stale_high").as_deref(), Some("active"));
    }
}
