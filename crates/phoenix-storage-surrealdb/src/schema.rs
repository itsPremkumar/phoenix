//! The Phoenix schema, expressed in SurrealQL.
//!
//! SurrealDB is Phoenix's primary database. This module is the single definition of
//! what Phoenix's data looks like there, and it is the *only* place a table or an index
//! is declared. Everything else in this crate reads these names.
//!
//! # How the schema is organised
//!
//! Phoenix's data falls into four groups, and each gets the SurrealDB feature that
//! suits it best rather than being forced into one shape.
//!
//! | Group | Tables | SurrealDB feature it uses |
//! |---|---|---|
//! | The durable record | `memory_item`, `thread`, `message`, `run`, `goal`, `task`, … | `DEFINE TABLE … SCHEMAFULL` with `DEFINE FIELD … TYPE` and `ASSERT` |
//! | The knowledge graph | `memory_rel` | Record links and `RELATE`, so the graph is a first-class traversal rather than a join |
//! | The derived indexes | `memory_vector` | A separate table carrying the HNSW index, so the embedding model can change without touching the record |
//! | The event journal | `run_event`, `audit_event` | `CHANGEFEED`, so a change can be replayed by versionstamp rather than by re-reading a table |
//!
//! # Two rules the schema follows
//!
//! 1. **A record's identity is a string Phoenix already has.** Phoenix uses UUIDs
//!    everywhere, so the record id is `table:uuid` and no id is ever re-minted.
//! 2. **The vector lives apart from the record.** The record is authoritative; the
//!    vector is derived and can be rebuilt. This is the same rule Phoenix already
//!    applies to its full-text index, and it is why `memory_vector` can carry a
//!    `HNSW` index at a fixed dimension without the record being coupled to an
//!    embedding model.
//!
//! # Idempotence
//!
//! Every statement is written so that applying the schema to an existing database is a
//! no-op. `apply_schema` is called on every open, so it must never destroy data.
//!
//! # Record ids
//!
//! Phoenix's identifiers are UUIDs, and a UUID contains hyphens. A hyphen is also
//! SurrealQL's graph arrow, so `memory_item:6f1c…-…` does not parse: the parser reads
//! the hyphen as the start of a relation. The escape is `⟨…⟩` or backticks.
//!
//! **The implementation therefore never writes a record id into a query string.** It
//! uses the SDK's typed entry points, `db.create((table, id))` and
//! `db.upsert((table, id))`, and the `RecordId` type, all of which escape correctly. A
//! hand-built SurrealQL string with an interpolated id is a bug waiting to happen.

/// The vector dimension Phoenix's local embedder produces.
///
/// The hashing embedder defaults to 384 dimensions, and the HNSW index is declared at
/// that size. A different embedding model is a different deployment and gets its own
/// index.
pub const EMBEDDING_DIMENSION: usize = 384;

/// The record id of a memory record.
pub const MEMORY_TABLE: &str = "memory_item";
/// The table carrying the derived vectors.
pub const MEMORY_VECTOR_TABLE: &str = "memory_vector";
/// The table carrying the knowledge-graph edges.
pub const MEMORY_RELATION_TABLE: &str = "memory_rel";
/// The table carrying a retrieval trace.
pub const MEMORY_TRACE_TABLE: &str = "memory_recall_trace";
/// The table carrying a pending consolidation proposal.
pub const MEMORY_PROPOSAL_TABLE: &str = "memory_proposal";
/// The table carrying a detected contradiction.
pub const MEMORY_CONFLICT_TABLE: &str = "memory_conflict";
/// The table holding engine and schema metadata.
pub const META_TABLE: &str = "phoenix_meta";

/// The analyzer used by the memory and session full-text indexes.
///
/// `blank` and `class` tokenize on whitespace and on word classes, and `lowercase` and
/// `ascii` fold case. These are the four tokenizers and four filters SurrealDB 3.3.4
/// accepts in an analyzer definition; the CJK tokenizers are behind the crate's `cjk`
/// feature and are used by the session index, where the corpus is mixed script.
pub const ANALYZER: &str = "phoenix_prose";

/// The statements that create the schema, in dependency order.
///
/// The order matters: a table must exist before a field or an index refers to it.
pub const SCHEMA: &[&str] = &[
    // ---------------------------------------------------------------- analyzers
    r#"
    DEFINE ANALYZER IF NOT EXISTS phoenix_prose
        TOKENIZERS blank, class
        FILTERS lowercase, ascii
    "#,
    // ------------------------------------------------------------------- meta
    r#"
    DEFINE TABLE IF NOT EXISTS phoenix_meta SCHEMAFULL;
    DEFINE FIELD IF NOT EXISTS key ON TABLE phoenix_meta TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE phoenix_meta TYPE option<string>;
    "#,
    // ---------------------------------------------------------- memory records
    r#"
    DEFINE TABLE IF NOT EXISTS memory_item SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_item TYPE string;
    DEFINE FIELD IF NOT EXISTS memory_type ON TABLE memory_item TYPE string
        ASSERT $value IN [
            'working','episodic','semantic','procedural','prospective',
            'short_term','long_term','conversational','summary','goal','task',
            'preference','project','workspace','agent','shared','knowledge',
            'temporal','event','sensory','parametric','reflective','note','declarative'
        ];
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_item TYPE string DEFAULT 'semantic';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_item TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_item TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS key ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_item TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tags ON TABLE memory_item TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS source_kind ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS source_ref ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE memory_item TYPE number DEFAULT 0
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS salience ON TABLE memory_item TYPE number DEFAULT 0
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS importance ON TABLE memory_item TYPE number DEFAULT 0
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS uncertainty ON TABLE memory_item TYPE number DEFAULT 0
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS affect ON TABLE memory_item TYPE object
        DEFAULT { valence: 0, arousal: 0, label: 'neutral' };
    DEFINE FIELD IF NOT EXISTS state ON TABLE memory_item TYPE string DEFAULT 'active'
        ASSERT $value IN [
            'active','dormant','superseded','refuted','expired','archived','candidate'
        ];
    DEFINE FIELD IF NOT EXISTS provenance ON TABLE memory_item TYPE array<object> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS valid_from ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS valid_to ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS observed_at ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS accessed_at ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS access_count ON TABLE memory_item TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS success_count ON TABLE memory_item TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS failure_count ON TABLE memory_item TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS last_reinforced_at ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_item TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_item TYPE datetime;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS content_hash ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS superseded_by ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS metadata ON TABLE memory_item TYPE option<object>;
    DEFINE FIELD IF NOT EXISTS search_text ON TABLE memory_item TYPE string
        VALUE string::concat($value, ' ', $parent.summary);
    "#,
    // The full-text index over the record's prose.
    r#"
    DEFINE INDEX IF NOT EXISTS memory_item_fts
        ON TABLE memory_item
        FIELDS search_text
        FULLTEXT ANALYZER phoenix_prose
        BM25
        HIGHLIGHTS;
    "#,
    // The scope and type indexes, for the tree view and the typed listings.
    r#"
    DEFINE INDEX IF NOT EXISTS memory_item_scope ON TABLE memory_item FIELDS scope, memory_type;
    DEFINE INDEX IF NOT EXISTS memory_item_owner ON TABLE memory_item FIELDS owner_id;
    DEFINE INDEX IF NOT EXISTS memory_item_key ON TABLE memory_item FIELDS scope, key;
    DEFINE INDEX IF NOT EXISTS memory_item_expiry ON TABLE memory_item FIELDS expires_at;
    "#,
    // ------------------------------------------------------- the vector table
    r#"
    DEFINE TABLE IF NOT EXISTS memory_vector SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_vector TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_vector TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_vector TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE memory_vector TYPE array<float>;
    DEFINE FIELD IF NOT EXISTS embedding_dim ON TABLE memory_vector TYPE int;
    DEFINE FIELD IF NOT EXISTS embedding_model ON TABLE memory_vector TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS content_hash ON TABLE memory_vector TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_vector TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS memory_vector_hnsw
        ON TABLE memory_vector
        FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    "#,
    // -------------------------------------------------- the knowledge graph
    //
    // The edge table is deliberately **not** `SCHEMAFULL`, and `in` and `out` are
    // deliberately **not** declared. SurrealDB stores an edge as a *relation* record,
    // and a `SCHEMAFULL` table or a `TYPE record` constraint turns that into a normal
    // record, which then cannot be read back: the engine answers "found record, which
    // is a relation, but expected a NORMAL". Leaving the table schemaless lets the
    // engine own the edge's shape, and the edge's own fields are declared normally.
    r#"
    DEFINE TABLE IF NOT EXISTS memory_rel;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_rel TYPE string DEFAULT 'related';
    DEFINE FIELD IF NOT EXISTS weight ON TABLE memory_rel TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS valid_from ON TABLE memory_rel TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS valid_to ON TABLE memory_rel TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_rel TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS memory_rel_out ON TABLE memory_rel FIELDS out, kind;
    DEFINE INDEX IF NOT EXISTS memory_rel_in ON TABLE memory_rel FIELDS in, kind;
    "#,
    // ------------------------------------------------------ retrieval traces
    r#"
    DEFINE TABLE IF NOT EXISTS memory_recall_trace SCHEMAFULL
        CHANGEFEED 3d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS trace_id ON TABLE memory_recall_trace TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_recall_trace TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_recall_trace TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS query ON TABLE memory_recall_trace TYPE string;
    DEFINE FIELD IF NOT EXISTS strategy ON TABLE memory_recall_trace TYPE string
        ASSERT $value IN ['lexical','vector','hybrid','fallback'];
    DEFINE FIELD IF NOT EXISTS tiers ON TABLE memory_recall_trace TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS hits ON TABLE memory_recall_trace TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS candidates ON TABLE memory_recall_trace TYPE array<object> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS signals ON TABLE memory_recall_trace TYPE array<object> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS duration_us ON TABLE memory_recall_trace TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_recall_trace TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS memory_recall_trace_scope ON TABLE memory_recall_trace FIELDS scope;
    DEFINE INDEX IF NOT EXISTS memory_recall_trace_created ON TABLE memory_recall_trace FIELDS created_at;
    "#,
    // ------------------------------------------------- consolidation proposals
    r#"
    DEFINE TABLE IF NOT EXISTS memory_proposal SCHEMAFULL
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS proposal_id ON TABLE memory_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_proposal TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE memory_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tags ON TABLE memory_proposal TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE memory_proposal TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS salience ON TABLE memory_proposal TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE memory_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS source_ids ON TABLE memory_proposal TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_proposal TYPE datetime;
    "#,
    // ---------------------------------------------------------- contradictions
    r#"
    DEFINE TABLE IF NOT EXISTS memory_conflict SCHEMAFULL
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS conflict_id ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_conflict TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS left_id ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS right_id ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS subject ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS resolved ON TABLE memory_conflict TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS kept_id ON TABLE memory_conflict TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_conflict TYPE datetime;
    "#,
];

/// The statements that create the transactional core.
///
/// The core is the part of Phoenix that must not lose a write and must not let two
/// workers claim the same thing. In SurrealDB that is enforced with record links and
/// `ON DELETE CASCADE`, not with a hand-written trigger.
pub const CORE_SCHEMA: &[&str] = &[
    r#"
    DEFINE TABLE IF NOT EXISTS thread SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS title ON TABLE thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE thread TYPE datetime;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS message SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE message TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE message TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE message TYPE string
        REFERENCE ON TABLE thread ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS role ON TABLE message TYPE string;
    DEFINE FIELD IF NOT EXISTS parts ON TABLE message TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tool_call_id ON TABLE message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tool_calls ON TABLE message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE message TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS message_thread ON TABLE message FIELDS thread_id, created_at;
    DEFINE INDEX IF NOT EXISTS message_run ON TABLE message FIELDS run_id;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS run SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE run TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE run TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE run TYPE string;
    DEFINE FIELD IF NOT EXISTS error ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE run TYPE datetime;
    DEFINE FIELD IF NOT EXISTS finished_at ON TABLE run TYPE option<datetime>;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS run_event SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE run_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE run_event TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE run TYPE string
        REFERENCE ON TABLE run ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE run_event TYPE number;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE run_event TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE run_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE run_event TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS run_event_run ON TABLE run_event FIELDS run_id, seq;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS goal SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE goal TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE goal TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS title ON TABLE goal TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE goal TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE goal TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE goal TYPE datetime;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS task SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE task TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE task TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE task TYPE option<string>
        REFERENCE ON TABLE goal ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS title ON TABLE task TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE task TYPE string;
    DEFINE FIELD IF NOT EXISTS role ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS lease_owner ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS lease_expires ON TABLE task TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS attempt ON TABLE task TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS result ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE task TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE task TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS task_state ON TABLE task FIELDS state, created_at;
    DEFINE INDEX IF NOT EXISTS task_goal ON TABLE task FIELDS goal_id;
    "#,
    // The task graph. The edges are record links, so the dependency walk is a
    // traversal and a delete of a task removes its edges with it. As with every
    // edge table, this one is schemaless and does not constrain `in` or `out`.
    r#"
    DEFINE TABLE IF NOT EXISTS task_dep;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE task_dep TYPE string DEFAULT 'depends_on';
    DEFINE FIELD IF NOT EXISTS weight ON TABLE task_dep TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE task_dep TYPE datetime;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS bot SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS name ON TABLE bot TYPE string;
    DEFINE FIELD IF NOT EXISTS role ON TABLE bot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE bot TYPE string DEFAULT 'active';
    DEFINE FIELD IF NOT EXISTS heartbeat_at ON TABLE bot TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE bot TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE bot TYPE datetime;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS swarm SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE swarm TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE swarm TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE swarm TYPE option<string>
        REFERENCE ON TABLE goal ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS state ON TABLE swarm TYPE string DEFAULT 'planning';
    DEFINE FIELD IF NOT EXISTS max_concurrency ON TABLE swarm TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE swarm TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE swarm TYPE datetime;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS swarm_member;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE swarm_member TYPE string DEFAULT 'member';
    DEFINE FIELD IF NOT EXISTS weight ON TABLE swarm_member TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE swarm_member TYPE datetime;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS approval SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE approval TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE approval TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS call_id ON TABLE approval TYPE string;
    DEFINE FIELD IF NOT EXISTS tool_name ON TABLE approval TYPE string;
    DEFINE FIELD IF NOT EXISTS arguments ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE approval TYPE string DEFAULT 'pending';
    DEFINE FIELD IF NOT EXISTS decided_by ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS decided_at ON TABLE approval TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE approval TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS approval_pending ON TABLE approval FIELDS state, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS audit_event SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE audit_event TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS subject ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE audit_event TYPE option<object>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE audit_event TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS audit_event_created ON TABLE audit_event FIELDS created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS kv SCHEMAFULL
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS key ON TABLE kv TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE kv TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE kv TYPE datetime;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS usage_record SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE usage_record TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE usage_record TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE usage_record TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS provider ON TABLE usage_record TYPE string;
    DEFINE FIELD IF NOT EXISTS model ON TABLE usage_record TYPE string;
    DEFINE FIELD IF NOT EXISTS tokens_in ON TABLE usage_record TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS tokens_out ON TABLE usage_record TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS cost_micros ON TABLE usage_record TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS latency_ms ON TABLE usage_record TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE usage_record TYPE datetime;
    "#,
];

/// The statements that create the event triggers.
///
/// SurrealDB events fire *after* the transaction commits, which is exactly the point
/// Phoenix needs: a side effect must never be able to fail a write it observes.
pub const EVENT_SCHEMA: &[&str] = &[
    r#"
    DEFINE EVENT IF NOT EXISTS memory_item_created ON TABLE memory_item
        WHEN $event = 'CREATE'
        THEN {
            -- A new memory record is always observable, so the trace table records
            -- that something entered the store even if nobody reads it yet.
            CREATE memory_recall_trace SET
                id = rand::uuid(),
                scope = 'system',
                query = '',
                strategy = 'fallback',
                tiers = ['created'],
                hits = [],
                candidates = [],
                signals = [{ signal: 'created', id: $after.id }],
                duration_us = 0,
                created_at = time::now()
        };
    "#,
    r#"
    DEFINE EVENT IF NOT EXISTS run_event_appended ON TABLE run_event
        WHEN $event = 'CREATE'
        THEN {
            -- The run's own state follows its event journal, so the journal is the
            -- source of truth and the run row is a projection of it.
            UPDATE $after.run_id SET updated_at = time::now();
        };
    "#,
];

/// Every statement, in the order they must be applied.
pub fn all_statements() -> Vec<&'static str> {
    let mut out = Vec::new();
    out.extend_from_slice(SCHEMA);
    out.extend_from_slice(CORE_SCHEMA);
    out.extend_from_slice(EVENT_SCHEMA);
    out
}
