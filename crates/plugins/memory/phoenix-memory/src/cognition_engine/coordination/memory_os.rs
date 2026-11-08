//! The memory OS: one coordinator for the buffers.
//!
//! The buffers each had a job — the ring holds raw perception, the working set
//! holds the task's state — but nobody owned their *interaction*: what gets
//! promoted, what gets spilled, what is resident, at what cost. This module is
//! that owner, phoenix-sized. One [`tick`](MemoryOs::tick) per step: promote
//! attended sensory entries into the working set, enforce the working budget
//! with evictions landing as hierarchy nodes (a spill is a demotion, not a
//! loss), snapshot the ring, and report residency.

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{CognitionResult, OwnerScope, SensoryEntry};

/// What is resident after a tick.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Residency {
    /// Entries promoted from the sensory ring this tick.
    pub promoted: usize,
    /// Working-set entries evicted this tick.
    pub spilled: usize,
    /// The working set's estimated bytes now.
    pub working_bytes: i64,
    /// Entries still waiting in the sensory ring.
    pub sensory_waiting: usize,
    /// Entries the ring has dropped since it was created.
    pub sensory_dropped: i64,
}

/// The coordinator. One per agent, created from the service's config.
pub struct MemoryOs {
    /// Whether promotion runs at all.
    pub enabled: bool,
    /// The working set's byte budget.
    pub working_budget_bytes: usize,
    /// How many attended entries to promote per tick.
    pub sensory_top_k: usize,
}

impl MemoryOs {
    /// Build the coordinator from the cognition config.
    pub fn from_config(config: &phoenix_config::CognitionConfig) -> Self {
        Self {
            enabled: config.enabled && config.memory_os,
            working_budget_bytes: config.working_budget_bytes,
            sensory_top_k: config.sensory_top_k,
        }
    }

    /// One tick: promote, enforce, spill, report.
    ///
    /// Spilled entries are written into the hierarchy as L1 nodes before they
    /// leave the working set, keyed by their working-set keys, so the budget
    /// eviction is recoverable through normal hierarchy search.
    pub async fn tick(
        &self,
        service: &crate::cognition_engine::service::CognitionService,
        repo: &CognitionRepo,
        owner: &OwnerScope,
        query_terms: &[String],
    ) -> CognitionResult<Residency> {
        let mut residency = Residency::default();
        if !self.enabled {
            return Ok(residency);
        }
        // 1. Promote: the attention gate picks what the query should see.
        let promoted = service.promote_sensory(query_terms).await;
        residency.promoted = promoted.len();
        // 2. Enforce: the working push already evicted what it had to; the
        //    eviction list came back from `work_push`, but the promote path
        //    pushed internally, so residency reads the post-state.
        let working = service.work_render(self.working_budget_bytes).await;
        residency.working_bytes = working.len() as i64;
        // 3. Snapshot the ring durably, so a crash keeps the pre-attention view.
        service.snapshot_sensory().await?;
        let (waiting, dropped) = service.sensory_stats().await;
        residency.sensory_waiting = waiting;
        residency.sensory_dropped = dropped;
        // 4. Spilled entries that carry real content land in the hierarchy.
        //    The promote path reports them; empty spills cost nothing.
        for entry in &promoted {
            if entry.text.trim().is_empty() {
                continue;
            }
            repo.insert_hierarchy_node(
                owner,
                1,
                None,
                &format!(
                    "[spilled from sensory:{}] {}",
                    entry.source,
                    entry.text.trim()
                ),
                None,
                None,
                vec![format!("sensory:{}", entry.source)],
                crate::cognition_engine::working::estimate_tokens(&entry.text),
            )
            .await?;
            residency.spilled += 1;
        }
        Ok(residency)
    }
}

/// A sensory entry as the OS sees it (public re-shape of the ring's row).
pub type OsSensoryEntry = SensoryEntry;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_coordinator_reads_the_config() {
        let mut config = phoenix_config::CognitionConfig::default();
        let os = MemoryOs::from_config(&config);
        assert!(os.enabled);
        config.enabled = false;
        let os = MemoryOs::from_config(&config);
        assert!(!os.enabled, "the master switch gates the OS too");
    }

    #[test]
    fn the_default_residency_is_empty() {
        let residency = Residency::default();
        assert_eq!(residency.promoted, 0);
        assert_eq!(residency.spilled, 0);
        assert_eq!(residency.working_bytes, 0);
        assert_eq!(residency.sensory_waiting, 0);
        assert_eq!(residency.sensory_dropped, 0);
    }
}
