//! The remaining workforce surface: bot routines, bot model configuration, swarm incidents and
//! the managed subagent control plane.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{OptionalExtension, params};

use crate::store::Store;

/// A bot routine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotRoutineRow {
    pub id: String,
    pub bot_name: String,
    pub name: String,
    pub steps: String,
    pub trigger: String,
    pub state: String,
    pub runs: i64,
    pub created_at: String,
    pub updated_at: Option<String>,
}

/// A bot's model configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotModelConfigRow {
    pub bot_name: String,
    pub model: String,
    pub provider: Option<String>,
    pub params: String,
    pub updated_at: String,
}

/// A swarm incident.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwarmIncidentRow {
    pub id: String,
    pub swarm_id: String,
    pub kind: String,
    pub message: String,
    pub detail: String,
    pub state: String,
    pub resolution: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

/// A managed subagent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedSubagentRow {
    pub id: String,
    pub name: String,
    pub role: String,
    pub bot_name: Option<String>,
    pub parent_run_id: Option<String>,
    pub state: String,
    pub checkpoint: String,
    pub result: String,
    pub last_heartbeat_at: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}

impl Store {
    // ---- bot routines ------------------------------------------------------

    /// Insert a bot routine.
    pub async fn insert_bot_routine(&self, row: &BotRoutineRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO bot_routines(id, bot_name, name, steps, trigger, state, runs,
                                            created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                     ON CONFLICT(bot_name, name) DO UPDATE SET
                        steps = excluded.steps, trigger = excluded.trigger,
                        state = excluded.state, updated_at = datetime('now')",
                    params![
                        row.id,
                        row.bot_name,
                        row.name,
                        row.steps,
                        row.trigger,
                        row.state,
                        row.runs,
                        row.created_at,
                        row.updated_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a bot's routines.
    pub async fn list_bot_routines(&self, bot_name: &str) -> Result<Vec<BotRoutineRow>> {
        let pool = self.pool.clone();
        let bot_name = bot_name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, bot_name, name, steps, trigger, state, runs, created_at,
                                updated_at
                         FROM bot_routines WHERE bot_name = ?1 ORDER BY name ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![bot_name], |row| {
                        Ok(BotRoutineRow {
                            id: row.get(0)?,
                            bot_name: row.get(1)?,
                            name: row.get(2)?,
                            steps: row.get(3)?,
                            trigger: row.get(4)?,
                            state: row.get(5)?,
                            runs: row.get(6)?,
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

    /// Delete a bot routine.
    pub async fn delete_bot_routine(&self, bot_name: &str, name: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let bot_name = bot_name.to_string();
        let name = name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "DELETE FROM bot_routines WHERE bot_name = ?1 AND name = ?2",
                        params![bot_name, name],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- bot model configuration -------------------------------------------

    /// Set a bot's model configuration.
    pub async fn set_bot_model_config(&self, row: &BotModelConfigRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO bot_model_configs(bot_name, model, provider, params, updated_at)
                     VALUES (?1, ?2, ?3, ?4, datetime('now'))
                     ON CONFLICT(bot_name) DO UPDATE SET
                        model = excluded.model, provider = excluded.provider,
                        params = excluded.params, updated_at = datetime('now')",
                    params![row.bot_name, row.model, row.provider, row.params],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read a bot's model configuration.
    pub async fn get_bot_model_config(&self, bot_name: &str) -> Result<Option<BotModelConfigRow>> {
        let pool = self.pool.clone();
        let bot_name = bot_name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT bot_name, model, provider, params, updated_at
                     FROM bot_model_configs WHERE bot_name = ?1",
                    params![bot_name],
                    |row| {
                        Ok(BotModelConfigRow {
                            bot_name: row.get(0)?,
                            model: row.get(1)?,
                            provider: row.get(2)?,
                            params: row.get(3)?,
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

    /// Clear a bot's model configuration.
    pub async fn delete_bot_model_config(&self, bot_name: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let bot_name = bot_name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "DELETE FROM bot_model_configs WHERE bot_name = ?1",
                        params![bot_name],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- swarm incidents ---------------------------------------------------

    /// Record a swarm incident.
    pub async fn insert_swarm_incident(&self, row: &SwarmIncidentRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO swarm_incidents(id, swarm_id, kind, message, detail, state,
                                               resolution, created_at, resolved_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        row.id,
                        row.swarm_id,
                        row.kind,
                        row.message,
                        row.detail,
                        row.state,
                        row.resolution,
                        row.created_at,
                        row.resolved_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a swarm's incidents.
    pub async fn list_swarm_incidents(&self, swarm_id: &str) -> Result<Vec<SwarmIncidentRow>> {
        let pool = self.pool.clone();
        let swarm_id = swarm_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, swarm_id, kind, message, detail, state, resolution, created_at,
                                resolved_at
                         FROM swarm_incidents WHERE swarm_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![swarm_id], |row| {
                        Ok(SwarmIncidentRow {
                            id: row.get(0)?,
                            swarm_id: row.get(1)?,
                            kind: row.get(2)?,
                            message: row.get(3)?,
                            detail: row.get(4)?,
                            state: row.get(5)?,
                            resolution: row.get(6)?,
                            created_at: row.get(7)?,
                            resolved_at: row.get(8)?,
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

    // ---- managed subagents -------------------------------------------------

    /// Insert or replace a managed subagent.
    pub async fn upsert_managed_subagent(&self, row: &ManagedSubagentRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO managed_subagents(id, name, role, bot_name, parent_run_id, state,
                                                   checkpoint, result, last_heartbeat_at, created_at,
                                                   updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                     ON CONFLICT(name) DO UPDATE SET
                        role = excluded.role, bot_name = excluded.bot_name,
                        parent_run_id = excluded.parent_run_id, state = excluded.state,
                        checkpoint = excluded.checkpoint, result = excluded.result,
                        last_heartbeat_at = excluded.last_heartbeat_at,
                        updated_at = datetime('now')",
                    params![
                        row.id,
                        row.name,
                        row.role,
                        row.bot_name,
                        row.parent_run_id,
                        row.state,
                        row.checkpoint,
                        row.result,
                        row.last_heartbeat_at,
                        row.created_at,
                        row.updated_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read a managed subagent by name.
    pub async fn get_managed_subagent(&self, name: &str) -> Result<Option<ManagedSubagentRow>> {
        let pool = self.pool.clone();
        let name = name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, name, role, bot_name, parent_run_id, state, checkpoint, result,
                            last_heartbeat_at, created_at, updated_at
                     FROM managed_subagents WHERE name = ?1",
                    params![name],
                    |row| {
                        Ok(ManagedSubagentRow {
                            id: row.get(0)?,
                            name: row.get(1)?,
                            role: row.get(2)?,
                            bot_name: row.get(3)?,
                            parent_run_id: row.get(4)?,
                            state: row.get(5)?,
                            checkpoint: row.get(6)?,
                            result: row.get(7)?,
                            last_heartbeat_at: row.get(8)?,
                            created_at: row.get(9)?,
                            updated_at: row.get(10)?,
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

    /// List the managed subagents.
    pub async fn list_managed_subagents(&self) -> Result<Vec<ManagedSubagentRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, name, role, bot_name, parent_run_id, state, checkpoint, result,
                                last_heartbeat_at, created_at, updated_at
                         FROM managed_subagents ORDER BY name ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map([], |row| {
                        Ok(ManagedSubagentRow {
                            id: row.get(0)?,
                            name: row.get(1)?,
                            role: row.get(2)?,
                            bot_name: row.get(3)?,
                            parent_run_id: row.get(4)?,
                            state: row.get(5)?,
                            checkpoint: row.get(6)?,
                            result: row.get(7)?,
                            last_heartbeat_at: row.get(8)?,
                            created_at: row.get(9)?,
                            updated_at: row.get(10)?,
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

    /// Update a managed subagent's state.
    pub async fn set_managed_subagent_state(&self, name: &str, state: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let name = name.to_string();
        let state = state.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE managed_subagents SET state = ?2, updated_at = datetime('now')
                         WHERE name = ?1",
                        params![name, state],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a managed subagent's checkpoint.
    pub async fn set_managed_subagent_checkpoint(
        &self,
        name: &str,
        checkpoint: &str,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let name = name.to_string();
        let checkpoint = checkpoint.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE managed_subagents SET checkpoint = ?2,
                                last_heartbeat_at = datetime('now'),
                                updated_at = datetime('now')
                         WHERE name = ?1",
                        params![name, checkpoint],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a managed subagent's result.
    pub async fn set_managed_subagent_result(&self, name: &str, result: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let name = name.to_string();
        let result = result.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE managed_subagents SET result = ?2, state = 'completed',
                                updated_at = datetime('now')
                         WHERE name = ?1",
                        params![name, result],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}
