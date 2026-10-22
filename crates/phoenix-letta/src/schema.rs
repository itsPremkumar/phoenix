//! The Letta layer's own tables, expressed in SurrealQL.
//!
//! Phoenix's storage crate owns the core schema — threads, messages, runs, memory
//! records. This module owns the tables the Letta layer adds, and nothing else. The
//! two sets live in the same database and never collide: the tables here are named
//! for what they hold, and the core's tables are named for what they hold too.
//!
//! # Why this layer owns its own schema
//!
//! The core schema is being ported from SQLite one repository at a time, and that
//! port is somebody else's work. A layer that added its tables to the core schema
//! would be editing a file that is being edited right now, and the two changes would
//! collide on every merge.
//!
//! SurrealDB does not need them to be in one place. A table is a table wherever it is
//! declared, and the engine enforces the same rules on all of them. So this layer
//! declares what it needs, applies it on open, and leaves the core alone.
//!
//! # Idempotence
//!
//! Every statement is written so that applying it to an existing database is a
//! no-op. The schema is applied on every open, and applying it must never destroy
//! data.
//!
//! # Record identity
//!
//! A memory block is identified by the triple *(owner, scope, label)*, and nothing
//! else. The record id is a digest of that triple, so a block can be fetched directly
//! without a scan, and two owners never collide on the same label. The triple is
//! also stored as fields, because a query that filters on it must not have to
//! re-derive it from the id.

/// The analyzer used by the full-text indexes.
///
/// It is the same analyzer the core schema declares: `blank` and `class` tokenize,
/// `lowercase` and `ascii` fold. Declaring it again is safe — `IF NOT EXISTS` makes
/// the statement a no-op when the core has already created it — and it means the
/// layer works even when it is opened against a database the core has not touched.
pub const ANALYZER: &str = "phoenix_prose";

/// The vector dimension Phoenix's local embedder produces.
pub const EMBEDDING_DIMENSION: usize = 384;

/// The table holding memory blocks.
pub const BLOCK_TABLE: &str = "memory_block";
/// The table holding the revision history of a memory block.
pub const BLOCK_REVISION_TABLE: &str = "memory_block_revision";
/// The table holding the projected memory filesystem.
pub const MEMFS_FILE_TABLE: &str = "memfs_file";
/// The table holding the commit history of the memory repository.
pub const MEMFS_COMMIT_TABLE: &str = "memfs_commit";
/// The table holding subagent definitions.
pub const SUBAGENT_TABLE: &str = "subagent_definition";
/// The table holding custom command definitions.
pub const COMMAND_TABLE: &str = "command_definition";
/// The table holding the searchable projection of a message.
pub const MESSAGE_SEARCH_TABLE: &str = "message_search";
/// The table holding the embedding of a message.
pub const MESSAGE_SEARCH_VECTOR_TABLE: &str = "message_search_vector";
/// The table holding a dreaming run.
pub const DREAM_RUN_TABLE: &str = "dream_run";
/// The table holding a proposal a dreaming run produced.
pub const DREAM_PROPOSAL_TABLE: &str = "dream_proposal";
/// The table holding an installed mod.
pub const MOD_TABLE: &str = "mod_manifest";
/// The table holding the mod event ledger.
pub const MOD_EVENT_TABLE: &str = "mod_event";

/// The statements that create the schema, in dependency order.
pub const SCHEMA: &[&str] = &[
    // ---------------------------------------------------------------- analyzers
    r#"
    DEFINE ANALYZER IF NOT EXISTS phoenix_prose
        TOKENIZERS blank, class
        FILTERS lowercase, ascii
    "#,
    // ------------------------------------------------------------- memory blocks
    r#"
    DEFINE TABLE IF NOT EXISTS memory_block SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS label ON TABLE memory_block TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE memory_block TYPE string;
    DEFINE FIELD IF NOT EXISTS description ON TABLE memory_block TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS limit ON TABLE memory_block TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS read_only ON TABLE memory_block TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS version ON TABLE memory_block TYPE int DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_block TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_block TYPE string;
    DEFINE FIELD IF NOT EXISTS metadata ON TABLE memory_block TYPE option<object>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_block TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_block TYPE string;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS memory_block_scope ON TABLE memory_block FIELDS owner_id, scope;
    DEFINE INDEX IF NOT EXISTS memory_block_label ON TABLE memory_block FIELDS owner_id, scope, label;
    "#,
    // ------------------------------------------------------- block revision history
    r#"
    DEFINE TABLE IF NOT EXISTS memory_block_revision SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS label ON TABLE memory_block_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS version ON TABLE memory_block_revision TYPE int;
    DEFINE FIELD IF NOT EXISTS value ON TABLE memory_block_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS author ON TABLE memory_block_revision TYPE string DEFAULT 'agent';
    DEFINE FIELD IF NOT EXISTS reason ON TABLE memory_block_revision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_block_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_block_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_block_revision TYPE string;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS memory_block_revision_lookup
        ON TABLE memory_block_revision FIELDS owner_id, scope, label, version;
    "#,
    // ------------------------------------------------------- the memory filesystem
    r#"
    DEFINE TABLE IF NOT EXISTS memfs_file SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS path ON TABLE memfs_file TYPE string;
    DEFINE FIELD IF NOT EXISTS content ON TABLE memfs_file TYPE string;
    DEFINE FIELD IF NOT EXISTS mode ON TABLE memfs_file TYPE string DEFAULT '100644';
    DEFINE FIELD IF NOT EXISTS content_hash ON TABLE memfs_file TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memfs_file TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memfs_file TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memfs_file TYPE string;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS memfs_file_path ON TABLE memfs_file FIELDS owner_id, scope, path;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS memfs_commit SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS commit_id ON TABLE memfs_commit TYPE string;
    DEFINE FIELD IF NOT EXISTS revision ON TABLE memfs_commit TYPE string;
    DEFINE FIELD IF NOT EXISTS message ON TABLE memfs_commit TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS author ON TABLE memfs_commit TYPE string DEFAULT 'agent';
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memfs_commit TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memfs_commit TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memfs_commit TYPE string;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS memfs_commit_lookup ON TABLE memfs_commit FIELDS owner_id, scope, created_at;
    "#,
    // ------------------------------------------------------------ subagent definitions
    r#"
    DEFINE TABLE IF NOT EXISTS subagent_definition SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS name ON TABLE subagent_definition TYPE string;
    DEFINE FIELD IF NOT EXISTS description ON TABLE subagent_definition TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS tools ON TABLE subagent_definition TYPE option<array<string>>;
    DEFINE FIELD IF NOT EXISTS model ON TABLE subagent_definition TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS memory_blocks ON TABLE subagent_definition TYPE option<array<string>>;
    DEFINE FIELD IF NOT EXISTS skills ON TABLE subagent_definition TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS system_prompt ON TABLE subagent_definition TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS source ON TABLE subagent_definition TYPE string DEFAULT 'file';
    DEFINE FIELD IF NOT EXISTS path ON TABLE subagent_definition TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS read_only ON TABLE subagent_definition TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS max_steps ON TABLE subagent_definition TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE subagent_definition TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE subagent_definition TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE subagent_definition TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE subagent_definition TYPE string;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS subagent_definition_scope
        ON TABLE subagent_definition FIELDS owner_id, scope, name;
    "#,
    // ---------------------------------------------------------- command definitions
    r#"
    DEFINE TABLE IF NOT EXISTS command_definition SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS name ON TABLE command_definition TYPE string;
    DEFINE FIELD IF NOT EXISTS description ON TABLE command_definition TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS argument_hint ON TABLE command_definition TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS body ON TABLE command_definition TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE command_definition TYPE string DEFAULT 'user';
    DEFINE FIELD IF NOT EXISTS path ON TABLE command_definition TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE command_definition TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE command_definition TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE command_definition TYPE string;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS command_definition_scope
        ON TABLE command_definition FIELDS owner_id, scope, name;
    "#,
    // -------------------------------------------------------------- message search
    r#"
    DEFINE TABLE IF NOT EXISTS message_search SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS message_id ON TABLE message_search TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE message_search TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE message_search TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE message_search TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS role ON TABLE message_search TYPE string DEFAULT 'user';
    DEFINE FIELD IF NOT EXISTS content ON TABLE message_search TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE message_search TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE message_search TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE message_search TYPE string;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS message_search_fts
        ON TABLE message_search
        FIELDS content
        FULLTEXT ANALYZER phoenix_prose
        BM25
        HIGHLIGHTS;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS message_search_scope
        ON TABLE message_search FIELDS owner_id, scope, created_at;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS message_search_thread
        ON TABLE message_search FIELDS thread_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS message_search_vector SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS message_id ON TABLE message_search_vector TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE message_search_vector TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE message_search_vector TYPE string;
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE message_search_vector TYPE array<float>;
    DEFINE FIELD IF NOT EXISTS embedding_dim ON TABLE message_search_vector TYPE int;
    DEFINE FIELD IF NOT EXISTS embedding_model ON TABLE message_search_vector TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE message_search_vector TYPE string;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS message_search_vector_hnsw
        ON TABLE message_search_vector
        FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    "#,
    // ------------------------------------------------------------------- dreaming
    r#"
    DEFINE TABLE IF NOT EXISTS dream_run SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE dream_run TYPE string;
    DEFINE FIELD IF NOT EXISTS trigger ON TABLE dream_run TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE dream_run TYPE string DEFAULT 'running';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE dream_run TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE dream_run TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE dream_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS steps ON TABLE dream_run TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS transcript_ref ON TABLE dream_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE dream_run TYPE string;
    DEFINE FIELD IF NOT EXISTS finished_at ON TABLE dream_run TYPE option<string>;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS dream_run_scope ON TABLE dream_run FIELDS owner_id, scope, started_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS dream_proposal SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS proposal_id ON TABLE dream_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE dream_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE dream_proposal TYPE string DEFAULT 'block';
    DEFINE FIELD IF NOT EXISTS label ON TABLE dream_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE dream_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE dream_proposal TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS state ON TABLE dream_proposal TYPE string DEFAULT 'proposed';
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE dream_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE dream_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE dream_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE dream_proposal TYPE string;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS dream_proposal_run ON TABLE dream_proposal FIELDS run_id, state;
    DEFINE INDEX IF NOT EXISTS dream_proposal_scope ON TABLE dream_proposal FIELDS owner_id, scope, state;
    "#,
    // ----------------------------------------------------------------------- mods
    r#"
    DEFINE TABLE IF NOT EXISTS mod_manifest SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS mod_id ON TABLE mod_manifest TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE mod_manifest TYPE string;
    DEFINE FIELD IF NOT EXISTS version ON TABLE mod_manifest TYPE string DEFAULT '0.0.0';
    DEFINE FIELD IF NOT EXISTS description ON TABLE mod_manifest TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS capabilities ON TABLE mod_manifest TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS source ON TABLE mod_manifest TYPE string DEFAULT 'file';
    DEFINE FIELD IF NOT EXISTS path ON TABLE mod_manifest TYPE string;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE mod_manifest TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS manifest ON TABLE mod_manifest TYPE object DEFAULT {};
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE mod_manifest TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE mod_manifest TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE mod_manifest TYPE string;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS mod_manifest_scope ON TABLE mod_manifest FIELDS owner_id, mod_id;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS mod_event SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS event_id ON TABLE mod_event TYPE string;
    DEFINE FIELD IF NOT EXISTS mod_id ON TABLE mod_event TYPE string;
    DEFINE FIELD IF NOT EXISTS event ON TABLE mod_event TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE mod_event TYPE option<object>;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE mod_event TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE mod_event TYPE string;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS mod_event_lookup ON TABLE mod_event FIELDS owner_id, mod_id, created_at;
    "#,
];

/// Every statement, in the order they must be applied.
pub fn all_statements() -> Vec<&'static str> {
    SCHEMA.to_vec()
}
