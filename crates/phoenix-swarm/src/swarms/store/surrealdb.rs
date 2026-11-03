//! SurrealDB-backed [`SwarmsStore`].
//!
//! Mirrors `phoenix-swarm/src/storage/surrealdb.rs`: records are stored natively
//! (SurrealDB understands serde), keyed as `table:<id>`, written with idempotent
//! `UPSERT ... RETURN AFTER`, and schema tables are defined SCHEMALESS with lookup
//! indexes in `migrate()`. A schema-version marker refuses newer databases.

#![cfg(feature = "surrealdb")]

use super::{
    AgentRecord, ArtifactRecord, ConversationRecord, MemoryRecord, RunEventRecord, RunState,
    SwarmRunRecord, SwarmsStore,
};
use crate::swarms::error::{Result, SwarmsError};
use async_trait::async_trait;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde::Serialize;
use surrealdb::engine::any::Any;
use surrealdb::types::SurrealValue;
use surrealdb::Surreal;

const DB_NAME: &str = "swarms";
const CURRENT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct SchemaVersionRecord {
    version: u32,
}

/// SurrealDB store over `Any` engine (embedded `mem://` by default, `ws://` remote,
/// or Phoenix's shared primary database via [`SurrealSwarmsStore::from_shared_database`]).
pub struct SurrealSwarmsStore {
    db: Surreal<Any>,
    /// Prefix used only when sharing Phoenix's primary database.
    table_prefix: &'static str,
}

impl std::fmt::Debug for SurrealSwarmsStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurrealSwarmsStore").finish()
    }
}

fn surr(e: surrealdb::Error) -> SwarmsError {
    SwarmsError::Surreal(e.to_string())
}

async fn many<T: DeserializeOwned + SurrealValue>(
    resp: surrealdb::IndexedResults,
) -> Result<Vec<T>> {
    let mut resp = resp.check().map_err(surr)?;
    let v: Vec<T> = resp.take(0).map_err(surr)?;
    Ok(v)
}

async fn one<T: DeserializeOwned + SurrealValue>(
    resp: surrealdb::IndexedResults,
) -> Result<Option<T>> {
    Ok(many::<T>(resp).await?.into_iter().next())
}

async fn upsert<T: Serialize + Clone + SurrealValue>(
    db: &Surreal<Any>,
    table: &str,
    id: &str,
    data: &T,
) -> Result<()> {
    let resp = db
        .query("UPSERT type::thing($t, $id) CONTENT $data RETURN AFTER")
        .bind(("t", table))
        .bind(("id", id))
        .bind(("data", data.clone()))
        .await
        .map_err(surr)?;
    resp.check().map_err(surr)?;
    Ok(())
}

impl SurrealSwarmsStore {
    /// In-memory embedded SurrealDB (development path).
    pub async fn connect_memory(namespace: &str) -> Result<Self> {
        let db = surrealdb::engine::any::connect("mem://").await.map_err(surr)?;
        db.use_ns(namespace).await.map_err(surr)?;
        db.use_db(DB_NAME).await.map_err(surr)?;
        Ok(Self {
            db,
            table_prefix: "",
        })
    }

    /// Remote SurrealDB server over WebSocket (`ws://host:8000`).
    pub async fn connect_remote(endpoint: &str, namespace: &str) -> Result<Self> {
        let db = surrealdb::engine::any::connect(endpoint).await.map_err(surr)?;
        db.use_ns(namespace).await.map_err(surr)?;
        db.use_db(DB_NAME).await.map_err(surr)?;
        Ok(Self {
            db,
            table_prefix: "",
        })
    }

    /// Share Phoenix's primary SurrealDB handle; records are prefixed
    /// `phoenix_swarms_` to avoid colliding with other tables.
    pub fn from_shared_database(db: Surreal<Any>) -> Self {
        Self {
            db,
            table_prefix: "phoenix_swarms_",
        }
    }

    fn table(&self, name: &str) -> String {
        format!("{}{}", self.table_prefix, name)
    }

    async fn select_where<T: DeserializeOwned + SurrealValue>(
        &self,
        statement: String,
        params: Vec<(&'static str, surrealdb::types::Value)>,
    ) -> Result<Vec<T>> {
        let mut query = self.db.query(statement);
        for (key, value) in params {
            query = query.bind((key, value));
        }
        let resp = query.await.map_err(surr)?;
        many(resp).await
    }
}

macro_rules! bound {
    ($k:literal, $v:expr) => {
        ($k, surrealdb::types::Value::from_t($v))
    };
}

#[async_trait]
impl SwarmsStore for SurrealSwarmsStore {
    async fn migrate(&self) -> Result<()> {
        let tables = [
            "agent",
            "conversation",
            "run",
            "run_event",
            "artifact",
            "memory",
            "schema_version",
        ];
        let schema_version = self.table("schema_version");
        let resp = self
            .db
            .query(format!(
                "DEFINE TABLE IF NOT EXISTS {schema_version} SCHEMALESS;"
            ))
            .await
            .map_err(surr)?;
        resp.check().map_err(surr)?;
        let existing: Vec<SchemaVersionRecord> = many(
            self.db
                .query("SELECT version FROM type::thing($t, $id) LIMIT 1;".to_string())
                .bind(("t", schema_version.clone()))
                .bind(("id", "current"))
                .await
                .map_err(surr)?,
        )
        .await?;
        if let Some(record) = existing.first() {
            if record.version > CURRENT_SCHEMA_VERSION {
                return Err(SwarmsError::Storage(format!(
                    "swarms schema version {} is newer than supported {}",
                    record.version, CURRENT_SCHEMA_VERSION
                )));
            }
        }
        for table in tables {
            let name = self.table(table);
            let resp = self
                .db
                .query(format!("DEFINE TABLE IF NOT EXISTS {name} SCHEMALESS;"))
                .await
                .map_err(surr)?;
            resp.check().map_err(surr)?;
        }
        // Lookup indexes.
        let indexes = [
            ("agent", "name"),
            ("conversation", "run_id"),
            ("run", "swarm_type"),
            ("run_event", "run_id"),
            ("memory", "agent_name"),
        ];
        for (table, field) in indexes {
            let t = self.table(table);
            let idx = format!("{}_{field}_idx", self.table("idx"));
            let resp = self
                .db
                .query(format!(
                    "DEFINE INDEX IF NOT EXISTS {idx} ON TABLE {t} FIELDS {field};"
                ))
                .await
                .map_err(surr)?;
            resp.check().map_err(surr)?;
        }
        upsert(
            &self.db,
            &schema_version,
            "current",
            &SchemaVersionRecord {
                version: CURRENT_SCHEMA_VERSION,
            },
        )
        .await?;
        Ok(())
    }

    async fn put_agent(&self, agent: &AgentRecord) -> Result<()> {
        let table = self.table("agent");
        upsert(&self.db, &table, &agent.agent_id, agent).await
    }

    async fn get_agent(&self, agent_id: &str) -> Result<Option<AgentRecord>> {
        let table = self.table("agent");
        let resp = self
            .db
            .query("SELECT * FROM type::thing($t, $id) LIMIT 1")
            .bind(("t", table))
            .bind(("id", agent_id))
            .await
            .map_err(surr)?;
        one(resp).await
    }

    async fn find_agent_by_name(&self, name: &str) -> Result<Option<AgentRecord>> {
        let table = self.table("agent");
        let resp = self
            .db
            .query(format!(
                "SELECT * FROM {table} WHERE name = $name LIMIT 1;"
            ))
            .bind(("name", name))
            .await
            .map_err(surr)?;
        one(resp).await
    }

    async fn list_agents(&self) -> Result<Vec<AgentRecord>> {
        let table = self.table("agent");
        let resp = self
            .db
            .query(format!("SELECT * FROM {table};"))
            .await
            .map_err(surr)?;
        many(resp).await
    }

    async fn delete_agent(&self, agent_id: &str) -> Result<()> {
        let table = self.table("agent");
        let resp = self
            .db
            .query("DELETE type::thing($t, $id)")
            .bind(("t", table))
            .bind(("id", agent_id))
            .await
            .map_err(surr)?;
        resp.check().map_err(surr)?;
        Ok(())
    }

    async fn put_conversation(&self, conversation: &ConversationRecord) -> Result<()> {
        let table = self.table("conversation");
        upsert(&self.db, &table, &conversation.conversation_id, conversation).await
    }

    async fn get_conversation(
        &self,
        conversation_id: &str,
    ) -> Result<Option<ConversationRecord>> {
        let table = self.table("conversation");
        let resp = self
            .db
            .query("SELECT * FROM type::thing($t, $id) LIMIT 1")
            .bind(("t", table))
            .bind(("id", conversation_id))
            .await
            .map_err(surr)?;
        one(resp).await
    }

    async fn list_conversations(&self, limit: usize) -> Result<Vec<ConversationRecord>> {
        let table = self.table("conversation");
        let resp = self
            .db
            .query(format!(
                "SELECT * FROM {table} ORDER BY created_at DESC LIMIT {limit};"
            ))
            .await
            .map_err(surr)?;
        many(resp).await
    }

    async fn delete_conversation(&self, conversation_id: &str) -> Result<()> {
        let table = self.table("conversation");
        let resp = self
            .db
            .query("DELETE type::thing($t, $id)")
            .bind(("t", table))
            .bind(("id", conversation_id))
            .await
            .map_err(surr)?;
        resp.check().map_err(surr)?;
        Ok(())
    }

    async fn put_run(&self, run: &SwarmRunRecord) -> Result<()> {
        let table = self.table("run");
        upsert(&self.db, &table, &run.run_id, run).await
    }

    async fn update_run(
        &self,
        run_id: &str,
        state: RunState,
        output: Option<&str>,
        error: Option<&str>,
        usage: Option<serde_json::Value>,
    ) -> Result<()> {
        let table = self.table("run");
        let resp = self
            .db
            .query(
                "UPDATE type::thing($t, $id) SET \
                 state = $state, updated_at = time::now(), \
                 output = $output, error = $error, usage = $usage, \
                 finished_at = IF $state IN ['completed', 'failed', 'cancelled'] THEN time::now() END \
                 RETURN AFTER",
            )
            .bind(("t", table))
            .bind(("id", run_id))
            .bind(("state", state.as_str()))
            .bind(("output", output.map(|o| o.to_owned())))
            .bind(("error", error.map(|e| e.to_owned())))
            .bind(("usage", usage.unwrap_or(serde_json::Value::Null)))
            .await
            .map_err(surr)?;
        resp.check().map_err(surr)?;
        Ok(())
    }

    async fn get_run(&self, run_id: &str) -> Result<Option<SwarmRunRecord>> {
        let table = self.table("run");
        let resp = self
            .db
            .query("SELECT * FROM type::thing($t, $id) LIMIT 1")
            .bind(("t", table))
            .bind(("id", run_id))
            .await
            .map_err(surr)?;
        one(resp).await
    }

    async fn list_runs(
        &self,
        swarm_type: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SwarmRunRecord>> {
        let table = self.table("run");
        let resp = match swarm_type {
            Some(kind) => {
                self.db
                    .query(format!(
                        "SELECT * FROM {table} WHERE swarm_type = $kind ORDER BY created_at DESC LIMIT {limit};"
                    ))
                    .bind(("kind", kind))
                    .await
                    .map_err(surr)?
            }
            None => {
                self.db
                    .query(format!(
                        "SELECT * FROM {table} ORDER BY created_at DESC LIMIT {limit};"
                    ))
                    .await
                    .map_err(surr)?
            }
        };
        many(resp).await
    }

    async fn append_run_event(&self, event: &RunEventRecord) -> Result<()> {
        let table = self.table("run_event");
        upsert(&self.db, &table, &event.event_id, event).await
    }

    async fn list_run_events(&self, run_id: &str, limit: usize) -> Result<Vec<RunEventRecord>> {
        let table = self.table("run_event");
        self.select_where(
            format!(
                "SELECT * FROM {table} WHERE run_id = $run_id ORDER BY seq ASC LIMIT {limit};"
            ),
            vec![bound!("run_id", run_id.to_owned())],
        )
        .await
    }

    async fn put_artifact(&self, artifact: &ArtifactRecord) -> Result<()> {
        let table = self.table("artifact");
        upsert(&self.db, &table, &artifact.artifact_id, artifact).await
    }

    async fn list_artifacts(&self, run_id: &str) -> Result<Vec<ArtifactRecord>> {
        let table = self.table("artifact");
        self.select_where(
            format!("SELECT * FROM {table} WHERE run_id = $run_id;"),
            vec![bound!("run_id", run_id.to_owned())],
        )
        .await
    }

    async fn put_memory(&self, memory: &MemoryRecord) -> Result<()> {
        let table = self.table("memory");
        upsert(&self.db, &table, &memory.memory_id, memory).await
    }

    async fn search_memory(
        &self,
        agent_name: Option<&str>,
        query: &str,
        k: usize,
    ) -> Result<Vec<MemoryRecord>> {
        let table = self.table("memory");
        let mut rows: Vec<MemoryRecord> = match agent_name {
            Some(agent) => {
                self.select_where(
                    format!("SELECT * FROM {table} WHERE agent_name = $agent LIMIT 1000;"),
                    vec![bound!("agent", agent.to_owned())],
                )
                .await?
            }
            None => {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {table} LIMIT 1000;"))
                    .await
                    .map_err(surr)?;
                many(resp).await?
            }
        };
        let lowered = query.to_lowercase();
        let terms: Vec<&str> = lowered
            .split(|c: char| c.is_whitespace() || c == ',' || c == '_' || c == '.')
            .filter(|t| t.len() > 1)
            .collect();
        for row in rows.iter_mut() {
            let text = row.text.to_lowercase();
            let hits = terms
                .iter()
                .filter(|t| text.contains(**t))
                .count() as f64;
            row.score = if terms.is_empty() {
                0.0
            } else {
                hits / terms.len() as f64
            };
        }
        rows.retain(|row| row.score > 0.0);
        rows.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        rows.truncate(k);
        Ok(rows)
    }

    async fn delete_memory(&self, memory_id: &str) -> Result<()> {
        let table = self.table("memory");
        let resp = self
            .db
            .query("DELETE type::thing($t, $id)")
            .bind(("t", table))
            .bind(("id", memory_id))
            .await
            .map_err(surr)?;
        resp.check().map_err(surr)?;
        Ok(())
    }
}
