//! The Letta Code ecosystem, for Phoenix.
//!
//! Phoenix already has an agent with memory, skills, hooks, permissions,
//! automations and a knowledge graph. This crate is the layer that makes those
//! things work the way the *stateful agent* literature says they should work —
//! memory the agent owns and edits, a context it can rearrange, a filesystem of
//! memories with a history, subagents with their own identity, and a background
//! pass that turns a conversation into a lesson.
//!
//! # What is here
//!
//! | Module | What it is |
//! |---|---|
//! | [`blocks`] | **Memory blocks.** Named, bounded, versioned pieces of the agent's standing context. The agent may write them; the operator may lock them. |
//! | [`memfs`] | **MemFS.** The memory filesystem: blocks projected to Markdown with a header, an index, a directory hierarchy, and the constraints that keep the context finite. |
//! | [`git`] | **The memory repository.** A git repository behind the filesystem, so memory has a history and a diff. |
//! | [`subagents`] | **Subagents.** Seven built-in kinds and file-defined custom ones, each with its own prompt, model, tools and memory blocks. |
//! | [`commands`] | **Custom commands.** Markdown files that become prompts, with argument, shell and file substitutions. |
//! | [`search`] | **Message search.** Full-text, vector and hybrid search over the whole transcript. |
//! | [`dreaming`] | **Dreaming.** The background consolidation pass, with proposals and an explicit apply. |
//! | [`mods`] | **Mods.** The harness's extension points, with capabilities that are granted and never inferred. |
//! | [`frontmatter`] | The header format the memory files and the subagent files share. |
//! | [`glob`] | The repo-relative glob the read-only rules and the per-file limits use. |
//!
//! # The two rules this crate holds to
//!
//! **A limit is enforced where it is written down.** A block's limit is in the
//! block, a file's limit is in the constraints, a subagent's depth is in the
//! depth. A rule that lives in one place and is checked in another is a rule that
//! will be checked in the wrong place eventually.
//!
//! **A write that changes what the agent believes is reviewed.** A dream proposes;
//! it does not write. A mod declares; it does not widen its own authority. A
//! command substitutes; it does not decide what may be substituted. The agent
//! controls the parts of its own context that are supposed to be the agent's, and
//! every other part of the world is somebody else's to change.
//!
//! # The database
//!
//! Everything here lives in SurrealDB, which is Phoenix's primary store. The
//! tables this crate declares are in [`schema`], and the engine that applies them
//! is in [`engine`].
//!
//! The layer owns its namespaced schema and typed queries. In server composition it wraps the
//! already-open primary SurrealDB connection; standalone compatibility entry points can still
//! open the engine from the shared Phoenix database configuration. It never creates a second
//! database authority for these records.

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
    DreamCounter, DreamProposal, DreamRun, DreamSettings, DreamState, DreamStore, DreamTrigger,
    ProposalState,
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

/// The version of the Letta layer.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Everything the layer offers, in one place.
///
/// This is the facade the API and the CLI talk to. It owns the store and it owns
/// the *paths* — where the memory repository lives, where the project's commands
/// live, where the user's commands live — because those are the decisions that
/// have to be the same everywhere or the agent will see two different worlds
/// depending on which surface asked.
#[derive(Clone)]
pub struct LettaService {
    store: LettaStore,
    layout: Layout,
    constraints: MemoryConstraints,
    settings: DreamSettings,
    memory_root: std::path::PathBuf,
}

impl LettaService {
    /// Build the service.
    pub fn new(store: LettaStore) -> Self {
        Self {
            store,
            layout: Layout::RootMarker,
            constraints: MemoryConstraints::default(),
            settings: DreamSettings::default(),
            memory_root: default_memory_root(),
        }
    }

    /// The store underneath.
    pub fn store(&self) -> &LettaStore {
        &self.store
    }

    /// The memory filesystem layout.
    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// Set the memory filesystem layout.
    pub fn with_layout(mut self, layout: Layout) -> Self {
        self.layout = layout;
        self
    }

    /// The constraints the memory filesystem is held to.
    pub fn constraints(&self) -> &MemoryConstraints {
        &self.constraints
    }

    /// Set the constraints.
    pub fn with_constraints(mut self, constraints: MemoryConstraints) -> Self {
        self.constraints = constraints;
        self
    }

    /// The dreaming settings.
    pub fn settings(&self) -> &DreamSettings {
        &self.settings
    }

    /// Set the dreaming settings.
    pub fn with_settings(mut self, settings: DreamSettings) -> Self {
        self.settings = settings;
        self
    }

    /// Where the memory repository lives.
    pub fn memory_root(&self) -> &std::path::Path {
        &self.memory_root
    }

    /// Set where the memory repository lives.
    pub fn with_memory_root(mut self, root: impl Into<std::path::PathBuf>) -> Self {
        self.memory_root = root.into();
        self
    }

    /// The memory block store.
    pub fn blocks(&self) -> BlockStore {
        self.store.blocks()
    }

    /// The memory filesystem store.
    pub fn memfs(&self) -> MemFsStore {
        self.store.memfs()
    }

    /// The subagent store.
    pub fn subagents(&self) -> SubagentStore {
        self.store.subagents()
    }

    /// The command store.
    pub fn commands(&self) -> CommandStore {
        self.store.commands()
    }

    /// The message search store.
    pub fn search(&self) -> MessageSearchStore {
        self.store.search()
    }

    /// The dreaming store.
    pub fn dreaming(&self) -> DreamStore {
        self.store.dreaming()
    }

    /// The mod store.
    pub fn mods(&self) -> ModStore {
        self.store.mods()
    }

    /// Check that the datastore answers.
    pub async fn health_check(&self) -> LettaResult<()> {
        self.store.health_check().await
    }

    /// Apply the schema, so a fresh database is usable.
    pub async fn apply_schema(&self) -> LettaResult<()> {
        self.store.apply_schema().await
    }
}

/// The default place the memory repository lives.
///
/// It is under the Phoenix home directory, beside the rest of Phoenix's state,
/// because the memory belongs to Phoenix and not to the project it happens to be
/// working on.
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

/// Build the datastore configuration from Phoenix's own configuration.
///
/// The layer reads the same `[database]` section the rest of Phoenix does, so an
/// installation that names a namespace names it once. A local path means Phoenix
/// owns the datastore; an endpoint means a server owns it, and Phoenix connects.
pub fn surreal_config(config: &phoenix_config::Config) -> SurrealConfig {
    let surreal = &config.database.surreal;
    let endpoint = match (&surreal.endpoint, &surreal.path) {
        (Some(url), _) if !url.is_empty() => SurrealEndpoint::Remote { url: url.clone() },
        (_, Some(path)) if !path.is_empty() => SurrealEndpoint::Local {
            path: std::path::PathBuf::from(path),
        },
        _ => SurrealEndpoint::Local {
            path: std::path::PathBuf::from(&config.database.url),
        },
    };
    SurrealConfig {
        endpoint,
        namespace: surreal.namespace.clone(),
        database: surreal.database.clone(),
        username: surreal.username.clone(),
        password: surreal.password.clone(),
    }
}

/// Build the service from Phoenix's own configuration.
///
/// The layer is only built when it is enabled. An installation that did not turn
/// it on gets `None` rather than a service that opens a store nobody asked for.
pub async fn service_from_config(
    config: &phoenix_config::Config,
) -> Result<Option<LettaService>, LettaError> {
    if !config.letta.enabled {
        return Ok(None);
    }
    let store = LettaStore::open(&surreal_config(config)).await?;
    Ok(Some(configure_service(config, store)))
}

/// Build the configured stateful-agent service over a SurrealDB connection already opened by
/// Phoenix's primary storage composition. This keeps every subsystem in the same selected
/// namespace/database and avoids a second SurrealKV lock or remote connection.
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

fn configure_service(
    config: &phoenix_config::Config,
    store: LettaStore,
) -> LettaService {
    let mut service = LettaService::new(store)
        .with_layout(layout_from_str(&config.letta.memory_layout))
        .with_constraints(constraints_from_config(&config.letta.memory_constraints))
        .with_settings(settings_from_config(&config.letta.dreaming));
    if let Some(root) = &config.letta.memory_root {
        service = service.with_memory_root(root.clone());
    }
    service
}

/// Read the layout from its name.
pub fn layout_from_str(value: &str) -> Layout {
    match value {
        "legacy_only" | "legacy-only" => Layout::LegacyOnly,
        "shared_memory" | "shared-memory" => Layout::SharedMemory,
        _ => Layout::RootMarker,
    }
}

/// Build the constraints from the configuration.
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

/// Build the dreaming settings from the configuration.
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
    }
}

/// The state of the whole layer, as the health endpoint reports it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerStatus {
    /// The layer's version.
    pub version: String,
    /// Whether the datastore answers.
    pub database: bool,
    /// The memory filesystem layout.
    pub layout: String,
    /// The memory block store's schema version marker.
    pub memory_root: String,
    /// How many capabilities a mod may hold.
    pub capabilities: usize,
}

impl LettaService {
    /// Report the state of the layer.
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
        let primary = SurrealEngine::open_in_memory().await.unwrap();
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
        let visible_from_primary: Option<serde_json::Value> = primary
            .db()
            .select(("memory_block", key))
            .await
            .unwrap();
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
