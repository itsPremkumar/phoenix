//! SurrealDB persistence for the installation-level expert routing catalog.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{ExpertCatalogRow, ExpertRepository};
use surrealdb::types::{RecordId, SurrealValue};

use crate::{engine::value, SurrealEngine};

#[derive(Debug, Clone, SurrealValue)]
struct ExpertRecord {
    id: RecordId,
    record_id: String,
    name: String,
    domain: String,
    strengths: Vec<String>,
    priority: i64,
    enabled: bool,
    ordinal: i64,
}

#[derive(Debug, Clone, SurrealValue)]
struct ExpertSeedRecord {
    record_id: String,
    name: String,
    domain: String,
    strengths: Vec<String>,
    priority: i64,
    enabled: bool,
    ordinal: i64,
}

#[derive(Clone)]
pub struct SurrealExpertRepository {
    engine: SurrealEngine,
}

impl SurrealExpertRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn from_record(row: ExpertRecord) -> ExpertCatalogRow {
        let _ = row.id;
        ExpertCatalogRow {
            id: row.record_id,
            name: row.name,
            domain: row.domain,
            strengths: row.strengths,
            priority: row.priority.clamp(0, 255) as u8,
            enabled: row.enabled,
            ordinal: row.ordinal.max(0) as u32,
        }
    }
}

#[async_trait]
impl ExpertRepository for SurrealExpertRepository {
    async fn initialize_experts(&self, defaults: &[ExpertCatalogRow]) -> Result<()> {
        let records = defaults
            .iter()
            .map(|expert| ExpertSeedRecord {
                record_id: expert.id.clone(),
                name: expert.name.clone(),
                domain: expert.domain.clone(),
                strengths: expert.strengths.clone(),
                priority: expert.priority as i64,
                enabled: expert.enabled,
                ordinal: expert.ordinal as i64,
            })
            .collect::<Vec<_>>();
        self.engine
            .execute_with(
                "BEGIN TRANSACTION; LET $state = SELECT * FROM expert_catalog_state WHERE record_id = 'installation'; IF array::len($state) = 0 { CREATE type::record('expert_catalog_state', 'installation') CONTENT { record_id: 'installation', initialized_at: time::now() }; FOR $expert IN $defaults { UPSERT type::record('expert_catalog', $expert.record_id) CONTENT $expert; }; }; COMMIT TRANSACTION;",
                vec![("defaults", value(records))],
            )
            .await
            .map_err(Self::storage)
    }

    async fn list_experts(&self) -> Result<Vec<ExpertCatalogRow>> {
        let rows: Vec<ExpertRecord> = self
            .engine
            .query_with(
                "SELECT * FROM expert_catalog ORDER BY ordinal, record_id;",
                Vec::new(),
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::from_record).collect())
    }

    async fn upsert_expert(&self, expert: &ExpertCatalogRow) -> Result<()> {
        self.engine
            .execute_with(
                "UPSERT type::record('expert_catalog', $id) CONTENT { record_id: $id, name: $name, domain: $domain, strengths: $strengths, priority: $priority, enabled: $enabled, ordinal: $ordinal, updated_at: time::now() };",
                vec![
                    ("id", value(expert.id.clone())),
                    ("name", value(expert.name.clone())),
                    ("domain", value(expert.domain.clone())),
                    ("strengths", value(expert.strengths.clone())),
                    ("priority", value(expert.priority as i64)),
                    ("enabled", value(expert.enabled)),
                    ("ordinal", value(expert.ordinal as i64)),
                ],
            )
            .await
            .map_err(Self::storage)
    }

    async fn remove_expert(&self, id: &str) -> Result<bool> {
        let rows: Vec<ExpertRecord> = self
            .engine
            .query_with(
                "DELETE type::record('expert_catalog', $id) RETURN BEFORE;",
                vec![("id", value(id.to_owned()))],
            )
            .await
            .map_err(Self::storage)?;
        Ok(!rows.is_empty())
    }
}
