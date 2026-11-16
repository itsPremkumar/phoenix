use phoenix_core::Result;
use serde::{Deserialize, Serialize};

use crate::decay::{daily_decay_rate, decay_factor};
use crate::service::MemoryService;
use crate::types::MemoryType;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryHealth {
    pub scope: String,
    pub live: usize,
    pub expired: usize,
    pub superseded: usize,
    pub refuted: usize,
    pub embedded: usize,
    pub missing_from_index: usize,
    pub orphaned_index: usize,
    pub open_conflicts: usize,
    pub by_type: Vec<TypeCount>,
    pub decay: Vec<DecayProfile>,
    pub capture: Vec<CaptureProfile>,
    pub healthy: bool,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeCount {
    pub memory_type: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecayProfile {
    pub memory_type: String,
    pub count: usize,
    pub average_age_days: f64,
    pub daily_rate: f64,
    pub surviving_salience: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureProfile {
    pub source_kind: String,
    pub memory_type: String,
    pub count: usize,
    pub last_captured_at: Option<String>,
}

pub async fn report(service: &MemoryService, scope: &str) -> Result<MemoryHealth> {
    let counters = service.store().memory_health(scope).await?;
    let ages = service.store().memory_age_profile(scope).await?;
    let captures = service.store().memory_capture_profile(scope, 100).await?;
    let by_type = service.overview(scope).await?;

    let mut unknown_types = Vec::new();
    let decay: Vec<DecayProfile> = ages
        .iter()
        .filter_map(|age| {
            let Some(memory_type) = MemoryType::parse(&age.kind) else {
                unknown_types.push(age.kind.clone());
                return None;
            };
            let daily_rate = daily_decay_rate(memory_type);
            let factor = (-daily_rate * age.average_age_days).exp().clamp(0.0, 1.0);
            Some(DecayProfile {
                memory_type: age.kind.clone(),
                count: age.count,
                average_age_days: age.average_age_days,
                daily_rate,
                surviving_salience: factor,
            })
        })
        .collect();

    let mut issues = Vec::new();
    unknown_types.sort();
    unknown_types.dedup();
    if !unknown_types.is_empty() {
        issues.push(format!(
            "memory records contain unsupported type values: {}",
            unknown_types.join(", ")
        ));
    }
    if counters.missing_from_index > 0 {
        issues.push(format!(
            "{} live records are missing from the full-text index and cannot be found by keyword",
            counters.missing_from_index
        ));
    }
    if counters.orphaned_index > 0 {
        issues.push(format!(
            "{} full-text entries have no record behind them",
            counters.orphaned_index
        ));
    }
    if counters.open_conflicts > 0 {
        issues.push(format!(
            "{} contradictions are still open and want an operator decision",
            counters.open_conflicts
        ));
    }
    let unembedded = counters.live.saturating_sub(counters.embedded);
    if unembedded > 0 && counters.embedded > 0 {
        issues.push(format!(
            "{unembedded} live records carry no vector, so only the keyword half can find them"
        ));
    }
    let captured_recently = captures.iter().any(|capture| capture.count > 0);
    if counters.live > 0 && !captured_recently {
        issues.push("no memory records report a capture source".into());
    }

    Ok(MemoryHealth {
        scope: scope.to_string(),
        live: counters.live,
        expired: counters.expired,
        superseded: counters.superseded,
        refuted: counters.refuted,
        embedded: counters.embedded,
        missing_from_index: counters.missing_from_index,
        orphaned_index: counters.orphaned_index,
        open_conflicts: counters.open_conflicts,
        by_type: by_type
            .into_iter()
            .map(|(memory_type, count)| TypeCount {
                memory_type: memory_type.as_str().to_string(),
                count,
            })
            .collect(),
        decay,
        capture: captures
            .into_iter()
            .map(|capture| CaptureProfile {
                source_kind: capture.source_kind,
                memory_type: capture.kind,
                count: capture.count,
                last_captured_at: capture.last_captured_at,
            })
            .collect(),
        healthy: issues.is_empty(),
        issues,
    })
}

pub fn decay_of(item: &crate::service::MemoryItem) -> f64 {
    decay_factor(item, daily_decay_rate(item.memory_type))
}
