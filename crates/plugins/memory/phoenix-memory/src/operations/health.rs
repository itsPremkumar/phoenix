//! The health of the memory subsystem.
//!
//! A memory system that has been running for a while accumulates the kinds of damage
//! that are invisible until they are not: a record whose content changed but whose
//! index entry did not, a record that carries a vector from a model that is no longer
//! configured, an index entry for a record that was deleted, a contradiction that
//! nobody has resolved.
//!
//! This module is the operator's window into that damage. It answers three questions:
//!
//! * **Is the store whole?** The counts of live, expired, superseded and refuted
//!   records, and whether the full-text index still matches the records.
//! * **What has it captured?** The sources and types the memories came from, so a
//!   store that has quietly stopped learning is visible.
//! * **How much has it forgotten?** The decay profile: the average age of each type
//!   and how much of its salience has faded.
//!
//! The report names the problems it finds. A health check that returns `true` without
//! saying why would be a health check nobody could act on.

use phoenix_core::Result;
use serde::{Deserialize, Serialize};

use crate::decay::{daily_decay_rate, decay_factor};
use crate::service::MemoryService;
use crate::types::MemoryType;

/// The report of one scope's memory health.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryHealth {
    /// The scope the report covers.
    pub scope: String,
    /// The live records.
    pub live: usize,
    /// The records that outlived their window.
    pub expired: usize,
    /// The records a newer record replaced.
    pub superseded: usize,
    /// The records that were contradicted and lost.
    pub refuted: usize,
    /// The live records that carry a vector.
    pub embedded: usize,
    /// The live records with no full-text entry.
    pub missing_from_index: usize,
    /// The full-text entries with no record.
    pub orphaned_index: usize,
    /// The contradictions that are still open.
    pub open_conflicts: usize,
    /// The live record count of each type.
    pub by_type: Vec<TypeCount>,
    /// How much of the store has faded.
    pub decay: Vec<DecayProfile>,
    /// What the memory captured, and from where.
    pub capture: Vec<CaptureProfile>,
    /// Whether the store is whole.
    pub healthy: bool,
    /// The problems the report found.
    pub issues: Vec<String>,
}

/// The live count of one memory type.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeCount {
    pub memory_type: String,
    pub count: usize,
}

/// How much one type of memory has faded.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecayProfile {
    pub memory_type: String,
    pub count: usize,
    /// The average age of the records of this type, in days.
    pub average_age_days: f64,
    /// The decay rate this type is subject to, per day.
    pub daily_rate: f64,
    /// The share of the salience that survives, averaged over the type.
    pub surviving_salience: f64,
}

/// What one source captured.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureProfile {
    pub source_kind: String,
    pub memory_type: String,
    pub count: usize,
    pub last_captured_at: Option<String>,
}

/// Build the health report of a scope.
pub async fn report(service: &MemoryService, scope: &str) -> Result<MemoryHealth> {
    let counters = service.store().memory_health(scope).await?;
    let ages = service.store().memory_age_profile(scope).await?;
    let captures = service.store().memory_capture_profile(scope, 100).await?;
    let by_type = service.overview(scope).await?;

    // The decay of a type is measured against its own rate, so the report says how
    // much of each kind of memory has faded rather than one blended number.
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
    // A store that has stopped capturing is a store that has stopped learning.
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

/// The decay factor of one record, for the operator's inspection.
pub fn decay_of(item: &crate::service::MemoryItem) -> f64 {
    decay_factor(item, daily_decay_rate(item.memory_type))
}
