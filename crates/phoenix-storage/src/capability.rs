//! The capability mesh: which capability each bot has, how it was calibrated, and how the
//! mesh routes work to a bot.
//!
//! A capability is *declared*, never granted. Recording a capability narrows what a bot may
//! do; it can never widen the host's tool policy or a bot's permissions.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{OptionalExtension, params};

use crate::store::Store;

/// A declared capability profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityProfileRow {
    pub bot_name: String,
    pub capabilities: String,
    pub calibration: String,
    pub version: i64,
    pub updated_at: String,
}

/// A capability record.
#[derive(Debug, Clone, PartialEq)]
pub struct CapabilityRecordRow {
    pub id: String,
    pub bot_name: String,
    pub capability: String,
    pub status: String,
    pub score: f64,
    pub samples: i64,
    pub detail: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}

/// A composition of capabilities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityCompositionRow {
    pub id: String,
    pub name: String,
    pub members: String,
    pub intent: Option<String>,
    pub state: String,
    pub created_at: String,
}

impl Store {
    /// Read a bot's capability profile.
    pub async fn get_capability_profile(
        &self,
        bot_name: &str,
    ) -> Result<Option<CapabilityProfileRow>> {
        let pool = self.pool.clone();
        let bot_name = bot_name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT bot_name, capabilities, calibration, version, updated_at
                     FROM capability_profiles WHERE bot_name = ?1",
                    params![bot_name],
                    |row| {
                        Ok(CapabilityProfileRow {
                            bot_name: row.get(0)?,
                            capabilities: row.get(1)?,
                            calibration: row.get(2)?,
                            version: row.get(3)?,
                            updated_at: row.get(4)?,
                        })
                    },
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Replace a bot's capability profile.
    pub async fn set_capability_profile(
        &self,
        bot_name: &str,
        capabilities: &str,
        calibration: &str,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let bot_name = bot_name.to_string();
        let capabilities = capabilities.to_string();
        let calibration = calibration.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO capability_profiles(bot_name, capabilities, calibration, version, updated_at)
                     VALUES (?1, ?2, ?3, 1, datetime('now'))
                     ON CONFLICT(bot_name) DO UPDATE SET
                        capabilities = excluded.capabilities,
                        calibration = excluded.calibration,
                        version = capability_profiles.version + 1,
                        updated_at = datetime('now')",
                    params![bot_name, capabilities, calibration],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Insert or update a capability record.
    pub async fn upsert_capability_record(&self, record: &CapabilityRecordRow) -> Result<()> {
        let pool = self.pool.clone();
        let record = record.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO capability_records(id, bot_name, capability, status, score, samples,
                                                    detail, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                     ON CONFLICT(bot_name, capability) DO UPDATE SET
                        status = excluded.status, score = excluded.score,
                        samples = excluded.samples, detail = excluded.detail,
                        updated_at = datetime('now')",
                    params![
                        record.id,
                        record.bot_name,
                        record.capability,
                        record.status,
                        record.score,
                        record.samples,
                        record.detail,
                        record.created_at,
                        record.updated_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a bot's capability records.
    pub async fn list_capability_records(
        &self,
        bot_name: Option<&str>,
    ) -> Result<Vec<CapabilityRecordRow>> {
        let pool = self.pool.clone();
        let bot_name = bot_name.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, bot_name, capability, status, score, samples, detail,
                                created_at, updated_at
                         FROM capability_records
                         WHERE (?1 IS NULL OR bot_name = ?1)
                         ORDER BY bot_name ASC, capability ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![bot_name], |row| {
                        Ok(CapabilityRecordRow {
                            id: row.get(0)?,
                            bot_name: row.get(1)?,
                            capability: row.get(2)?,
                            status: row.get(3)?,
                            score: row.get(4)?,
                            samples: row.get(5)?,
                            detail: row.get(6)?,
                            created_at: row.get(7)?,
                            updated_at: row.get(8)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Insert a capability composition.
    pub async fn insert_capability_composition(
        &self,
        composition: &CapabilityCompositionRow,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let composition = composition.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO capability_compositions(id, name, members, intent, state, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT(name) DO UPDATE SET
                        members = excluded.members, intent = excluded.intent",
                    params![
                        composition.id,
                        composition.name,
                        composition.members,
                        composition.intent,
                        composition.state,
                        composition.created_at
                    ],
                )
                .map_err(|error| {
                    if is_unique_violation(&error) {
                        PhoenixError::Invalid(
                            "a composition with that name already exists".into(),
                        )
                    } else {
                        PhoenixError::Storage(error.to_string())
                    }
                })?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the capability compositions.
    pub async fn list_capability_compositions(&self) -> Result<Vec<CapabilityCompositionRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, name, members, intent, state, created_at
                         FROM capability_compositions ORDER BY name ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map([], |row| {
                        Ok(CapabilityCompositionRow {
                            id: row.get(0)?,
                            name: row.get(1)?,
                            members: row.get(2)?,
                            intent: row.get(3)?,
                            state: row.get(4)?,
                            created_at: row.get(5)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read a composition by name.
    pub async fn get_capability_composition(
        &self,
        name: &str,
    ) -> Result<Option<CapabilityCompositionRow>> {
        let pool = self.pool.clone();
        let name = name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, name, members, intent, state, created_at
                     FROM capability_compositions WHERE name = ?1",
                    params![name],
                    |row| {
                        Ok(CapabilityCompositionRow {
                            id: row.get(0)?,
                            name: row.get(1)?,
                            members: row.get(2)?,
                            intent: row.get(3)?,
                            state: row.get(4)?,
                            created_at: row.get(5)?,
                        })
                    },
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

fn is_unique_violation(error: &rusqlite::Error) -> bool {
    match error {
        rusqlite::Error::SqliteFailure(inner, _) => {
            inner.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
                || inner.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY
        }
        _ => false,
    }
}
