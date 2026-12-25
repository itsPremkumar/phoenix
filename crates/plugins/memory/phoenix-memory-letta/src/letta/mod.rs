pub mod blocks;
pub mod commands;
pub mod config;
pub mod dreaming;
pub mod engine;
pub mod error;
pub mod frontmatter;
pub mod git;
pub mod glob;
pub mod memfs;
pub mod mods;
pub mod plugin;
pub mod schema;
pub mod search;
pub mod store;
pub mod subagents;
pub mod time;

use serde::{Deserialize, Serialize};

pub use crate::letta::time::now;
pub use blocks::{Actor, BlockEdit, BlockRevision, BlockStore, MemoryBlock};
pub use commands::{
    CommandCatalogue, CommandDefinition, CommandScope, CommandStore, Expansion, FileReader,
    RefusingFileReader, RefusingShellRunner, RootedFileReader, ShellRunner, Substitution,
    SubstitutionKind,
};
pub use config::{SurrealConfig, SurrealEndpoint};
pub use dreaming::{
    DreamCounter, DreamProposal, DreamProposalInput, DreamRun, DreamSettings, DreamState,
    DreamStore, DreamTrigger, ProposalState,
};
pub use engine::SurrealEngine;
pub use error::{LettaError, LettaResult};
pub use frontmatter::{Format, Frontmatter};
pub use glob::Glob;
pub use memfs::{
    build_index, context_files, is_memory_file, parse, project, validate_tree, FileCharacterLimit,
    Layout, MemFsStore, MemoryCommit, MemoryConstraints, MemoryFile, ValidationReport,
};
pub use mods::{
    Capability, InstalledMod, ModCommand, ModManifest, ModPanel, ModRegistry, ModSource, ModStore,
    ModTool,
};
pub use plugin::LettaPlugin;
pub use search::{
    MessageEntry, MessageHit, MessageSearchStore, SearchMode, SearchOutcome, SearchQuery,
};
pub use store::LettaStore;
pub use subagents::{
    built_in, built_in_definitions, discover as discover_subagents, BuiltIn, SubagentDefinition,
    SubagentSource, SubagentStore,
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
pub struct LettaService {
    store: LettaStore,
    layout: Layout,
    constraints: MemoryConstraints,
    settings: DreamSettings,
    memory_root: std::path::PathBuf,
}

impl LettaService {
    pub fn new(store: LettaStore) -> Self {
        Self {
            store,
            layout: Layout::RootMarker,
            constraints: MemoryConstraints::default(),
            settings: DreamSettings::default(),
            memory_root: default_memory_root(),
        }
    }

    pub fn store(&self) -> &LettaStore {
        &self.store
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    pub fn with_layout(mut self, layout: Layout) -> Self {
        self.layout = layout;
        self
    }

    pub fn constraints(&self) -> &MemoryConstraints {
        &self.constraints
    }

    pub fn with_constraints(mut self, constraints: MemoryConstraints) -> Self {
        self.constraints = constraints;
        self
    }

    pub fn settings(&self) -> &DreamSettings {
        &self.settings
    }

    pub fn with_settings(mut self, settings: DreamSettings) -> Self {
        self.settings = settings;
        self
    }

    pub fn memory_root(&self) -> &std::path::Path {
        &self.memory_root
    }

    pub fn with_memory_root(mut self, root: impl Into<std::path::PathBuf>) -> Self {
        self.memory_root = root.into();
        self
    }

    pub fn blocks(&self) -> BlockStore {
        self.store.blocks()
    }

    pub fn memfs(&self) -> MemFsStore {
        self.store.memfs()
    }

    pub fn subagents(&self) -> SubagentStore {
        self.store.subagents()
    }

    pub fn commands(&self) -> CommandStore {
        self.store.commands()
    }

    pub fn search(&self) -> MessageSearchStore {
        self.store.search()
    }

    pub fn dreaming(&self) -> DreamStore {
        self.store.dreaming()
    }

    pub fn mods(&self) -> ModStore {
        self.store.mods()
    }

    pub async fn health_check(&self) -> LettaResult<()> {
        self.store.health_check().await
    }

    pub async fn apply_schema(&self) -> LettaResult<()> {
        self.store.apply_schema().await
    }
}

pub fn default_memory_root() -> std::path::PathBuf {
    let home = std::env::var_os("PHOENIX_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
        });
    home.join(".phoenix").join("memory")
}

pub fn surreal_config(config: &phoenix_config::Config) -> SurrealConfig {
    let surreal = &config.database.surreal;
    let endpoint = match (&surreal.endpoint, &surreal.path) {
        (Some(url), _) if !url.is_empty() => SurrealEndpoint::Remote { url: url.clone() },
        (_, Some(path)) if !path.is_empty() => SurrealEndpoint::Local {
            path: std::path::PathBuf::from(path),
        },
        _ => SurrealEndpoint::from_environment().unwrap_or_else(|| SurrealEndpoint::Local {
            path: std::path::PathBuf::from(&config.database.url),
        }),
    };
    SurrealConfig {
        endpoint,
        namespace: surreal.namespace.clone(),
        database: surreal.database.clone(),
        username: surreal.username.clone(),
        password: surreal.password.clone(),
    }
}

pub async fn service_from_config(
    config: &phoenix_config::Config,
) -> Result<Option<LettaService>, LettaError> {
    if !config.letta.enabled {
        return Ok(None);
    }
    let store = LettaStore::open(&surreal_config(config)).await?;
    Ok(Some(configure_service(config, store)))
}

pub async fn service_from_shared_db(
    config: &phoenix_config::Config,
    db: crate::letta::engine::Db,
) -> Result<Option<LettaService>, LettaError> {
    if !config.letta.enabled {
        return Ok(None);
    }
    let engine = SurrealEngine::from_shared_db(db);
    let store = LettaStore::new(engine);
    store.apply_schema().await?;
    Ok(Some(configure_service(config, store)))
}

fn configure_service(config: &phoenix_config::Config, store: LettaStore) -> LettaService {
    let mut service = LettaService::new(store)
        .with_layout(layout_from_str(&config.letta.memory_layout))
        .with_constraints(constraints_from_config(&config.letta.memory_constraints))
        .with_settings(settings_from_config(&config.letta.dreaming));
    if let Some(root) = &config.letta.memory_root {
        service = service.with_memory_root(root.clone());
    }
    service
}

pub fn layout_from_str(value: &str) -> Layout {
    match value {
        "legacy_only" | "legacy-only" => Layout::LegacyOnly,
        "shared_memory" | "shared-memory" => Layout::SharedMemory,
        _ => Layout::RootMarker,
    }
}

pub fn constraints_from_config(
    config: &phoenix_config::LettaConstraintsConfig,
) -> MemoryConstraints {
    MemoryConstraints {
        version: 1,
        max_depth: Some(config.max_depth),
        max_file_characters: Some(config.max_file_characters),
        max_core_memory_characters: Some(config.max_core_memory_characters),
        file_character_limits: Vec::new(),
        read_only_files: config.read_only_files.clone(),
    }
}

pub fn settings_from_config(config: &phoenix_config::LettaDreamingConfig) -> DreamSettings {
    DreamSettings {
        enabled: config.enabled,
        trigger: dreaming::DreamTrigger::parse(&config.trigger)
            .unwrap_or(dreaming::DreamTrigger::Steps),
        interval_steps: config.interval_steps,
        on_compaction: config.on_compaction,
        review_before_apply: config.review_before_apply,
        max_proposals: config.max_proposals,
        scope: "workspace".to_string(),
        dream_model: DreamSettings::default().dream_model,
        auto_apply: DreamSettings::default().auto_apply,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerStatus {
    pub version: String,
    pub database: bool,
    pub layout: String,
    pub memory_root: String,
    pub capabilities: usize,
}

impl LettaService {
    pub async fn status(&self) -> LayerStatus {
        LayerStatus {
            version: VERSION.to_string(),
            database: self.health_check().await.is_ok(),
            layout: self.layout.as_str().to_string(),
            memory_root: self.memory_root().display().to_string(),
            capabilities: Capability::all().len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stateful_agent_can_attach_to_an_already_open_surreal_connection() {
        let primary = SurrealEngine::open_isolated().await.unwrap();
        let mut config = phoenix_config::Config::default();
        config.letta.enabled = true;

        let service = service_from_shared_db(&config, primary.db().clone())
            .await
            .unwrap()
            .expect("the enabled feature builds over the supplied connection");
        service.health_check().await.unwrap();
        primary.health_check().await.unwrap();

        let block = MemoryBlock {
            label: "shared-handle-check".into(),
            value: "written through the hosted service".into(),
            description: "test shared database identity".into(),
            limit: Some(256),
            read_only: false,
            version: 1,
            owner_id: "owner-a".into(),
            scope: "workspace".into(),
            metadata: None,
            created_at: now(),
            updated_at: now(),
        };
        service.blocks().put(&block).await.unwrap();
        let key = blocks::block_key(&block.owner_id, &block.scope, &block.label);
        let visible_from_primary: Option<serde_json::Value> =
            primary.db().select(("memory_block", key)).await.unwrap();
        assert!(visible_from_primary.is_some());
    }

    #[test]
    fn the_default_memory_root_is_under_the_phoenix_home() {
        let root = default_memory_root();
        assert!(root.ends_with("memory"), "{root:?}");
    }

    #[test]
    fn there_are_seven_capabilities() {
        assert_eq!(Capability::all().len(), 7);
    }
}
