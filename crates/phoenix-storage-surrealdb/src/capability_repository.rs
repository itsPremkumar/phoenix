//! SurrealDB persistence for the installation-level capability mesh.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{
    CapabilityCompositionRow, CapabilityProfileRow, CapabilityRecordRow, CapabilityRepository,
};
use surrealdb::types::SurrealValue;

use crate::{
    SurrealEngine,
    engine::{optional, value},
};

#[derive(Debug, Clone, SurrealValue)]
struct ProfileRecord {
    bot_name: String,
    capabilities: String,
    calibration: String,
    version: i64,
    updated_at: String,
}

#[derive(Debug, Clone, SurrealValue)]
struct CapabilityRecord {
    id: String,
    bot_name: String,
    capability: String,
    status: String,
    score: f64,
    samples: i64,
    detail: Option<String>,
    created_at: String,
    updated_at: Option<String>,
}

#[derive(Debug, Clone, SurrealValue)]
struct CompositionRecord {
    id: String,
    name: String,
    members: String,
    intent: Option<String>,
    state: String,
    created_at: String,
}

#[derive(Clone)]
pub struct SurrealCapabilityRepository {
    engine: SurrealEngine,
}

impl SurrealCapabilityRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }
    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }
    fn profile(row: ProfileRecord) -> CapabilityProfileRow {
        CapabilityProfileRow {
            bot_name: row.bot_name,
            capabilities: row.capabilities,
            calibration: row.calibration,
            version: row.version,
            updated_at: row.updated_at,
        }
    }
    fn record(row: CapabilityRecord) -> CapabilityRecordRow {
        CapabilityRecordRow {
            id: row.id,
            bot_name: row.bot_name,
            capability: row.capability,
            status: row.status,
            score: row.score,
            samples: row.samples,
            detail: row.detail,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
    fn composition(row: CompositionRecord) -> CapabilityCompositionRow {
        CapabilityCompositionRow {
            id: row.id,
            name: row.name,
            members: row.members,
            intent: row.intent,
            state: row.state,
            created_at: row.created_at,
        }
    }
    fn key(value: &str) -> String {
        value
            .as_bytes()
            .iter()
            .fold(String::new(), |mut encoded, byte| {
                use std::fmt::Write as _;
                let _ = write!(encoded, "{byte:02x}");
                encoded
            })
    }
}

#[async_trait]
impl CapabilityRepository for SurrealCapabilityRepository {
    async fn get_profile(&self, bot_name: &str) -> Result<Option<CapabilityProfileRow>> {
        let rows: Vec<ProfileRecord> = self
            .engine
            .query_with(
                "SELECT * FROM capability_profile WHERE bot_name = $name LIMIT 1;",
                vec![("name", value(bot_name.to_owned()))],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Self::profile))
    }

    async fn set_profile(
        &self,
        bot_name: &str,
        capabilities: &str,
        calibration: &str,
    ) -> Result<()> {
        let rows: Vec<ProfileRecord> = self.engine.query_with(
            "UPSERT capability_profile:$key SET bot_name = $name, capabilities = $capabilities, calibration = $calibration, version = (version ?? 0) + 1, updated_at = $now RETURN AFTER;",
            vec![("key", value(Self::key(bot_name))), ("name", value(bot_name.to_owned())),
                ("capabilities", value(capabilities.to_owned())), ("calibration", value(calibration.to_owned())),
                ("now", value(chrono::Utc::now().to_rfc3339()))],
        ).await.map_err(Self::storage)?;
        if rows.is_empty() {
            return Err(PhoenixError::Storage(
                "SurrealDB did not return the capability profile".into(),
            ));
        }
        Ok(())
    }

    async fn upsert_record(&self, record: &CapabilityRecordRow) -> Result<()> {
        let key = Self::key(&format!("{}\u{1f}{}", record.bot_name, record.capability));
        let rows: Vec<CapabilityRecord> = self.engine.query_with(
            "UPSERT capability_record:$key SET updated_at = IF id = NONE THEN $updated ELSE $now END, id = id ?? $id, bot_name = $bot, capability = $capability, status = $status, score = $score, samples = $samples, detail = $detail, created_at = created_at ?? $created RETURN AFTER;",
            vec![("key", value(key)), ("id", value(record.id.clone())),
                ("bot", value(record.bot_name.clone())), ("capability", value(record.capability.clone())),
                ("status", value(record.status.clone())), ("score", value(record.score)),
                ("samples", value(record.samples)), ("detail", optional(record.detail.clone())),
                ("created", value(record.created_at.clone())), ("updated", optional(record.updated_at.clone())),
                ("now", value(chrono::Utc::now().to_rfc3339()))],
        ).await.map_err(Self::storage)?;
        if rows.is_empty() {
            return Err(PhoenixError::Storage(
                "SurrealDB did not return the capability record".into(),
            ));
        }
        Ok(())
    }

    async fn list_records(&self, bot_name: Option<&str>) -> Result<Vec<CapabilityRecordRow>> {
        let rows: Vec<CapabilityRecord> = self.engine.query_with(
            "SELECT * FROM capability_record WHERE $bot = NONE OR bot_name = $bot ORDER BY bot_name ASC, capability ASC;",
            vec![("bot", optional(bot_name.map(str::to_owned)))],
        ).await.map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::record).collect())
    }

    async fn insert_composition(&self, composition: &CapabilityCompositionRow) -> Result<()> {
        let key = Self::key(&composition.name);
        let rows: Vec<CompositionRecord> = self.engine.query_with(
            "UPSERT capability_composition:$key SET id = id ?? $id, name = $name, members = $members, intent = $intent, state = state ?? $state, created_at = created_at ?? $created RETURN AFTER;",
            vec![("key", value(key)), ("id", value(composition.id.clone())),
                ("name", value(composition.name.clone())), ("members", value(composition.members.clone())),
                ("intent", optional(composition.intent.clone())), ("state", value(composition.state.clone())),
                ("created", value(composition.created_at.clone()))],
        ).await.map_err(Self::storage)?;
        if rows.is_empty() {
            return Err(PhoenixError::Storage(
                "SurrealDB did not return the capability composition".into(),
            ));
        }
        Ok(())
    }

    async fn list_compositions(&self) -> Result<Vec<CapabilityCompositionRow>> {
        let rows: Vec<CompositionRecord> = self
            .engine
            .query_with(
                "SELECT * FROM capability_composition ORDER BY name ASC;",
                vec![],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::composition).collect())
    }

    async fn get_composition(&self, name: &str) -> Result<Option<CapabilityCompositionRow>> {
        let rows: Vec<CompositionRecord> = self
            .engine
            .query_with(
                "SELECT * FROM capability_composition WHERE name = $name LIMIT 1;",
                vec![("name", value(name.to_owned()))],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Self::composition))
    }
}
