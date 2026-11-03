//! The store the Letta layer keeps its state in.
//!
//! Everything here lives in SurrealDB. The store owns the engine, applies this
//! layer's schema on open, and hands out the per-domain stores.
//!
//! # Why the layer opens its own engine
//!
//! Phoenix's core storage is being ported from SQLite to SurrealDB one repository
//! at a time. The Letta layer does not wait for that port: it opens the engine
//! directly, applies the tables it needs, and works. The two share a database, not
//! a code path, so neither blocks the other.
//!
//! # Owner scoping
//!
//! Every record in this layer carries an `owner_id` and a `scope`. A read is always
//! for one owner and one scope, and a caller cannot widen either. The scoping is
//! applied in the query, not in Rust, so a query that forgot the filter would be
//! visible in review rather than quietly returning another owner's rows.

use crate::letta::blocks::BlockStore;
use crate::letta::commands::CommandStore;
use crate::letta::config::SurrealConfig;
use crate::letta::dreaming::DreamStore;
use crate::letta::engine::SurrealEngine;
use crate::letta::error::{LettaError, LettaResult};
use crate::letta::memfs::MemFsStore;
use crate::letta::mods::ModStore;
use crate::letta::search::MessageSearchStore;
use crate::letta::subagents::SubagentStore;

/// The store.
#[derive(Clone)]
pub struct LettaStore {
    engine: SurrealEngine,
}

impl LettaStore {
    /// Wrap an already-open engine.
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    /// Open the datastore described by `config` and bring this layer's schema up to
    /// date.
    ///
    /// The schema is applied on every open. Every statement in it is idempotent, so
    /// this is cheap on an existing database and never destroys data.
    pub async fn open(config: &SurrealConfig) -> LettaResult<Self> {
        let engine = SurrealEngine::open(config).await?;
        let store = Self::new(engine);
        store.apply_schema().await?;
        Ok(store)
    }

    /// Open an in-memory datastore. Used by the tests.
    pub async fn open_in_memory() -> LettaResult<Self> {
        let engine = SurrealEngine::open_in_memory().await?;
        let store = Self::new(engine);
        store.apply_schema().await?;
        Ok(store)
    }

    /// The engine underneath.
    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }

    /// Apply this layer's schema.
    pub async fn apply_schema(&self) -> LettaResult<()> {
        for statement in crate::letta::schema::all_statements() {
            self.engine
                .db()
                .query(statement)
                .await
                .map_err(|error| {
                    LettaError::Storage(format!("schema statement failed: {error}\n{statement}"))
                })?
                .check()
                .map_err(|error| {
                    LettaError::Storage(format!("schema statement failed: {error}\n{statement}"))
                })?;
        }
        Ok(())
    }

    /// Check that the datastore answers.
    pub async fn health_check(&self) -> LettaResult<()> {
        self.engine.health_check().await.map_err(|error| {
            LettaError::Storage(format!("the datastore is not answering: {error}"))
        })
    }

    /// The memory block store.
    pub fn blocks(&self) -> BlockStore {
        BlockStore::new(self.clone())
    }

    /// The memory filesystem store.
    pub fn memfs(&self) -> MemFsStore {
        MemFsStore::new(self.clone())
    }

    /// The subagent definition store.
    pub fn subagents(&self) -> SubagentStore {
        SubagentStore::new(self.clone())
    }

    /// The custom command store.
    pub fn commands(&self) -> CommandStore {
        CommandStore::new(self.clone())
    }

    /// The message search store.
    pub fn search(&self) -> MessageSearchStore {
        MessageSearchStore::new(self.clone())
    }

    /// The dreaming store.
    pub fn dreaming(&self) -> DreamStore {
        DreamStore::new(self.clone())
    }

    /// The mod store.
    pub fn mods(&self) -> ModStore {
        ModStore::new(self.clone())
    }
}
