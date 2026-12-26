use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{
    CognitionResult, HierarchyNodeInput, OwnerScope, SensoryEntry,
};

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Residency {
    pub promoted: usize,
    pub spilled: usize,
    pub working_bytes: i64,
    pub sensory_waiting: usize,
    pub sensory_dropped: i64,
}

pub struct MemoryOs {
    pub enabled: bool,
    pub working_budget_bytes: usize,
    pub sensory_top_k: usize,
}

impl MemoryOs {
    pub fn from_config(config: &phoenix_config::CognitionConfig) -> Self {
        Self {
            enabled: config.enabled && config.memory_os,
            working_budget_bytes: config.working_budget_bytes,
            sensory_top_k: config.sensory_top_k,
        }
    }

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
        let promoted = service.promote_sensory(query_terms).await;
        residency.promoted = promoted.len();
        let working = service.work_render(self.working_budget_bytes).await;
        residency.working_bytes = working.len() as i64;
        service.snapshot_sensory().await?;
        let (waiting, dropped) = service.sensory_stats().await;
        residency.sensory_waiting = waiting;
        residency.sensory_dropped = dropped;
        for entry in &promoted {
            if entry.text.trim().is_empty() {
                continue;
            }
            repo.insert_hierarchy_node(
                owner,
                HierarchyNodeInput {
                    level: 1,
                    parent_id: None,
                    content: format!(
                        "[spilled from sensory:{}] {}",
                        entry.source,
                        entry.text.trim()
                    ),
                    covers_from: None,
                    covers_to: None,
                    source_ids: vec![format!("sensory:{}", entry.source)],
                    token_count: crate::cognition_engine::working::estimate_tokens(&entry.text),
                },
            )
            .await?;
            residency.spilled += 1;
        }
        Ok(residency)
    }
}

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
