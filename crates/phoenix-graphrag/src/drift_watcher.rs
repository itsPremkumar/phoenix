//! Source Drift Watcher & Incremental Graph Reconciler.
//!
//! Continuously tracks content hashes across monitored external resources (git repos,
//! files, web URLs) to detect drift, invalidate outdated claims, and schedule targeted re-ingestions.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriftSeverity {
    Identical,
    MinorUpdate,
    MajorDivergence,
    Deleted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackedSourceState {
    pub source_id: String,
    pub source_uri: String,
    pub last_content_hash: String,
    pub last_verified_at: DateTime<Utc>,
    pub affected_entity_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriftReport {
    pub source_id: String,
    pub severity: DriftSeverity,
    pub previous_hash: String,
    pub new_hash: Option<String>,
    pub invalidated_entity_ids: Vec<String>,
    pub detected_at: DateTime<Utc>,
}

#[derive(Default)]
pub struct SourceDriftWatcher {
    sources: HashMap<String, TrackedSourceState>,
}

impl SourceDriftWatcher {
    pub fn new() -> Self {
        Self {
            sources: HashMap::new(),
        }
    }

    /// Registers a source with its known entities and baseline content hash.
    pub fn track_source(
        &mut self,
        source_id: impl Into<String>,
        source_uri: impl Into<String>,
        content_hash: impl Into<String>,
        affected_entities: Vec<String>,
    ) {
        let sid = source_id.into();
        self.sources.insert(
            sid.clone(),
            TrackedSourceState {
                source_id: sid,
                source_uri: source_uri.into(),
                last_content_hash: content_hash.into(),
                last_verified_at: Utc::now(),
                affected_entity_ids: affected_entities,
            },
        );
    }

    /// Checks if a source has drifted by comparing with its latest observed hash.
    pub fn check_drift(&mut self, source_id: &str, current_hash: Option<&str>) -> DriftReport {
        let now = Utc::now();

        if let Some(state) = self.sources.get_mut(source_id) {
            match current_hash {
                None => {
                    // Source deleted
                    let prev = state.last_content_hash.clone();
                    let inv = state.affected_entity_ids.clone();
                    DriftReport {
                        source_id: source_id.to_string(),
                        severity: DriftSeverity::Deleted,
                        previous_hash: prev,
                        new_hash: None,
                        invalidated_entity_ids: inv,
                        detected_at: now,
                    }
                }
                Some(new_h) if new_h == state.last_content_hash => {
                    // Identical
                    state.last_verified_at = now;
                    DriftReport {
                        source_id: source_id.to_string(),
                        severity: DriftSeverity::Identical,
                        previous_hash: state.last_content_hash.clone(),
                        new_hash: Some(new_h.to_string()),
                        invalidated_entity_ids: Vec::new(),
                        detected_at: now,
                    }
                }
                Some(new_h) => {
                    // Diverged
                    let prev = state.last_content_hash.clone();
                    let inv = state.affected_entity_ids.clone();
                    state.last_content_hash = new_h.to_string();
                    state.last_verified_at = now;

                    DriftReport {
                        source_id: source_id.to_string(),
                        severity: DriftSeverity::MajorDivergence,
                        previous_hash: prev,
                        new_hash: Some(new_h.to_string()),
                        invalidated_entity_ids: inv,
                        detected_at: now,
                    }
                }
            }
        } else {
            DriftReport {
                source_id: source_id.to_string(),
                severity: DriftSeverity::Identical,
                previous_hash: String::new(),
                new_hash: current_hash.map(|s| s.to_string()),
                invalidated_entity_ids: Vec::new(),
                detected_at: now,
            }
        }
    }
}
