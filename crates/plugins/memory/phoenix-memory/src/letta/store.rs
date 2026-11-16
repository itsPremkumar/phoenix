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

#[derive(Clone)]
pub struct LettaStore {
    engine: SurrealEngine,
}

impl LettaStore {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    pub async fn open(config: &SurrealConfig) -> LettaResult<Self> {
        let engine = SurrealEngine::open(config).await?;
        let store = Self::new(engine);
        store.apply_schema().await?;
        Ok(store)
    }

    pub async fn open_in_memory() -> LettaResult<Self> {
        let engine = SurrealEngine::open_in_memory().await?;
        let store = Self::new(engine);
        store.apply_schema().await?;
        Ok(store)
    }

    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }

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

    pub async fn health_check(&self) -> LettaResult<()> {
        self.engine.health_check().await.map_err(|error| {
            LettaError::Storage(format!("the datastore is not answering: {error}"))
        })
    }

    pub fn blocks(&self) -> BlockStore {
        BlockStore::new(self.clone())
    }

    pub fn memfs(&self) -> MemFsStore {
        MemFsStore::new(self.clone())
    }

    pub fn subagents(&self) -> SubagentStore {
        SubagentStore::new(self.clone())
    }

    pub fn commands(&self) -> CommandStore {
        CommandStore::new(self.clone())
    }

    pub fn search(&self) -> MessageSearchStore {
        MessageSearchStore::new(self.clone())
    }

    pub fn dreaming(&self) -> DreamStore {
        DreamStore::new(self.clone())
    }

    pub fn mods(&self) -> ModStore {
        ModStore::new(self.clone())
    }
}
