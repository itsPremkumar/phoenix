//! Durable installation-level expert catalog contract.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use rusqlite::{OptionalExtension, TransactionBehavior};

/// Persisted routing expert. `ordinal` preserves the catalog order used by the API.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExpertCatalogRow {
    pub id: String,
    pub name: String,
    pub domain: String,
    pub strengths: Vec<String>,
    pub priority: u8,
    pub enabled: bool,
    pub ordinal: u32,
}

/// Installation-scoped expert configuration repository.
#[async_trait]
pub trait ExpertRepository: Send + Sync {
    /// Seed defaults exactly once. An intentionally emptied catalog stays empty.
    async fn initialize_experts(&self, defaults: &[ExpertCatalogRow]) -> Result<()>;
    async fn list_experts(&self) -> Result<Vec<ExpertCatalogRow>>;
    async fn upsert_expert(&self, expert: &ExpertCatalogRow) -> Result<()>;
    async fn remove_expert(&self, id: &str) -> Result<bool>;
}

#[async_trait]
impl ExpertRepository for crate::Store {
    async fn initialize_experts(&self, defaults: &[ExpertCatalogRow]) -> Result<()> {
        let pool = self.pool.clone();
        let defaults = defaults.to_vec();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let transaction = connection
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let initialized = transaction
                    .query_row(
                        "SELECT initialized FROM expert_catalog_state WHERE singleton = 1",
                        [],
                        |row| row.get::<_, i64>(0),
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if initialized.is_none() {
                    transaction
                        .execute(
                            "INSERT INTO expert_catalog_state (singleton, initialized) VALUES (1, 1)",
                            [],
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    for expert in defaults {
                        let strengths = serde_json::to_string(&expert.strengths)
                            .map_err(|error| PhoenixError::Internal(error.to_string()))?;
                        transaction
                            .execute(
                                "INSERT OR IGNORE INTO expert_catalog (id, name, domain, strengths, priority, enabled, ordinal) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                                rusqlite::params![expert.id, expert.name, expert.domain, strengths, expert.priority, expert.enabled as i64, expert.ordinal],
                            )
                            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    }
                }
                transaction
                    .commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    async fn list_experts(&self) -> Result<Vec<ExpertCatalogRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare("SELECT id, name, domain, strengths, priority, enabled, ordinal FROM expert_catalog ORDER BY ordinal, id")
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map([], |row| {
                        let strengths_json: String = row.get(3)?;
                        let strengths = serde_json::from_str(&strengths_json).map_err(|error| {
                            rusqlite::Error::FromSqlConversionFailure(
                                3,
                                rusqlite::types::Type::Text,
                                Box::new(error),
                            )
                        })?;
                        Ok(ExpertCatalogRow {
                            id: row.get(0)?,
                            name: row.get(1)?,
                            domain: row.get(2)?,
                            strengths,
                            priority: row.get::<_, i64>(4)?.clamp(0, 255) as u8,
                            enabled: row.get::<_, i64>(5)? != 0,
                            ordinal: row.get::<_, i64>(6)?.max(0) as u32,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.map(|row| row.map_err(|error| PhoenixError::Storage(error.to_string())))
                    .collect()
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    async fn upsert_expert(&self, expert: &ExpertCatalogRow) -> Result<()> {
        let pool = self.pool.clone();
        let expert = expert.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let strengths = serde_json::to_string(&expert.strengths)
                    .map_err(|error| PhoenixError::Internal(error.to_string()))?;
                connection
                    .execute(
                        "INSERT INTO expert_catalog (id, name, domain, strengths, priority, enabled, ordinal) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT(id) DO UPDATE SET name=excluded.name, domain=excluded.domain, strengths=excluded.strengths, priority=excluded.priority, enabled=excluded.enabled, ordinal=excluded.ordinal",
                        rusqlite::params![expert.id, expert.name, expert.domain, strengths, expert.priority, expert.enabled as i64, expert.ordinal],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    async fn remove_expert(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_owned();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute("DELETE FROM expert_catalog WHERE id = ?1", [id])
                    .map(|count| count > 0)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}
