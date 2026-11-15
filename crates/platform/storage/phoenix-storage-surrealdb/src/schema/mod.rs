//! The Phoenix schema, expressed in SurrealQL.
//!
//! This module is the single definition of what Phoenix's SurrealDB data looks like,
//! and it is the *only* place a table or an index is declared. Everything else in this
//! crate reads these names.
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
//! The cost of that guarantee is that `IF NOT EXISTS` also means a *changed* definition
//! never reaches a datastore that already has the old one. Editing an event, a field or
//! an index here changes new datastores only. A change to an existing definition needs
//! an explicit `DEFINE … OVERWRITE` (or a `REMOVE` followed by a `DEFINE`) applied once
//! by a migration, and the migration must be recorded so that it does not run twice.
//! Until that migration mechanism exists, treat this file as append-only: add
//! definitions freely, and change an existing one only alongside a migration.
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

/// Phoenix's current SurrealDB schema revision. Increment when an explicit
/// migration changes an already-created definition; additive `IF NOT EXISTS`
/// changes remain compatible with existing databases.
pub const SCHEMA_REVISION: u32 = 1;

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
/// The trace-layer relation (`session -> recalled -> memory_item`): one retrieval
/// event, recorded as a graph edge the ranker and the decay job can count. Part of
/// the agent-memory substrate (`docs/AGENTIC_MEMORY_SURREALDB_PLAN.md` §2.2).
pub const MEMORY_RECALLED_EDGE_TABLE: &str = "recalled";
/// The reconciliation relation (`memory_item -> uncertain_about -> memory_item`):
/// an uncertainty record's edge to each of the conflicting assertions it links.
/// Part of the agent-memory substrate (plan §2.3, the reconciliation pillar).
pub const MEMORY_UNCERTAIN_EDGE_TABLE: &str = "uncertain_about";
/// The substrate's association relation (`memory_item -> linked_to ->
/// memory_item`, plan §2.2): the `elaborates`/`contradicts`/`supports`/
/// `derives_from` edges the substrate recall walks as its graph signal.
pub const MEMORY_LINKED_EDGE_TABLE: &str = "linked_to";
/// The substrate's corroboration provenance relation (`memory_item ->
/// corroborated_by -> memory_item`, plan §2.3): one edge per corroborating
/// agent's provenance record, carrying `by_agent` — corroboration is never a
/// merge, so the provenance stays countable per distinct agent.
pub const MEMORY_CORROBORATION_EDGE_TABLE: &str = "corroborated_by";
/// The trace-layer endpoint table for retrieval sessions. It stays intentionally
/// empty: the `recalled` relation only needs the table to exist so the engine can
/// type the edge's `in` ids; a session record itself is never written.
pub const SESSION_TABLE: &str = "session";
/// The table carrying a pending consolidation plan and its review state.
pub const MEMORY_CONSOLIDATION_TABLE: &str = "memory_consolidation";
/// The table holding engine and schema metadata.
pub const META_TABLE: &str = "phoenix_meta";
/// The cross-session presence registry.
pub const SESSION_PEER_TABLE: &str = "session_peer";
/// Durable messages exchanged between Phoenix sessions.
pub const SESSION_MESSAGE_TABLE: &str = "session_message";
/// User-owned Phoenix projects.
pub const PROJECT_TABLE: &str = "phoenix_project";
/// Owner-scoped installation identities participating in the peer network.
pub const PEER_IDENTITY_TABLE: &str = "phoenix_peer_identity";
/// Owner-scoped single-use peer invitations.
pub const PEER_INVITE_TABLE: &str = "phoenix_peer_invite";
/// Owner-scoped peer pairing state.
pub const PEER_PAIRING_TABLE: &str = "phoenix_peer_pairing";
/// Owner-scoped message delivery receipts.
pub const PEER_RECEIPT_TABLE: &str = "phoenix_peer_receipt";
/// Durable feedback evidence collected by the learning endpoints.
pub const LEARNING_FEEDBACK_TABLE: &str = "learning_feedback";
/// Deterministic tool decision cache.
pub const LEARNING_DECISION_TABLE: &str = "learning_decision";
/// Legacy key/value beliefs exposed by the learning endpoints.
pub const LEARNING_BELIEF_TABLE: &str = "learning_belief";

// ---- the cognition superstructure (see docs/MEMORY_MATRIX_PLAN.md) -------
/// The bi-temporal entity knowledge graph: entity nodes.
pub const MEMORY_ENTITY_TABLE: &str = "memory_entity";
/// The bi-temporal entity knowledge graph: typed fact edges between entities.
pub const MEMORY_FACT_TABLE: &str = "memory_fact";
/// The reflection tree grown from consolidated episodes.
pub const MEMORY_REFLECTION_TABLE: &str = "memory_reflection";
/// A label-propagation community over the fact graph.
pub const MEMORY_COMMUNITY_TABLE: &str = "memory_community";
/// A distilled entity/user/bot/project profile.
pub const MEMORY_PROFILE_TABLE: &str = "memory_profile";
/// One agent's current affect (mood) state.
pub const MEMORY_AFFECT_TABLE: &str = "memory_affect_state";
/// A swarm's shared blackboard.
pub const MEMORY_BLACKBOARD_TABLE: &str = "memory_blackboard";
/// Per-strategy retrieval bandit statistics.
pub const MEMORY_BANDIT_TABLE: &str = "memory_bandit";
/// Usefulness feedback for one recall trace.
pub const MEMORY_FEEDBACK_TABLE: &str = "memory_recall_feedback";
/// A known unknown: something the agent knows it does not know.
pub const MEMORY_UNKNOWN_TABLE: &str = "memory_unknown";
/// A fired prospective-memory cue match.
pub const MEMORY_CUE_HIT_TABLE: &str = "memory_cue_hit";
/// A durable snapshot of the in-process sensory ring buffer.
pub const MEMORY_SENSORY_TABLE: &str = "memory_sensory_snapshot";
/// One page of an agent's paged working set.
pub const MEMORY_WORKING_PAGE_TABLE: &str = "memory_working_page";
/// A memory snapshot handed from one agent to another.
pub const MEMORY_HANDOFF_TABLE: &str = "memory_handoff";
/// The Voyager-style procedural skill library (phase 2).
pub const MEMORY_SKILL_TABLE: &str = "memory_skill";
/// Multi-resolution summary tree nodes (phase 2).
pub const MEMORY_HIERARCHY_TABLE: &str = "memory_hierarchy";
/// Theory-of-mind models between agents (phase 2).
pub const MEMORY_AGENT_MODEL_TABLE: &str = "memory_agent_model";
/// The confidence-calibration ledger (phase 2).
pub const MEMORY_CALIBRATION_TABLE: &str = "memory_calibration";
/// The fact-invalidation audit sink written by the schema event (phase 2).
pub const MEMORY_FACT_EVENT_TABLE: &str = "memory_fact_event";
/// The owner-scoped parametric registry: model/version/training provenance, kept
/// explicitly apart from retrievable records so Phoenix never queries learned
/// weights as if they were ordinary rows (roadmap §4.3).
pub const MEMORY_PARAMETRIC_REGISTRY_TABLE: &str = "memory_parametric_registry";

// ---------------------------------------------------------- the graph engine
//
// The Phoenix Graph Engine (see `GRAPH_ENGINEERING.md`) stores every stage of
// graph engineering here: documents, text-unit chunks, entities, bi-temporal
// relations, claims, communities and retrieval traces. Vectors live apart
// from their records, in the derived `graph_*_vec` tables, per the schema's
// standing rule.

/// An ingested source document.
pub const GRAPH_DOCUMENT_TABLE: &str = "graph_document";
/// A text unit — the atomic chunk an extraction reads.
pub const GRAPH_CHUNK_TABLE: &str = "graph_chunk";
/// The derived vector table over chunk text.
pub const GRAPH_CHUNK_VECTOR_TABLE: &str = "graph_chunk_vec";
/// A knowledge-graph entity (node).
pub const GRAPH_ENTITY_TABLE: &str = "graph_entity";
/// The derived vector table over entity name + description.
pub const GRAPH_ENTITY_VECTOR_TABLE: &str = "graph_entity_vec";
/// A knowledge-graph relation (edge), a SurrealDB relation table.
pub const GRAPH_RELATION_TABLE: &str = "graph_rel";
/// The derived vector table over relation facts.
pub const GRAPH_RELATION_VECTOR_TABLE: &str = "graph_rel_vec";
/// A claim (GraphRAG covariate) attached to the graph.
pub const GRAPH_CLAIM_TABLE: &str = "graph_claim";
/// Episode provenance: which chunk mentions which entity.
pub const GRAPH_MENTION_TABLE: &str = "graph_mentions";
/// A Leiden community at one level of the hierarchy.
pub const GRAPH_COMMUNITY_TABLE: &str = "graph_community";
/// Community membership, a SurrealDB relation table.
pub const GRAPH_MEMBER_TABLE: &str = "graph_member";
/// The retrieval audit trail.
pub const GRAPH_TRACE_TABLE: &str = "graph_query_trace";

/// The analyzer used by the memory and session full-text indexes.
///
/// `blank` and `class` tokenize on whitespace and on word classes, and `lowercase` and
/// `ascii` fold case. The analyzer definitions are centralized here and compiled
/// against the workspace-pinned SurrealDB 4 engine; the CJK tokenizers are behind the
/// crate's `cjk` feature and are used by the session index, where the corpus is mixed script.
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
    // The stem-matching analyzer behind the hybrid recall's full-text half
    // (`crates/platform/storage/phoenix-storage-surrealdb/src/recall.rs`). It shares
    // the prose tokenizers but stems each token with Snowball, so `recalling` and
    // `recalled` both hit `recall` under BM25. English is the corpus language of the
    // memory content the recall serves today; a different corpus language is a new
    // analyzer, not a change to this one (analyzers are append-only like the rest of
    // the schema).
    r#"
    DEFINE ANALYZER IF NOT EXISTS memory_text_analyzer
        TOKENIZERS blank, class
        FILTERS lowercase, snowball(english)
    "#,
    // ------------------------------------------------------------------- meta
    r#"
    DEFINE TABLE IF NOT EXISTS phoenix_meta SCHEMAFULL;
    DEFINE FIELD IF NOT EXISTS key ON TABLE phoenix_meta TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE phoenix_meta TYPE option<string>;
    "#,
    // ---------------------------------------------- cross-session messaging
    r#"
    DEFINE TABLE IF NOT EXISTS session_peer SCHEMAFULL;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE session_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS session_id ON TABLE session_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE session_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS working_directory ON TABLE session_peer TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS machine_id ON TABLE session_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS mode ON TABLE session_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE session_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS inbox_bound ON TABLE session_peer TYPE bool;
    DEFINE FIELD IF NOT EXISTS last_seen_at ON TABLE session_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE session_peer TYPE string;
    DEFINE INDEX IF NOT EXISTS session_peer_name ON TABLE session_peer COLUMNS name UNIQUE;
    DEFINE INDEX IF NOT EXISTS session_peer_session ON TABLE session_peer COLUMNS session_id;
    DEFINE TABLE IF NOT EXISTS session_message SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS from_session_id ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS to_session_id ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS from_name ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS to_name ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS body ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE session_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS sender_machine ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE session_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS read_at ON TABLE session_message TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS session_message_inbox ON TABLE session_message COLUMNS to_session_id, created_at;
    DEFINE INDEX IF NOT EXISTS session_message_status ON TABLE session_message COLUMNS to_session_id, status;
    "#,
    // Additive owner scoping and model-history receipts for existing inboxes.
    r#"
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE session_peer TYPE string DEFAULT 'local-user';
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE session_message TYPE string DEFAULT 'local-user';
    DEFINE FIELD IF NOT EXISTS transcript_message_id ON TABLE session_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS transcript_run_id ON TABLE session_message TYPE option<string>;
    DEFINE INDEX OVERWRITE session_peer_name ON TABLE session_peer COLUMNS owner_id, name UNIQUE;
    DEFINE INDEX IF NOT EXISTS session_message_owner_inbox ON TABLE session_message COLUMNS owner_id, to_session_id, status;
    "#,
    // ------------------------------------------------------------- projects
    r#"
    DEFINE TABLE IF NOT EXISTS phoenix_project SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE phoenix_project TYPE string;
    DEFINE FIELD IF NOT EXISTS description ON TABLE phoenix_project TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS constitution ON TABLE phoenix_project TYPE string;
    DEFINE FIELD IF NOT EXISTS phase ON TABLE phoenix_project TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_project TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_project TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE phoenix_project TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS archived_at ON TABLE phoenix_project TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS company_id ON TABLE phoenix_project TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS folder ON TABLE phoenix_project TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS presentation ON TABLE phoenix_project TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_project_owner_name ON TABLE phoenix_project COLUMNS owner_id, name UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_owner_created ON TABLE phoenix_project COLUMNS owner_id, created_at;
    "#,
    // -------------------------------------------------------------- peer network
    r#"
    DEFINE TABLE IF NOT EXISTS phoenix_peer_identity SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_peer_identity TYPE string;
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE phoenix_peer_identity TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_peer_identity TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE phoenix_peer_identity TYPE string;
    DEFINE FIELD IF NOT EXISTS addresses ON TABLE phoenix_peer_identity TYPE string;
    DEFINE FIELD IF NOT EXISTS transport_state ON TABLE phoenix_peer_identity TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_peer_identity TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE phoenix_peer_identity TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_peer_identity_owner_id ON TABLE phoenix_peer_identity COLUMNS owner_id, record_id UNIQUE;
    DEFINE TABLE IF NOT EXISTS phoenix_peer_invite SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_peer_invite TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_peer_invite TYPE string;
    DEFINE FIELD IF NOT EXISTS code ON TABLE phoenix_peer_invite TYPE string;
    DEFINE FIELD IF NOT EXISTS suggested_name ON TABLE phoenix_peer_invite TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_peer_invite TYPE string;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE phoenix_peer_invite TYPE string;
    DEFINE FIELD IF NOT EXISTS created_by ON TABLE phoenix_peer_invite TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_peer_invite TYPE string;
    DEFINE FIELD IF NOT EXISTS accepted_by ON TABLE phoenix_peer_invite TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS accepted_at ON TABLE phoenix_peer_invite TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_peer_invite_owner_code ON TABLE phoenix_peer_invite COLUMNS owner_id, code UNIQUE;
    DEFINE TABLE IF NOT EXISTS phoenix_peer_pairing SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_peer_pairing TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_peer_pairing TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_peer_pairing TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE phoenix_peer_pairing TYPE string;
    DEFINE FIELD IF NOT EXISTS hide_from_ui ON TABLE phoenix_peer_pairing TYPE bool;
    DEFINE FIELD IF NOT EXISTS paired_at ON TABLE phoenix_peer_pairing TYPE string;
    DEFINE FIELD IF NOT EXISTS revoked_at ON TABLE phoenix_peer_pairing TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS conversation_owner_id ON TABLE phoenix_peer_pairing TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS inbound_token_hash ON TABLE phoenix_peer_pairing TYPE option<string>;
    // Versioned AES-256-GCM envelope for the shared bearer, kept only for outbound
    // delivery. Plaintext is never returned by PeerPairingRow or any route body.
    DEFINE FIELD IF NOT EXISTS outbound_token ON TABLE phoenix_peer_pairing TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_peer_pairing_owner_peer ON TABLE phoenix_peer_pairing COLUMNS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_peer_pairing_owner_token ON TABLE phoenix_peer_pairing COLUMNS owner_id, inbound_token_hash;
    DEFINE TABLE IF NOT EXISTS phoenix_peer_receipt SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_peer_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_peer_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS message_id ON TABLE phoenix_peer_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS to_peer_id ON TABLE phoenix_peer_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_peer_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE phoenix_peer_receipt TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_peer_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE phoenix_peer_receipt TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_peer_receipt_owner_message_peer ON TABLE phoenix_peer_receipt COLUMNS owner_id, message_id, to_peer_id UNIQUE;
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
    DEFINE FIELD IF NOT EXISTS affect.valence ON TABLE memory_item TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS affect.arousal ON TABLE memory_item TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS affect.label ON TABLE memory_item TYPE string DEFAULT 'neutral';
    DEFINE FIELD IF NOT EXISTS state ON TABLE memory_item TYPE string DEFAULT 'active'
        ASSERT $value IN [
            'active','dormant','superseded','refuted','expired','archived','candidate'
        ];
    DEFINE FIELD IF NOT EXISTS provenance ON TABLE memory_item TYPE array<object> FLEXIBLE DEFAULT [];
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
    DEFINE FIELD IF NOT EXISTS metadata ON TABLE memory_item TYPE option<object> FLEXIBLE;
    DEFINE FIELD IF NOT EXISTS search_text ON TABLE memory_item TYPE string
        VALUE string::concat(content, ' ', summary, ' ', array::join(tags, ' '));
    "#,
    // Cognitive memory tiers are canonical Phoenix records with tier-specific
    // fields. Keep their source tables and identities intact during migration.
    r#"
    DEFINE TABLE IF NOT EXISTS memory_episodic SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_episodic TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_episodic TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_episodic TYPE string DEFAULT 'workspace';
    DEFINE FIELD IF NOT EXISTS trace ON TABLE memory_episodic TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_episodic TYPE string;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE memory_episodic TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS strength ON TABLE memory_episodic TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS sources ON TABLE memory_episodic TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_episodic TYPE datetime;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE memory_episodic TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_episodic_scope ON TABLE memory_episodic FIELDS owner_id, scope, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS memory_semantic SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_semantic TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_semantic TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_semantic TYPE string DEFAULT 'workspace';
    DEFINE FIELD IF NOT EXISTS subject ON TABLE memory_semantic TYPE string;
    DEFINE FIELD IF NOT EXISTS predicate ON TABLE memory_semantic TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS object ON TABLE memory_semantic TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_semantic TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE memory_semantic TYPE string DEFAULT 'asserted';
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE memory_semantic TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS sources ON TABLE memory_semantic TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_semantic TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_semantic TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS superseded_by ON TABLE memory_semantic TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS memory_semantic_scope ON TABLE memory_semantic FIELDS owner_id, scope, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS semantic_memory_conflict SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS evidence_id ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS subject ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS predicate ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS record_a ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS record_b ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE semantic_memory_conflict TYPE datetime;
    DEFINE INDEX IF NOT EXISTS semantic_memory_conflict_evidence ON TABLE semantic_memory_conflict FIELDS owner_id, evidence_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS semantic_memory_conflict_scope_created ON TABLE semantic_memory_conflict FIELDS owner_id, scope, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS memory_procedural SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_procedural TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_procedural TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_procedural TYPE string DEFAULT 'workspace';
    DEFINE FIELD IF NOT EXISTS skill_id ON TABLE memory_procedural TYPE string;
    DEFINE FIELD IF NOT EXISTS title ON TABLE memory_procedural TYPE string;
    DEFINE FIELD IF NOT EXISTS steps ON TABLE memory_procedural TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS success_count ON TABLE memory_procedural TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS failure_count ON TABLE memory_procedural TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_procedural TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_procedural TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_procedural_skill ON TABLE memory_procedural FIELDS owner_id, scope, skill_id UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS memory_working SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_working TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_working TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_working TYPE string DEFAULT 'workspace';
    DEFINE FIELD IF NOT EXISTS task_id ON TABLE memory_working TYPE string;
    DEFINE FIELD IF NOT EXISTS key ON TABLE memory_working TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE memory_working TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_working TYPE datetime;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE memory_working TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_working_key ON TABLE memory_working FIELDS owner_id, scope, task_id, key UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS memory_prospective SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_prospective TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_prospective TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_prospective TYPE string DEFAULT 'workspace';
    DEFINE FIELD IF NOT EXISTS intent ON TABLE memory_prospective TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE memory_prospective TYPE string DEFAULT 'pending';
    DEFINE FIELD IF NOT EXISTS trigger ON TABLE memory_prospective TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS due_at ON TABLE memory_prospective TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS source_id ON TABLE memory_prospective TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_prospective TYPE datetime;
    DEFINE FIELD IF NOT EXISTS completed_at ON TABLE memory_prospective TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_prospective_scope ON TABLE memory_prospective FIELDS owner_id, scope, state;
    DEFINE INDEX IF NOT EXISTS memory_prospective_proactive_due_v2 ON TABLE memory_prospective FIELDS owner_id, state, due_at;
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
    // The hybrid recall's own full-text half (`src/recall.rs`, integration plan §4
    // Play 1 + Play 7). It is a *second* search index, deliberately distinct from
    // `memory_item_fts` above: that one ranks `search_text` (content + summary +
    // tags) with the `phoenix_prose` analyzer for the RRF recall, this one ranks the
    // record's `content` alone with the stemming `memory_text_analyzer`, so the two
    // recalls rank different corpora with different tokenizers and never pick up each
    // other's index. The match predicate `content @0@ $q` in the recall resolves to
    // this index because it is the only full-text index on `content`.
    //
    // `project` is the additive half of the workspace/project tenancy stamp the
    // recall filters on. Records written before the stamp exist carry `NONE`, which
    // the recall's `($project = NONE OR project = $project)` predicate treats as
    // "unfiltered", so legacy records stay readable.
    r#"
    DEFINE FIELD IF NOT EXISTS project ON TABLE memory_item TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS memory_item_text_search
        ON TABLE memory_item
        FIELDS content
        FULLTEXT ANALYZER memory_text_analyzer
        BM25;
    "#,
    // ----------------------------- the agent-memory substrate (plan M1) -------
    //
    // `docs/AGENTIC_MEMORY_SURREALDB_PLAN.md` §2: the canonical record is the
    // EXISTING `memory_item` table, extended in place with the Agent-Memory pillar /
    // category / tri-temporal model. Every addition is `IF NOT EXISTS` idempotent, so
    // a datastore created before this block keeps working untouched:
    //
    // * `pillar`   — the trust stream the record belongs to (SurrealDB's five
    //   pillars). Legacy rows carry NONE, which the recall treats as "unclassified"
    //   rather than as a filter miss.
    // * `category` — the canonical memory category (episodic|identity|knowledge|
    //   context|instructions|uncertainty). `uncertainty` is the reconciliation
    //   category: a conflict is *stored*, never silently blended (plan §2.3).
    // * `trust`    — the stream trust weight the plan's recall blend consumes.
    // * `confidence` already exists on this table (`number DEFAULT 0` with a
    //   `0..=1` ASSERT); the substrate keeps it and its calibration floor is applied
    //   by the writer (`crate::memory_substrate`), which always stamps the value
    //   explicitly — so no `OVERWRITE` of the existing definition is needed.
    // * `asserted_at` / `valid_until` — the remaining tri-temporal stamps. They use
    //   this table's house datetime type (like `valid_from`/`valid_to` already on
    //   the table) so the engine compares them against `time::now()` natively; the
    //   API layer in `crate::memory_substrate` speaks RFC3339 strings and parses
    //   them at the boundary. `valid_from` already exists (datetime) and is reused.
    // * `supersedes` — the forward tri-temporal chain (new record -> the record it
    //   replaces). The existing `superseded_by` string stays the backward pointer;
    //   writers keep both in step.
    // * `source_span` — the verbatim episodic span (plan §2.1).
    // * `about` — the optional subject key reconciliation matches on (plan §2.3:
    //   "same subject, different content").
    //
    // The lifecycle `state` enum gains the two substrate states: `uncertain` (the
    // calibration gate / reconciliation records) and `forgotten` (the soft forget:
    // a record is never deleted, plan §2.4 Forgetter). The `OVERWRITE` only
    // *extends* the allowed set — every previously valid state stays valid.
    r#"
    DEFINE FIELD IF NOT EXISTS pillar ON TABLE memory_item TYPE string DEFAULT 'experiential'
        ASSERT $value IN [
            'authoritative','experiential','elaboration','reflection','consolidation'
        ];
    // `category` gained the three substrate categories `procedural` (executable
    // skill rows), `case` (problem->solution reuse) and `summary` (hierarchical
    // summary nodes) on top of plan §2.1's six. The `OVERWRITE` only *widens* the
    // accepted set — every previously valid category stays valid — which is the
    // same additive treatment the `state` field below already has.
    DEFINE FIELD OVERWRITE category ON TABLE memory_item TYPE string DEFAULT 'knowledge'
        ASSERT $value IN [
            'episodic','identity','knowledge','context','instructions','uncertainty',
            'procedural','case','summary'
        ];
    DEFINE FIELD IF NOT EXISTS trust ON TABLE memory_item TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS asserted_at ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS valid_until ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS supersedes ON TABLE memory_item TYPE option<record>;
    DEFINE FIELD IF NOT EXISTS source_span ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS about ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD OVERWRITE state ON TABLE memory_item TYPE string DEFAULT 'active'
        ASSERT $value IN [
            'active','dormant','superseded','refuted','expired','archived','candidate',
            'uncertain','forgotten','derived'
        ];
    "#,
    // The substrate read paths: the pillar/category/state composite behind the
    // recall's substrate filters, and the `valid_until` index behind the
    // "what is still true" predicate. Reversible with REMOVE INDEX IF EXISTS.
    r#"
    DEFINE INDEX IF NOT EXISTS memory_item_substrate
        ON TABLE memory_item FIELDS owner_id, pillar, category, state;
    DEFINE INDEX IF NOT EXISTS memory_item_valid_until
        ON TABLE memory_item FIELDS valid_until;
    "#,
    // The trace layer (plan §2.2): retrievals are graph edges, not log lines.
    // `session -> recalled -> memory_item` carries the query text, the hit's rank
    // and the moment; the count of a record's recent incoming edges is its
    // reinforcement signal, and the count of records with none past their half-life
    // is the Forgetter job's decay input. The `session` table is defined only so the
    // relation's `in` endpoint is typed; sessions themselves are not stored here.
    r#"
    DEFINE TABLE IF NOT EXISTS session SCHEMAFULL PERMISSIONS NONE;
    DEFINE TABLE IF NOT EXISTS recalled TYPE RELATION IN session OUT memory_item
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS at ON TABLE recalled TYPE datetime;
    DEFINE FIELD IF NOT EXISTS query ON TABLE recalled TYPE string;
    DEFINE FIELD IF NOT EXISTS rank ON TABLE recalled TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE recalled TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE recalled TYPE string DEFAULT 'global';
    DEFINE INDEX IF NOT EXISTS recalled_out ON TABLE recalled FIELDS out, at;
    DEFINE INDEX IF NOT EXISTS recalled_in ON TABLE recalled FIELDS in;
    "#,
    // Reconciliation edges (plan §2.3): an uncertainty record points at EACH of the
    // conflicting assertions it links (`supersedes` stays NONE on it — a conflict
    // replaces nothing).
    r#"
    DEFINE TABLE IF NOT EXISTS uncertain_about TYPE RELATION IN memory_item OUT memory_item
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE uncertain_about TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE uncertain_about TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE uncertain_about TYPE datetime;
    DEFINE INDEX IF NOT EXISTS uncertain_about_out ON TABLE uncertain_about FIELDS out;
    DEFINE INDEX IF NOT EXISTS uncertain_about_in ON TABLE uncertain_about FIELDS in;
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
    // The edge table is a native SurrealDB relation with typed endpoints. It remains
    // schemaless so SurrealDB owns `in` and `out`, while Phoenix declares its edge
    // properties normally.
    r#"
    DEFINE TABLE IF NOT EXISTS memory_rel TYPE RELATION IN memory_item OUT memory_item;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_rel TYPE string DEFAULT 'related';
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_rel TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_rel TYPE string;
    DEFINE FIELD IF NOT EXISTS weight ON TABLE memory_rel TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS metadata ON TABLE memory_rel TYPE string DEFAULT '{}';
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
    DEFINE FIELD IF NOT EXISTS candidates ON TABLE memory_recall_trace TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS signals ON TABLE memory_recall_trace TYPE array<object> FLEXIBLE DEFAULT [];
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
    DEFINE FIELD IF NOT EXISTS proposal_json ON TABLE memory_proposal TYPE option<string>;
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
    DEFINE FIELD IF NOT EXISTS predicate ON TABLE memory_conflict TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS record_a ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS record_b ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS subject ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS resolved ON TABLE memory_conflict TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS kept_id ON TABLE memory_conflict TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE memory_conflict TYPE string DEFAULT 'open';
    DEFINE FIELD IF NOT EXISTS resolution ON TABLE memory_conflict TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_conflict TYPE datetime;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE memory_conflict TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_conflict_id ON TABLE memory_conflict FIELDS conflict_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_conflict_scope_status ON TABLE memory_conflict FIELDS scope, status;
    DEFINE INDEX IF NOT EXISTS memory_conflict_owner_scope ON TABLE memory_conflict FIELDS owner_id, scope;
    "#,
    // ------------------------------------------------ consolidation lifecycle
    r#"
    DEFINE TABLE IF NOT EXISTS memory_consolidation SCHEMAFULL
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS proposal_id ON TABLE memory_consolidation TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_consolidation TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_consolidation TYPE string;
    DEFINE FIELD IF NOT EXISTS plan ON TABLE memory_consolidation TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE memory_consolidation TYPE string
        ASSERT $value IN ['pending', 'applied', 'rejected'];
    DEFINE FIELD IF NOT EXISTS note ON TABLE memory_consolidation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_consolidation TYPE datetime;
    DEFINE FIELD IF NOT EXISTS applied_at ON TABLE memory_consolidation TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_consolidation_proposal_id
        ON TABLE memory_consolidation FIELDS proposal_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_consolidation_scope_status
        ON TABLE memory_consolidation FIELDS scope, status;
    DEFINE INDEX IF NOT EXISTS memory_consolidation_owner_scope
        ON TABLE memory_consolidation FIELDS owner_id, scope;
    DEFINE INDEX IF NOT EXISTS memory_consolidation_created
        ON TABLE memory_consolidation FIELDS created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS memory_consolidation_event SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_consolidation_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_consolidation_event TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_consolidation_event TYPE string;
    DEFINE FIELD IF NOT EXISTS from_tier ON TABLE memory_consolidation_event TYPE string;
    DEFINE FIELD IF NOT EXISTS to_tier ON TABLE memory_consolidation_event TYPE string;
    DEFINE FIELD IF NOT EXISTS moved ON TABLE memory_consolidation_event TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE memory_consolidation_event TYPE object FLEXIBLE DEFAULT {};
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_consolidation_event TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_consolidation_event_scope
        ON TABLE memory_consolidation_event FIELDS scope, created_at;
    "#,
    // ------------------------------------------------------ memory policy data
    // These Phoenix-specific records use SurrealDB's native typed tables and indexes.
    // Rust owns policy decisions; the database remains authoritative for storage.
    r#"
    DEFINE TABLE IF NOT EXISTS memory_preference SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS preference_id ON TABLE memory_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_preference TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS subject ON TABLE memory_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS key ON TABLE memory_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE memory_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS category ON TABLE memory_preference TYPE string DEFAULT 'general';
    DEFINE FIELD IF NOT EXISTS sensitivity ON TABLE memory_preference TYPE string DEFAULT 'normal';
    DEFINE FIELD IF NOT EXISTS consent ON TABLE memory_preference TYPE string DEFAULT 'granted';
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE memory_preference TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS source_kind ON TABLE memory_preference TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS source_ref ON TABLE memory_preference TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_preference TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_preference TYPE datetime;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE memory_preference TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_preference_key
        ON TABLE memory_preference FIELDS owner_id, scope, subject, key UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_preference_policy
        ON TABLE memory_preference FIELDS owner_id, scope, sensitivity, consent;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS memory_summary SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS summary_id ON TABLE memory_summary TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_summary TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_summary TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE memory_summary TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_summary TYPE string;
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_summary TYPE string;
    DEFINE FIELD IF NOT EXISTS covers_from ON TABLE memory_summary TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS covers_to ON TABLE memory_summary TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS message_count ON TABLE memory_summary TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS source_ids ON TABLE memory_summary TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_summary TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_summary_scope
        ON TABLE memory_summary FIELDS owner_id, scope, created_at;
    DEFINE INDEX IF NOT EXISTS memory_summary_thread
        ON TABLE memory_summary FIELDS owner_id, thread_id;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS memory_belief SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS belief_id ON TABLE memory_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_belief TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE memory_belief TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS proposition ON TABLE memory_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS subject ON TABLE memory_belief TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE memory_belief TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS status ON TABLE memory_belief TYPE string DEFAULT 'held';
    DEFINE FIELD IF NOT EXISTS evidence ON TABLE memory_belief TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS contra_evidence ON TABLE memory_belief TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS reason ON TABLE memory_belief TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_belief TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_belief TYPE datetime;
    DEFINE FIELD IF NOT EXISTS revised_at ON TABLE memory_belief TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_belief_scope
        ON TABLE memory_belief FIELDS owner_id, scope, status;
    DEFINE INDEX IF NOT EXISTS memory_belief_subject
        ON TABLE memory_belief FIELDS owner_id, scope, subject;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS memory_experience SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS experience_id ON TABLE memory_experience TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_experience TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_experience TYPE string;
    DEFINE FIELD IF NOT EXISTS situation ON TABLE memory_experience TYPE string;
    DEFINE FIELD IF NOT EXISTS action ON TABLE memory_experience TYPE string;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE memory_experience TYPE string;
    DEFINE FIELD IF NOT EXISTS evidence ON TABLE memory_experience TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS success_count ON TABLE memory_experience TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS failure_count ON TABLE memory_experience TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS min_evidence ON TABLE memory_experience TYPE int DEFAULT 2;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE memory_experience TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_experience TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_experience TYPE datetime;
    DEFINE FIELD IF NOT EXISTS last_used_at ON TABLE memory_experience TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_experience_scope
        ON TABLE memory_experience FIELDS owner_id, scope, enabled;
    DEFINE INDEX IF NOT EXISTS memory_experience_situation
        ON TABLE memory_experience FIELDS owner_id, scope, situation;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS memory_lifecycle SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS policy_id ON TABLE memory_lifecycle TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_lifecycle TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_lifecycle TYPE string;
    DEFINE FIELD IF NOT EXISTS retention_days ON TABLE memory_lifecycle TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS max_items ON TABLE memory_lifecycle TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS decay ON TABLE memory_lifecycle TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_lifecycle TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_lifecycle_owner_kind
        ON TABLE memory_lifecycle FIELDS owner_id, kind UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS memory_parametric_registry SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_parametric_registry TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_parametric_registry TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_parametric_registry TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS project ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS model_id ON TABLE memory_parametric_registry TYPE string;
    DEFINE FIELD IF NOT EXISTS model_name ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS provider ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS version ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS base_model ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS training_method ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS dataset_ref ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS trained_at ON TABLE memory_parametric_registry TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS repo_ref ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notes ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_parametric_registry TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_parametric_registry TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_parametric_registry_model
        ON TABLE memory_parametric_registry FIELDS owner_id, scope, model_id UNIQUE;
    "#,
];

/// The cognition superstructure: the bi-temporal knowledge graph, the reflection
/// tree, communities, profiles, the swarm blackboard, the retrieval bandit, the
/// affect state, the metamemory registry and the handoff/working/sensory stores.
///
/// Everything here follows the storage rule: SurrealDB is the authoritative store.
/// The algorithms Phoenix runs over these tables (personalized PageRank, community
/// detection, the bandit, the decay schedulers) live in `phoenix-cognition` because
/// SurrealQL cannot express them; the *state* they produce is always written back
/// into these tables.
pub const COGNITION_SCHEMA: &[&str] = &[
    // ------------------------------------------------------------ functions
    // The decay and scoring math runs inside the engine so a rerank crosses the
    // wire once. All four are pure; Phoenix passes its own weights and clocks.
    r#"
    DEFINE FUNCTION IF NOT EXISTS fn::memory::recency($observed: datetime, $half_life_days: number) {
        RETURN math::pow(0.5, (time::unix(time::now()) - time::unix($observed)) / 86400.0 / $half_life_days);
    };
    "#,
    r#"
    DEFINE FUNCTION IF NOT EXISTS fn::memory::stream_score($recency: number, $importance: number, $relevance: number, $w_recency: number, $w_importance: number, $w_relevance: number) {
        RETURN $w_recency * $recency + $w_importance * $importance + $w_relevance * $relevance;
    };
    "#,
    r#"
    DEFINE FUNCTION IF NOT EXISTS fn::memory::ebbinghaus($stability_days: number, $last_reinforced: datetime, $now: datetime) {
        RETURN math::pow(0.5, (time::unix($now) - time::unix($last_reinforced)) / 86400.0 / $stability_days);
    };
    "#,
    r#"
    DEFINE FUNCTION IF NOT EXISTS fn::memory::affect_bias($score: number, $item_valence: number, $mood_valence: number, $bias: number) {
        RETURN $score * (1.0 - $bias + $bias * (1.0 - math::abs($item_valence - $mood_valence) / 2.0));
    };
    "#,
    // --------------------------------------------------- entity knowledge graph
    r#"
    DEFINE TABLE IF NOT EXISTS memory_entity SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_entity TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_entity TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_entity TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS name ON TABLE memory_entity TYPE string;
    DEFINE FIELD IF NOT EXISTS name_normalized ON TABLE memory_entity TYPE string;
    DEFINE FIELD IF NOT EXISTS entity_type ON TABLE memory_entity TYPE string
        ASSERT $value IN ['user','agent','bot','project','tool','file','concept','organization','location','event','other'];
    DEFINE FIELD IF NOT EXISTS summary ON TABLE memory_entity TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS attributes ON TABLE memory_entity TYPE object FLEXIBLE DEFAULT {};
    DEFINE FIELD IF NOT EXISTS aliases ON TABLE memory_entity TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS observation_count ON TABLE memory_entity TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS salience ON TABLE memory_entity TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE memory_entity TYPE option<array<float>>;
    DEFINE FIELD IF NOT EXISTS embedding_model ON TABLE memory_entity TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS first_seen_at ON TABLE memory_entity TYPE datetime;
    DEFINE FIELD IF NOT EXISTS last_seen_at ON TABLE memory_entity TYPE datetime;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_entity TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_entity TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_entity_name ON TABLE memory_entity FIELDS owner_id, scope, name_normalized UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_entity_type ON TABLE memory_entity FIELDS owner_id, scope, entity_type;
    DEFINE INDEX IF NOT EXISTS memory_entity_last_seen ON TABLE memory_entity FIELDS owner_id, scope, last_seen_at;
    DEFINE INDEX IF NOT EXISTS memory_entity_fts
        ON TABLE memory_entity FIELDS name_normalized
        FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS memory_entity_hnsw
        ON TABLE memory_entity FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    "#,
    // The fact edge: a bi-temporal assertion between two entities. Event time is
    // `t_valid`/`t_invalid` (when the fact was true in the world); ingestion time is
    // `observed_at` (when the agent learned it). A fact is never deleted: it is
    // invalidated, so the graph keeps its history.
    r#"
    DEFINE TABLE IF NOT EXISTS memory_fact TYPE RELATION IN memory_entity OUT memory_entity SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS fact_id ON TABLE memory_fact TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_fact TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_fact TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_fact TYPE string DEFAULT 'related'
        ASSERT $value IN ['related','causes','part_of','prefers','owns','located_in','works_on','precedes','contradicts','supports'];
    DEFINE FIELD IF NOT EXISTS fact_text ON TABLE memory_fact TYPE string;
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE memory_fact TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS t_valid ON TABLE memory_fact TYPE datetime;
    DEFINE FIELD IF NOT EXISTS t_invalid ON TABLE memory_fact TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS observed_at ON TABLE memory_fact TYPE datetime;
    DEFINE FIELD IF NOT EXISTS invalidated_by ON TABLE memory_fact TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS source_refs ON TABLE memory_fact TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS weight ON TABLE memory_fact TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS metadata ON TABLE memory_fact TYPE object FLEXIBLE DEFAULT {};
    DEFINE INDEX IF NOT EXISTS memory_fact_in ON TABLE memory_fact FIELDS in, kind;
    DEFINE INDEX IF NOT EXISTS memory_fact_out ON TABLE memory_fact FIELDS out, kind;
    DEFINE INDEX IF NOT EXISTS memory_fact_tvalid ON TABLE memory_fact FIELDS t_valid;
    DEFINE INDEX IF NOT EXISTS memory_fact_scope ON TABLE memory_fact FIELDS owner_id, scope;
    "#,
    // --------------------------------------------------------- reflection tree
    r#"
    DEFINE TABLE IF NOT EXISTS memory_reflection SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_reflection TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_reflection TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_reflection TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS tree_id ON TABLE memory_reflection TYPE string DEFAULT 'main';
    DEFINE FIELD IF NOT EXISTS parent_id ON TABLE memory_reflection TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS depth ON TABLE memory_reflection TYPE int DEFAULT 0
        ASSERT $value >= 0 AND $value <= 8;
    DEFINE FIELD IF NOT EXISTS question ON TABLE memory_reflection TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS statement ON TABLE memory_reflection TYPE string;
    DEFINE FIELD IF NOT EXISTS evidence_ids ON TABLE memory_reflection TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS importance ON TABLE memory_reflection TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_reflection TYPE string DEFAULT 'reflection'
        ASSERT $value IN ['reflection','generalization','insight','goal_seed'];
    DEFINE FIELD IF NOT EXISTS superseded_by ON TABLE memory_reflection TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_reflection TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_reflection TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_reflection_tree ON TABLE memory_reflection FIELDS owner_id, scope, tree_id, depth;
    DEFINE INDEX IF NOT EXISTS memory_reflection_parent ON TABLE memory_reflection FIELDS parent_id;
    DEFINE INDEX IF NOT EXISTS memory_reflection_fts
        ON TABLE memory_reflection FIELDS statement
        FULLTEXT ANALYZER phoenix_prose BM25;
    "#,
    // ------------------------------------------------------------- communities
    r#"
    DEFINE TABLE IF NOT EXISTS memory_community SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_community TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_community TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_community TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS label ON TABLE memory_community TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE memory_community TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS members ON TABLE memory_community TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS cohesion ON TABLE memory_community TYPE number DEFAULT 0
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS generation ON TABLE memory_community TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS computed_at ON TABLE memory_community TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_community_scope ON TABLE memory_community FIELDS owner_id, scope, computed_at;
    "#,
    // ---------------------------------------------------------------- profiles
    r#"
    DEFINE TABLE IF NOT EXISTS memory_profile SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_profile TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_profile TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_profile TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS subject ON TABLE memory_profile TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_profile TYPE string DEFAULT 'user'
        ASSERT $value IN ['user','agent','bot','project','tool','organization','workspace'];
    DEFINE FIELD IF NOT EXISTS display_name ON TABLE memory_profile TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE memory_profile TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS facts ON TABLE memory_profile TYPE array<object> FLEXIBLE DEFAULT [];
    DEFINE FIELD IF NOT EXISTS version ON TABLE memory_profile TYPE int DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS source_refs ON TABLE memory_profile TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE memory_profile TYPE option<array<float>>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_profile TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_profile TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_profile_subject ON TABLE memory_profile FIELDS owner_id, scope, kind, subject UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_profile_fts
        ON TABLE memory_profile FIELDS summary
        FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS memory_profile_hnsw
        ON TABLE memory_profile FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    "#,
    // ------------------------------------------------------------ affect state
    r#"
    DEFINE TABLE IF NOT EXISTS memory_affect_state SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_affect_state TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_affect_state TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_affect_state TYPE string DEFAULT 'agent';
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE memory_affect_state TYPE string;
    DEFINE FIELD IF NOT EXISTS valence ON TABLE memory_affect_state TYPE number DEFAULT 0
        ASSERT $value >= -1 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS arousal ON TABLE memory_affect_state TYPE number DEFAULT 0
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS label ON TABLE memory_affect_state TYPE string DEFAULT 'neutral'
        ASSERT $value IN ['neutral','positive','negative','curious','frustrated','confident','cautious'];
    DEFINE FIELD IF NOT EXISTS mood_note ON TABLE memory_affect_state TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_affect_state TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_affect_agent ON TABLE memory_affect_state FIELDS owner_id, agent_id UNIQUE;
    "#,
    // ---------------------------------------------------------- swarm blackboard
    r#"
    DEFINE TABLE IF NOT EXISTS memory_blackboard SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_blackboard TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_blackboard TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_blackboard TYPE string DEFAULT 'swarm';
    DEFINE FIELD IF NOT EXISTS swarm_id ON TABLE memory_blackboard TYPE string;
    DEFINE FIELD IF NOT EXISTS topic ON TABLE memory_blackboard TYPE string DEFAULT 'general';
    DEFINE FIELD IF NOT EXISTS key ON TABLE memory_blackboard TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_blackboard TYPE string;
    DEFINE FIELD IF NOT EXISTS content_kind ON TABLE memory_blackboard TYPE string DEFAULT 'note'
        ASSERT $value IN ['note','claim','answer','artifact','task','signal'];
    DEFINE FIELD IF NOT EXISTS written_by ON TABLE memory_blackboard TYPE string;
    DEFINE FIELD IF NOT EXISTS revision ON TABLE memory_blackboard TYPE int DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS supersedes ON TABLE memory_blackboard TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS superseded_by ON TABLE memory_blackboard TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE memory_blackboard TYPE string DEFAULT 'active'
        ASSERT $value IN ['active','superseded','expired','withdrawn'];
    DEFINE FIELD IF NOT EXISTS visibility ON TABLE memory_blackboard TYPE string DEFAULT 'swarm'
        ASSERT $value IN ['swarm','member','private'];
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE memory_blackboard TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_blackboard TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_blackboard TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_blackboard_topic ON TABLE memory_blackboard FIELDS swarm_id, topic;
    DEFINE INDEX IF NOT EXISTS memory_blackboard_state ON TABLE memory_blackboard FIELDS swarm_id, state;
    DEFINE INDEX IF NOT EXISTS memory_blackboard_updated ON TABLE memory_blackboard FIELDS swarm_id, updated_at;
    DEFINE INDEX IF NOT EXISTS memory_blackboard_fts
        ON TABLE memory_blackboard FIELDS content
        FULLTEXT ANALYZER phoenix_prose BM25;
    "#,
    // --------------------------------------------------- agent coordination board
    r#"
    DEFINE TABLE IF NOT EXISTS phoenix_board_message SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_board_message TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE phoenix_board_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS task_id ON TABLE phoenix_board_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS topic ON TABLE phoenix_board_message TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 256;
    DEFINE FIELD IF NOT EXISTS from_agent ON TABLE phoenix_board_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS content ON TABLE phoenix_board_message TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 16384;
    DEFINE FIELD IF NOT EXISTS status ON TABLE phoenix_board_message TYPE string
        ASSERT $value IN ['open', 'read'];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_board_message TYPE string;
    DEFINE INDEX IF NOT EXISTS phoenix_board_message_record_id ON TABLE phoenix_board_message FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_board_message_thread ON TABLE phoenix_board_message FIELDS thread_id;
    DEFINE INDEX IF NOT EXISTS phoenix_board_message_task ON TABLE phoenix_board_message FIELDS task_id;
    DEFINE INDEX IF NOT EXISTS phoenix_board_message_created ON TABLE phoenix_board_message FIELDS created_at;
    "#,
    // -------------------------------------------------------- retrieval bandit
    r#"
    DEFINE TABLE IF NOT EXISTS memory_bandit SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_bandit TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_bandit TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_bandit TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS strategy ON TABLE memory_bandit TYPE string
        ASSERT $value IN ['lexical','vector','hybrid','graph','ppr'];
    DEFINE FIELD IF NOT EXISTS pulls ON TABLE memory_bandit TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS reward_sum ON TABLE memory_bandit TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS reward_sq ON TABLE memory_bandit TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS last_used_at ON TABLE memory_bandit TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_bandit_strategy ON TABLE memory_bandit FIELDS owner_id, scope, strategy UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS memory_recall_feedback SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_recall_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_recall_feedback TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_recall_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS trace_id ON TABLE memory_recall_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS strategy ON TABLE memory_recall_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS useful ON TABLE memory_recall_feedback TYPE bool;
    DEFINE FIELD IF NOT EXISTS note ON TABLE memory_recall_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_recall_feedback TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_recall_feedback_trace ON TABLE memory_recall_feedback FIELDS trace_id;
    DEFINE INDEX IF NOT EXISTS memory_recall_feedback_scope ON TABLE memory_recall_feedback FIELDS owner_id, scope, created_at;
    "#,
    // -------------------------------------------------------------- metamemory
    r#"
    DEFINE TABLE IF NOT EXISTS memory_unknown SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_unknown TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_unknown TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_unknown TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS question ON TABLE memory_unknown TYPE string;
    DEFINE FIELD IF NOT EXISTS why ON TABLE memory_unknown TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS salience ON TABLE memory_unknown TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS state ON TABLE memory_unknown TYPE string DEFAULT 'open'
        ASSERT $value IN ['open','probing','resolved','abandoned'];
    DEFINE FIELD IF NOT EXISTS attempts ON TABLE memory_unknown TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS answer ON TABLE memory_unknown TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE memory_unknown TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_unknown TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_unknown TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_unknown_state ON TABLE memory_unknown FIELDS owner_id, scope, state;
    "#,
    // ------------------------------------------------------- prospective cues
    r#"
    DEFINE TABLE IF NOT EXISTS memory_cue_hit SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_cue_hit TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_cue_hit TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_cue_hit TYPE string;
    DEFINE FIELD IF NOT EXISTS prospective_id ON TABLE memory_cue_hit TYPE string;
    DEFINE FIELD IF NOT EXISTS cue ON TABLE memory_cue_hit TYPE string;
    DEFINE FIELD IF NOT EXISTS cue_kind ON TABLE memory_cue_hit TYPE string DEFAULT 'keyword'
        ASSERT $value IN ['keyword','time','context'];
    DEFINE FIELD IF NOT EXISTS matched_at ON TABLE memory_cue_hit TYPE datetime;
    DEFINE FIELD IF NOT EXISTS fired ON TABLE memory_cue_hit TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS context_snippet ON TABLE memory_cue_hit TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS memory_cue_hit_prospective ON TABLE memory_cue_hit FIELDS prospective_id;
    DEFINE INDEX IF NOT EXISTS memory_cue_hit_scope ON TABLE memory_cue_hit FIELDS owner_id, scope, matched_at;
    "#,
    // --------------------------------------------- sensory snapshot / working pages
    r#"
    DEFINE TABLE IF NOT EXISTS memory_sensory_snapshot SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_sensory_snapshot TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_sensory_snapshot TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_sensory_snapshot TYPE string DEFAULT 'agent';
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE memory_sensory_snapshot TYPE string;
    DEFINE FIELD IF NOT EXISTS entries ON TABLE memory_sensory_snapshot TYPE array<object> FLEXIBLE DEFAULT [];
    DEFINE FIELD IF NOT EXISTS dropped ON TABLE memory_sensory_snapshot TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS captured_at ON TABLE memory_sensory_snapshot TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_sensory_agent ON TABLE memory_sensory_snapshot FIELDS owner_id, agent_id, captured_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS memory_working_page SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_working_page TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_working_page TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_working_page TYPE string DEFAULT 'workspace';
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE memory_working_page TYPE string;
    DEFINE FIELD IF NOT EXISTS task_id ON TABLE memory_working_page TYPE string;
    DEFINE FIELD IF NOT EXISTS page_no ON TABLE memory_working_page TYPE int DEFAULT 0
        ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS entries ON TABLE memory_working_page TYPE array<object> FLEXIBLE DEFAULT [];
    DEFINE FIELD IF NOT EXISTS pinned ON TABLE memory_working_page TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS token_estimate ON TABLE memory_working_page TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_working_page TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_working_page TYPE datetime;
    DEFINE FIELD IF NOT EXISTS spilled_at ON TABLE memory_working_page TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_working_page_task
        ON TABLE memory_working_page FIELDS owner_id, agent_id, task_id, page_no UNIQUE;
    "#,
    // ------------------------------------------------------------- handoffs
    r#"
    DEFINE TABLE IF NOT EXISTS memory_handoff SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_handoff TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_handoff TYPE string DEFAULT 'workspace';
    DEFINE FIELD IF NOT EXISTS from_agent ON TABLE memory_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS to_agent ON TABLE memory_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE memory_handoff TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS payload ON TABLE memory_handoff TYPE object FLEXIBLE DEFAULT {};
    DEFINE FIELD IF NOT EXISTS state ON TABLE memory_handoff TYPE string DEFAULT 'open'
        ASSERT $value IN ['open','consumed','expired'];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_handoff TYPE datetime;
    DEFINE FIELD IF NOT EXISTS consumed_at ON TABLE memory_handoff TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE memory_handoff TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_handoff_to ON TABLE memory_handoff FIELDS to_agent, state;
    DEFINE INDEX IF NOT EXISTS memory_handoff_scope ON TABLE memory_handoff FIELDS owner_id, scope, created_at;
    "#,
    // ------------------------------------------- phase 2: the skill library
    // Voyager-style procedural memory: skills move candidate -> active -> retired
    // driven by their own outcome ledger, and are looked up by BM25 over the
    // name/description and by HNSW over the description embedding.
    r#"
    DEFINE TABLE IF NOT EXISTS memory_skill SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_skill TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_skill TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_skill TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS name ON TABLE memory_skill TYPE string;
    DEFINE FIELD IF NOT EXISTS name_normalized ON TABLE memory_skill TYPE string;
    DEFINE FIELD IF NOT EXISTS description ON TABLE memory_skill TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS steps ON TABLE memory_skill TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS triggers ON TABLE memory_skill TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS status ON TABLE memory_skill TYPE string DEFAULT 'candidate'
        ASSERT $value IN ['candidate','active','retired'];
    DEFINE FIELD IF NOT EXISTS success_count ON TABLE memory_skill TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS failure_count ON TABLE memory_skill TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS version ON TABLE memory_skill TYPE int DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS source_refs ON TABLE memory_skill TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE memory_skill TYPE option<array<float>>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_skill TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_skill TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_skill_name ON TABLE memory_skill FIELDS owner_id, scope, name_normalized UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_skill_status ON TABLE memory_skill FIELDS owner_id, scope, status;
    DEFINE INDEX IF NOT EXISTS memory_skill_fts
        ON TABLE memory_skill FIELDS name_normalized
        FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS memory_skill_hnsw
        ON TABLE memory_skill FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    "#,
    // ------------------------------------ phase 2: multi-resolution summaries
    // L0 episodes -> L1 window rollups -> L2 thread -> L3 lifetime distillation.
    // Recall prefers the highest resolution that fits the remaining budget.
    r#"
    DEFINE TABLE IF NOT EXISTS memory_hierarchy SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_hierarchy TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_hierarchy TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_hierarchy TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS level ON TABLE memory_hierarchy TYPE int DEFAULT 1
        ASSERT $value >= 0 AND $value <= 3;
    DEFINE FIELD IF NOT EXISTS parent_id ON TABLE memory_hierarchy TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_hierarchy TYPE string;
    DEFINE FIELD IF NOT EXISTS covers_from ON TABLE memory_hierarchy TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS covers_to ON TABLE memory_hierarchy TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS source_ids ON TABLE memory_hierarchy TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS token_count ON TABLE memory_hierarchy TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE memory_hierarchy TYPE option<array<float>>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_hierarchy TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_hierarchy_level ON TABLE memory_hierarchy FIELDS owner_id, scope, level, created_at;
    DEFINE INDEX IF NOT EXISTS memory_hierarchy_parent ON TABLE memory_hierarchy FIELDS parent_id;
    DEFINE INDEX IF NOT EXISTS memory_hierarchy_fts
        ON TABLE memory_hierarchy FIELDS content
        FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS memory_hierarchy_hnsw
        ON TABLE memory_hierarchy FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    "#,
    // ------------------------------------ phase 2: theory-of-mind agent models
    // One agent's model of another: a trust EMA over a reliability ledger, so a
    // swarm's routing decisions are grounded in observed collaboration history.
    r#"
    DEFINE TABLE IF NOT EXISTS memory_agent_model SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_agent_model TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_agent_model TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_agent_model TYPE string DEFAULT 'swarm';
    DEFINE FIELD IF NOT EXISTS subject_agent ON TABLE memory_agent_model TYPE string;
    DEFINE FIELD IF NOT EXISTS observer_agent ON TABLE memory_agent_model TYPE string;
    DEFINE FIELD IF NOT EXISTS trust ON TABLE memory_agent_model TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS skill_tags ON TABLE memory_agent_model TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS reliability_events ON TABLE memory_agent_model TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS collaboration_count ON TABLE memory_agent_model TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS last_interaction_at ON TABLE memory_agent_model TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS notes ON TABLE memory_agent_model TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_agent_model TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_agent_model TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_agent_model_pair
        ON TABLE memory_agent_model FIELDS owner_id, scope, subject_agent, observer_agent UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_agent_model_trust
        ON TABLE memory_agent_model FIELDS owner_id, scope, trust;
    "#,
    // ------------------------------------- phase 2: the calibration ledger
    // Predicted confidence vs observed outcome, per row: the running Brier mean
    // is the agent's calibration score, not a spot check.
    r#"
    DEFINE TABLE IF NOT EXISTS memory_calibration SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_calibration TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_calibration TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_calibration TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_calibration TYPE string DEFAULT 'recall'
        ASSERT $value IN ['recall','claim'];
    DEFINE FIELD IF NOT EXISTS statement ON TABLE memory_calibration TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS predicted_confidence ON TABLE memory_calibration TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE memory_calibration TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS brier ON TABLE memory_calibration TYPE option<number>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_calibration TYPE datetime;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE memory_calibration TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_calibration_kind ON TABLE memory_calibration FIELDS owner_id, scope, kind, created_at;
    "#,
    // ---------------------------------- phase 2: the invalidation audit sink
    // The DEFINE EVENT below writes here when a fact's t_invalid transitions
    // from NONE: invalidation history as an emitted event, not a polling sweep.
    // The event writes to a different table, so it cannot re-trigger itself.
    r#"
    DEFINE TABLE IF NOT EXISTS memory_fact_event SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_fact_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_fact_event TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_fact_event TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS fact_id ON TABLE memory_fact_event TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_fact_event TYPE string DEFAULT 'invalidated';
    DEFINE FIELD IF NOT EXISTS detail ON TABLE memory_fact_event TYPE object FLEXIBLE DEFAULT {};
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_fact_event TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_fact_event_fact ON TABLE memory_fact_event FIELDS fact_id;
    DEFINE INDEX IF NOT EXISTS memory_fact_event_scope ON TABLE memory_fact_event FIELDS owner_id, scope, created_at;
    "#,
    r#"
    DEFINE EVENT IF NOT EXISTS memory_fact_invalidate ON TABLE memory_fact
        WHEN $event = 'UPDATE' AND $before.t_invalid IS NONE AND $after.t_invalid IS NOT NONE
        THEN (
            CREATE memory_fact_event SET
                record_id = rand::string(18),
                owner_id = $after.owner_id,
                scope = $after.scope,
                fact_id = $after.fact_id,
                kind = 'invalidated',
                detail = { fact_text: $after.fact_text, invalidated_by: $after.invalidated_by },
                created_at = time::now()
        );
    "#,
];

/// The statements that create the transactional core.
///
/// The core is the part of Phoenix that must not lose a write and must not let two
/// workers claim the same thing. In SurrealDB that is enforced with record links and
/// `ON DELETE CASCADE`, not with a hand-written trigger.
pub const CORE_SCHEMA: &[&str] = &[
    r#"
    DEFINE TABLE IF NOT EXISTS expert_catalog SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE expert_catalog TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE expert_catalog TYPE string ASSERT string::len(string::trim($value)) > 0;
    DEFINE FIELD IF NOT EXISTS domain ON TABLE expert_catalog TYPE string;
    DEFINE FIELD IF NOT EXISTS strengths ON TABLE expert_catalog TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS priority ON TABLE expert_catalog TYPE int DEFAULT 0 ASSERT $value >= 0 AND $value <= 255;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE expert_catalog TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS ordinal ON TABLE expert_catalog TYPE int DEFAULT 0 ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE expert_catalog TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS expert_catalog_order ON TABLE expert_catalog FIELDS ordinal, record_id;
    DEFINE TABLE IF NOT EXISTS expert_catalog_state SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE expert_catalog_state TYPE string;
    DEFINE FIELD IF NOT EXISTS initialized_at ON TABLE expert_catalog_state TYPE datetime;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS thread SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS title ON TABLE thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS mode ON TABLE thread TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS session_name ON TABLE thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS forked_from ON TABLE thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS forked_at_message_id ON TABLE thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS bot_id ON TABLE thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS chat_scope ON TABLE thread TYPE string DEFAULT 'chat';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE thread TYPE datetime;
    DEFINE FIELD IF NOT EXISTS history_seq ON TABLE thread TYPE int DEFAULT 0;
    UPDATE thread SET history_seq = 0 WHERE history_seq IS NONE;
    UPDATE thread SET mode = 'default' WHERE mode IS NONE;
    DEFINE INDEX IF NOT EXISTS thread_session_name ON TABLE thread FIELDS session_name UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS thread_state SCHEMAFULL CHANGEFEED 7d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_state TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_state TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_state TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS key ON TABLE thread_state TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE thread_state TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE thread_state TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_state_owner_key ON TABLE thread_state FIELDS owner_id, thread_id, key UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS thread_history SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_history TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_history TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_history TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE thread_history TYPE int;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE thread_history TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE thread_history TYPE string;
    DEFINE FIELD IF NOT EXISTS previous_message_id ON TABLE thread_history TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_history TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_history_owner_seq ON TABLE thread_history FIELDS owner_id, thread_id, seq UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS thread_branch SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_branch TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_branch TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_branch TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS name ON TABLE thread_branch TYPE string;
    DEFINE FIELD IF NOT EXISTS parent_id ON TABLE thread_branch TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE thread_branch TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_branch TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_branch_owner_thread ON TABLE thread_branch FIELDS owner_id, thread_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS thread_artifact SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_artifact TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_artifact TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_artifact TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE thread_artifact TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS path ON TABLE thread_artifact TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE thread_artifact TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS bytes ON TABLE thread_artifact TYPE int;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_artifact TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_artifact_owner_thread ON TABLE thread_artifact FIELDS owner_id, thread_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS thread_feedback SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_feedback TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE thread_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS category ON TABLE thread_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS rating ON TABLE thread_feedback TYPE int;
    DEFINE FIELD IF NOT EXISTS comment ON TABLE thread_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_feedback TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_feedback_owner_thread ON TABLE thread_feedback FIELDS owner_id, thread_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS thread_upload SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_upload TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_upload TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_upload TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS filename ON TABLE thread_upload TYPE string;
    DEFINE FIELD IF NOT EXISTS path ON TABLE thread_upload TYPE string;
    DEFINE FIELD IF NOT EXISTS bytes ON TABLE thread_upload TYPE int;
    DEFINE FIELD IF NOT EXISTS content_type ON TABLE thread_upload TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_upload TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_upload_owner_thread ON TABLE thread_upload FIELDS owner_id, thread_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS thread_agent_message SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_agent_message TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS from_agent ON TABLE thread_agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS to_agent ON TABLE thread_agent_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE thread_agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS content ON TABLE thread_agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE thread_agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS read_at ON TABLE thread_agent_message TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS acked_at ON TABLE thread_agent_message TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_agent_message TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_agent_message_owner_thread ON TABLE thread_agent_message FIELDS owner_id, thread_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS thread_suggestion SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_suggestion TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_suggestion TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_suggestion TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE thread_suggestion TYPE string;
    DEFINE FIELD IF NOT EXISTS text ON TABLE thread_suggestion TYPE string;
    DEFINE FIELD IF NOT EXISTS used ON TABLE thread_suggestion TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_suggestion TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_suggestion_owner_thread ON TABLE thread_suggestion FIELDS owner_id, thread_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS thread_scheduled_task SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_scheduled_task TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_scheduled_task TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_scheduled_task TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE thread_scheduled_task TYPE string;
    DEFINE FIELD IF NOT EXISTS spec ON TABLE thread_scheduled_task TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE thread_scheduled_task TYPE string;
    DEFINE FIELD IF NOT EXISTS due_at ON TABLE thread_scheduled_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS last_run_at ON TABLE thread_scheduled_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_scheduled_task TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_scheduled_task_owner_thread ON TABLE thread_scheduled_task FIELDS owner_id, thread_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS thread_agent_roster SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_agent_roster TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_agent_roster TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_agent_roster TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS agent_name ON TABLE thread_agent_roster TYPE string;
    DEFINE FIELD IF NOT EXISTS role ON TABLE thread_agent_roster TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE thread_agent_roster TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE thread_agent_roster TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_agent_roster_owner_agent ON TABLE thread_agent_roster FIELDS owner_id, thread_id, agent_name UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS automation SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE automation TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE automation TYPE string;
    DEFINE FIELD IF NOT EXISTS schedule_json ON TABLE automation TYPE string;
    DEFINE FIELD IF NOT EXISTS payload_json ON TABLE automation TYPE string;
    DEFINE FIELD IF NOT EXISTS session_target ON TABLE automation TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE automation TYPE option<record<thread>>
        REFERENCE ON DELETE UNSET;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE automation TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS keep_after_run ON TABLE automation TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS tools ON TABLE automation TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS model ON TABLE automation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS delivery ON TABLE automation TYPE string DEFAULT 'none';
    DEFINE FIELD IF NOT EXISTS delivery_url ON TABLE automation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE automation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state_json ON TABLE automation TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS pacing_json ON TABLE automation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS spec_json ON TABLE automation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS next_run_at ON TABLE automation TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS last_run_at ON TABLE automation TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS last_status ON TABLE automation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS consecutive_errors ON TABLE automation TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE automation TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE automation TYPE datetime;
    DEFINE INDEX IF NOT EXISTS automation_due ON TABLE automation FIELDS enabled, next_run_at;
    DEFINE INDEX IF NOT EXISTS automation_owner ON TABLE automation FIELDS owner_id;
    DEFINE INDEX IF NOT EXISTS automation_thread ON TABLE automation FIELDS thread_id;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS automation_run SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE automation_run TYPE string;
    DEFINE FIELD IF NOT EXISTS job_id ON TABLE automation_run TYPE record<automation>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS status ON TABLE automation_run TYPE string;
    DEFINE FIELD IF NOT EXISTS trigger ON TABLE automation_run TYPE string;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE automation_run TYPE datetime;
    DEFINE FIELD IF NOT EXISTS finished_at ON TABLE automation_run TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS duration_ms ON TABLE automation_run TYPE option<number>;
    DEFINE FIELD IF NOT EXISTS output ON TABLE automation_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS error ON TABLE automation_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS silent ON TABLE automation_run TYPE bool DEFAULT false;
    DEFINE INDEX IF NOT EXISTS automation_run_job ON TABLE automation_run FIELDS job_id, started_at;
    DEFINE INDEX IF NOT EXISTS automation_run_started ON TABLE automation_run FIELDS started_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS automation_receipt SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE automation_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS job_id ON TABLE automation_receipt TYPE record<automation>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS occurrence_at ON TABLE automation_receipt TYPE datetime;
    DEFINE FIELD IF NOT EXISTS status ON TABLE automation_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE automation_receipt TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE automation_receipt TYPE datetime;
    DEFINE INDEX IF NOT EXISTS automation_receipt_occurrence_unique
        ON TABLE automation_receipt FIELDS job_id, occurrence_at UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS scheduled_job SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE scheduled_job TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE scheduled_job TYPE string;
    DEFINE FIELD IF NOT EXISTS prompt ON TABLE scheduled_job TYPE string;
    DEFINE FIELD IF NOT EXISTS schedule ON TABLE scheduled_job TYPE string;
    DEFINE FIELD IF NOT EXISTS schedule_kind ON TABLE scheduled_job TYPE string
        ASSERT $value IN ['every', 'cron', 'once'];
    DEFINE FIELD IF NOT EXISTS schedule_interval_seconds ON TABLE scheduled_job TYPE option<number>;
    DEFINE FIELD IF NOT EXISTS schedule_instant ON TABLE scheduled_job TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS schedule_cron ON TABLE scheduled_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS next_run_at ON TABLE scheduled_job TYPE datetime;
    DEFINE FIELD IF NOT EXISTS last_run_at ON TABLE scheduled_job TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS last_status ON TABLE scheduled_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE scheduled_job TYPE string DEFAULT 'active'
        ASSERT $value IN ['active', 'paused', 'completed', 'failed'];
    DEFINE FIELD IF NOT EXISTS model ON TABLE scheduled_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS provider ON TABLE scheduled_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS workdir ON TABLE scheduled_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS context_from ON TABLE scheduled_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE scheduled_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE scheduled_job TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE scheduled_job TYPE datetime;
    DEFINE INDEX IF NOT EXISTS scheduled_job_due ON TABLE scheduled_job FIELDS state, next_run_at;
    DEFINE INDEX IF NOT EXISTS scheduled_job_owner ON TABLE scheduled_job FIELDS owner_id;
    "#,
    // Cron API jobs are distinct from the unattended scheduled-job task table.
    // Both tables are owner scoped, and their run ledgers are deleted with the job.
    r#"
    DEFINE TABLE IF NOT EXISTS cron_job SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE cron_job TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE cron_job TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE cron_job TYPE string;
    DEFINE FIELD IF NOT EXISTS expression ON TABLE cron_job TYPE string;
    DEFINE FIELD IF NOT EXISTS timezone ON TABLE cron_job TYPE string;
    DEFINE FIELD IF NOT EXISTS prompt ON TABLE cron_job TYPE string;
    DEFINE FIELD IF NOT EXISTS session_mode ON TABLE cron_job TYPE string DEFAULT 'new';
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE cron_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS model_id ON TABLE cron_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS deliver_to ON TABLE cron_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE cron_job TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS next_run_at ON TABLE cron_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS last_run_at ON TABLE cron_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS last_status ON TABLE cron_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS last_error ON TABLE cron_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_count ON TABLE cron_job TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE cron_job TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE cron_job TYPE string;
    DEFINE INDEX IF NOT EXISTS cron_job_owner_record ON TABLE cron_job FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS cron_job_due ON TABLE cron_job FIELDS owner_id, enabled, next_run_at;
    DEFINE TABLE IF NOT EXISTS cron_job_run SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE cron_job_run TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE cron_job_run TYPE string;
    DEFINE FIELD IF NOT EXISTS job_id ON TABLE cron_job_run TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE cron_job_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE cron_job_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE cron_job_run TYPE string;
    DEFINE FIELD IF NOT EXISTS error ON TABLE cron_job_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE cron_job_run TYPE string;
    DEFINE FIELD IF NOT EXISTS ended_at ON TABLE cron_job_run TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS cron_job_run_owner_job_started ON TABLE cron_job_run FIELDS owner_id, job_id, started_at;
    DEFINE INDEX IF NOT EXISTS cron_job_run_owner_record ON TABLE cron_job_run FIELDS owner_id, record_id UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS scheduled_run SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE scheduled_run TYPE string;
    DEFINE FIELD IF NOT EXISTS job_id ON TABLE scheduled_run TYPE record<scheduled_job>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS scheduled_instant ON TABLE scheduled_run TYPE datetime;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE scheduled_run TYPE datetime;
    DEFINE FIELD IF NOT EXISTS finished_at ON TABLE scheduled_run TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE scheduled_run TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE scheduled_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE scheduled_run TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS scheduled_run_occurrence_unique
        ON TABLE scheduled_run FIELDS job_id, scheduled_instant UNIQUE;
    DEFINE INDEX IF NOT EXISTS scheduled_run_job_started
        ON TABLE scheduled_run FIELDS job_id, started_at;
    "#,
    // Authentication records are native SurrealDB records too. Credential material
    // is limited to the Argon2id password hash and keyed token hashes already used
    // by Phoenix; raw session and PAT secrets are never persisted.
    r#"
    DEFINE TABLE IF NOT EXISTS auth_user SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE auth_user TYPE string;
    DEFINE FIELD IF NOT EXISTS email ON TABLE auth_user TYPE string;
    DEFINE FIELD IF NOT EXISTS email_normalized ON TABLE auth_user TYPE string;
    DEFINE FIELD IF NOT EXISTS display_name ON TABLE auth_user TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS password_hash ON TABLE auth_user TYPE string;
    DEFINE FIELD IF NOT EXISTS roles ON TABLE auth_user TYPE string DEFAULT 'viewer';
    DEFINE FIELD IF NOT EXISTS status ON TABLE auth_user TYPE string DEFAULT 'active'
        ASSERT $value IN ['active', 'disabled'];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE auth_user TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE auth_user TYPE datetime;
    DEFINE FIELD IF NOT EXISTS last_login_at ON TABLE auth_user TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS auth_user_email_unique ON TABLE auth_user FIELDS email_normalized UNIQUE;
    DEFINE INDEX IF NOT EXISTS auth_user_status ON TABLE auth_user FIELDS status;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS auth_session SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE auth_session TYPE string;
    DEFINE FIELD IF NOT EXISTS user_id ON TABLE auth_session TYPE record<auth_user>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS token_hash ON TABLE auth_session TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE auth_session TYPE datetime;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE auth_session TYPE datetime;
    DEFINE FIELD IF NOT EXISTS revoked_at ON TABLE auth_session TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS user_agent ON TABLE auth_session TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS ip ON TABLE auth_session TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS auth_session_token_hash_unique ON TABLE auth_session FIELDS token_hash UNIQUE;
    DEFINE INDEX IF NOT EXISTS auth_session_user ON TABLE auth_session FIELDS user_id;
    DEFINE INDEX IF NOT EXISTS auth_session_expiry ON TABLE auth_session FIELDS expires_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS personal_access_token SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE personal_access_token TYPE string;
    DEFINE FIELD IF NOT EXISTS user_id ON TABLE personal_access_token TYPE record<auth_user>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS name ON TABLE personal_access_token TYPE string;
    DEFINE FIELD IF NOT EXISTS token_hash ON TABLE personal_access_token TYPE string;
    DEFINE FIELD IF NOT EXISTS scopes ON TABLE personal_access_token TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE personal_access_token TYPE datetime;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE personal_access_token TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS last_used_at ON TABLE personal_access_token TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS revoked_at ON TABLE personal_access_token TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS personal_access_token_hash_unique ON TABLE personal_access_token FIELDS token_hash UNIQUE;
    DEFINE INDEX IF NOT EXISTS personal_access_token_user ON TABLE personal_access_token FIELDS user_id;
    DEFINE INDEX IF NOT EXISTS personal_access_token_revoked ON TABLE personal_access_token FIELDS revoked_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS message SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE message TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE message TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE message TYPE record<thread>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE message TYPE option<record<run>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS role ON TABLE message TYPE string;
    DEFINE FIELD IF NOT EXISTS parts ON TABLE message TYPE string;
    DEFINE FIELD IF NOT EXISTS search_text ON TABLE message TYPE string VALUE parts;
    DEFINE FIELD IF NOT EXISTS name ON TABLE message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tool_call_id ON TABLE message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tool_calls ON TABLE message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE message TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS message_thread ON TABLE message FIELDS thread_id, created_at;
    DEFINE INDEX IF NOT EXISTS message_run ON TABLE message FIELDS run_id;
    DEFINE INDEX IF NOT EXISTS message_search ON TABLE message FIELDS search_text FULLTEXT ANALYZER phoenix_prose BM25;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS queued_message SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE queued_message TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE queued_message TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE queued_message TYPE record<thread>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS content ON TABLE queued_message TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE queued_message TYPE datetime;
    DEFINE INDEX IF NOT EXISTS queued_message_thread_order ON TABLE queued_message FIELDS thread_id, created_at, record_id;
    "#,
    // Archived model context windows and their verbatim message snapshots.
    r#"
    DEFINE TABLE IF NOT EXISTS context_window SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE context_window TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE context_window TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE context_window TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE context_window TYPE number;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE context_window TYPE string;
    DEFINE FIELD IF NOT EXISTS message_count ON TABLE context_window TYPE number;
    DEFINE FIELD IF NOT EXISTS truncated ON TABLE context_window TYPE bool;
    DEFINE FIELD IF NOT EXISTS original_message_count ON TABLE context_window TYPE number;
    DEFINE FIELD IF NOT EXISTS thread_message_count ON TABLE context_window TYPE number;
    DEFINE FIELD IF NOT EXISTS bytes ON TABLE context_window TYPE number;
    DEFINE FIELD IF NOT EXISTS tokens ON TABLE context_window TYPE number;
    DEFINE FIELD IF NOT EXISTS prompt ON TABLE context_window TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE context_window TYPE string;
    DEFINE FIELD IF NOT EXISTS first_message_id ON TABLE context_window TYPE string;
    DEFINE FIELD IF NOT EXISTS last_message_id ON TABLE context_window TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE context_window TYPE datetime;
    DEFINE INDEX IF NOT EXISTS context_window_thread_seq_unique ON TABLE context_window FIELDS thread_id, seq UNIQUE;
    DEFINE INDEX IF NOT EXISTS context_window_thread_seq ON TABLE context_window FIELDS thread_id, seq;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS context_window_message SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE context_window_message TYPE string;
    DEFINE FIELD IF NOT EXISTS window_id ON TABLE context_window_message TYPE record<context_window> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS window_seq ON TABLE context_window_message TYPE number;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE context_window_message TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS position ON TABLE context_window_message TYPE number;
    DEFINE FIELD IF NOT EXISTS message_id ON TABLE context_window_message TYPE string;
    DEFINE FIELD IF NOT EXISTS role ON TABLE context_window_message TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE context_window_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS content ON TABLE context_window_message TYPE string;
    DEFINE FIELD IF NOT EXISTS search_text ON TABLE context_window_message TYPE string VALUE content;
    DEFINE FIELD IF NOT EXISTS bytes ON TABLE context_window_message TYPE number;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE context_window_message TYPE datetime;
    DEFINE INDEX IF NOT EXISTS context_window_message_window_position ON TABLE context_window_message FIELDS window_id, position UNIQUE;
    DEFINE INDEX IF NOT EXISTS context_window_message_thread_seq ON TABLE context_window_message FIELDS thread_id, window_seq, position;
    DEFINE INDEX IF NOT EXISTS context_window_message_search ON TABLE context_window_message FIELDS search_text FULLTEXT ANALYZER phoenix_prose BM25;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS run SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE run TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE run TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE run TYPE option<record<thread>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE run TYPE option<record<goal>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS parent_run_id ON TABLE run TYPE option<record<run>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE run TYPE string;
    DEFINE FIELD IF NOT EXISTS input ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS output ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS error ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS failure_class ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS model ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE run TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE run TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE run TYPE datetime;
    DEFINE FIELD IF NOT EXISTS ended_at ON TABLE run TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS finished_at ON TABLE run TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS steps ON TABLE run TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS tokens_in ON TABLE run TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS tokens_out ON TABLE run TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS cost_micros ON TABLE run TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS cancel_requested ON TABLE run TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS checkpoint ON TABLE run TYPE option<string>;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS run_event SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE run_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE run_event TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE run_event TYPE record<run>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE run_event TYPE number;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE run_event TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE run_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE run_event TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS run_event_run ON TABLE run_event FIELDS run_id, seq;
    DEFINE INDEX IF NOT EXISTS run_event_run_seq_unique ON TABLE run_event FIELDS run_id, seq UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS goal SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE goal TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE goal TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS title ON TABLE goal TYPE string;
    DEFINE FIELD IF NOT EXISTS description ON TABLE goal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE goal TYPE string;
    DEFINE FIELD IF NOT EXISTS plan ON TABLE goal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS completed_at ON TABLE goal TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS budget ON TABLE goal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS budget_dispatch_epoch ON TABLE goal TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS result ON TABLE goal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE goal TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE goal TYPE datetime;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS goal_contract SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE goal_contract TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE goal_contract TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE goal_contract TYPE record<goal>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS criteria ON TABLE goal_contract TYPE string;
    DEFINE FIELD IF NOT EXISTS verification ON TABLE goal_contract TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE goal_contract TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE goal_contract TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE goal_contract TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS goal_contract_owner_goal ON TABLE goal_contract FIELDS owner_id, goal_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS goal_assessment SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE goal_assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE goal_assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE goal_assessment TYPE record<goal>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS name ON TABLE goal_assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS metric ON TABLE goal_assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS direction ON TABLE goal_assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS baseline ON TABLE goal_assessment TYPE number;
    DEFINE FIELD IF NOT EXISTS target ON TABLE goal_assessment TYPE number;
    DEFINE FIELD IF NOT EXISTS tolerance ON TABLE goal_assessment TYPE number;
    DEFINE FIELD IF NOT EXISTS min_improvement ON TABLE goal_assessment TYPE number;
    DEFINE FIELD IF NOT EXISTS max_iterations ON TABLE goal_assessment TYPE int;
    DEFINE FIELD IF NOT EXISTS patience ON TABLE goal_assessment TYPE int;
    DEFINE FIELD IF NOT EXISTS iteration_count ON TABLE goal_assessment TYPE int;
    DEFINE FIELD IF NOT EXISTS stale_iterations ON TABLE goal_assessment TYPE int;
    DEFINE FIELD IF NOT EXISTS best_value ON TABLE goal_assessment TYPE number;
    DEFINE FIELD IF NOT EXISTS state ON TABLE goal_assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS stop_reason ON TABLE goal_assessment TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE goal_assessment TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE goal_assessment TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS goal_assessment_owner_goal ON TABLE goal_assessment FIELDS owner_id, goal_id, created_at;
    DEFINE INDEX IF NOT EXISTS goal_assessment_owner_record ON TABLE goal_assessment FIELDS owner_id, record_id UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS goal_assessment_iteration SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE goal_assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE goal_assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS assessment_id ON TABLE goal_assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS sequence ON TABLE goal_assessment_iteration TYPE int;
    DEFINE FIELD IF NOT EXISTS value ON TABLE goal_assessment_iteration TYPE number;
    DEFINE FIELD IF NOT EXISTS improved ON TABLE goal_assessment_iteration TYPE bool;
    DEFINE FIELD IF NOT EXISTS best_value ON TABLE goal_assessment_iteration TYPE number;
    DEFINE FIELD IF NOT EXISTS state ON TABLE goal_assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS stop_reason ON TABLE goal_assessment_iteration TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS evidence_json ON TABLE goal_assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE goal_assessment_iteration TYPE datetime;
    DEFINE INDEX IF NOT EXISTS goal_assessment_iteration_owner_assessment_sequence ON TABLE goal_assessment_iteration FIELDS owner_id, assessment_id, sequence UNIQUE;
    DEFINE INDEX IF NOT EXISTS goal_assessment_iteration_owner_record ON TABLE goal_assessment_iteration FIELDS owner_id, record_id UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS task SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE task TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE task TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE task TYPE option<record<goal>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS parent_id ON TABLE task TYPE option<record<task>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS title ON TABLE task TYPE string;
    DEFINE FIELD IF NOT EXISTS description ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE task TYPE string;
    DEFINE FIELD IF NOT EXISTS role ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS priority ON TABLE task TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS acceptance ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS lease_owner ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS lease_expires ON TABLE task TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS attempt ON TABLE task TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS max_attempts ON TABLE task TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS model ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS result ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS error ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE task TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS ended_at ON TABLE task TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS tokens_in ON TABLE task TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS tokens_out ON TABLE task TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS cost_micros ON TABLE task TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS assigned_bot ON TABLE task TYPE option<record<bot>>
        REFERENCE ON DELETE UNSET;
    DEFINE FIELD IF NOT EXISTS cancel_requested ON TABLE task TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS owner_agent ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE task TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE task TYPE datetime;
    DEFINE FIELD IF NOT EXISTS board_id ON TABLE task TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS column_id ON TABLE task TYPE string DEFAULT 'todo';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS project_name ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS company_id ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS blocked_reason ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS evidence ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS deadline ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS progress ON TABLE task TYPE option<float>;
    // The card's rich data (dependencies, history, attachments, work
    // sessions) as one JSON document, so a card round-trips without the task
    // table growing a column per presentation concern.
    DEFINE FIELD IF NOT EXISTS payload ON TABLE task TYPE option<string>;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS task_state ON TABLE task FIELDS state, created_at;
    DEFINE INDEX IF NOT EXISTS task_proactive_stall_scan_v2 ON TABLE task FIELDS owner_id, state, updated_at;
    DEFINE INDEX IF NOT EXISTS task_goal ON TABLE task FIELDS goal_id;
    DEFINE INDEX IF NOT EXISTS task_board ON TABLE task FIELDS owner_id, board_id;
    "#,
    // Remote MCP task handles remain distinct from Phoenix-owned leased tasks.
    r#"
    DEFINE TABLE IF NOT EXISTS mcp_task SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tool_call_id ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS server_id ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS driver_name ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS remote_task_id ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS task_name ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS poll_tool ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS cancel_tool ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS result_json ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS result_preview ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS result_truncated ON TABLE mcp_task TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS result_artifact_json ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS input_required_json ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS driver_data_json ON TABLE mcp_task TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS error ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS cancel_requested ON TABLE mcp_task TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS last_polled_at ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS last_poll_error ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS poll_attempt_count ON TABLE mcp_task TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS consecutive_poll_error_count ON TABLE mcp_task TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS next_poll_at ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS cancel_attempt_count ON TABLE mcp_task TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS last_cancel_error ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS next_cancel_at ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notification_status ON TABLE mcp_task TYPE string DEFAULT 'none';
    DEFINE FIELD IF NOT EXISTS notification_error ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notification_attempt_count ON TABLE mcp_task TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS notification_run_id ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notification_next_at ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notification_lease_owner ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notification_lease_expires_at ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notification_dispatch_attempt ON TABLE mcp_task TYPE int DEFAULT 0;
    UPDATE mcp_task SET notification_dispatch_attempt = 0 WHERE notification_dispatch_attempt = NONE;
    DEFINE FIELD IF NOT EXISTS notification_capacity_wait_count ON TABLE mcp_task TYPE int DEFAULT 0;
    UPDATE mcp_task SET notification_capacity_wait_count = 0 WHERE notification_capacity_wait_count = NONE;
    DEFINE FIELD IF NOT EXISTS lease_owner ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS lease_expires_at ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS completed_at ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE mcp_task TYPE string;
    DEFINE INDEX IF NOT EXISTS mcp_task_owner_thread ON TABLE mcp_task FIELDS owner_id, thread_id, created_at;
    DEFINE INDEX IF NOT EXISTS mcp_task_owner_record ON TABLE mcp_task FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS mcp_task_poll_scan ON TABLE mcp_task FIELDS status, updated_at;
    DEFINE INDEX IF NOT EXISTS mcp_task_poll_due ON TABLE mcp_task FIELDS status, next_poll_at;
    DEFINE INDEX IF NOT EXISTS mcp_task_cancel_scan ON TABLE mcp_task FIELDS cancel_requested, next_cancel_at;
    DEFINE INDEX IF NOT EXISTS mcp_task_notification_due ON TABLE mcp_task FIELDS status, notification_status, notification_next_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS war_room SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE war_room TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE war_room TYPE string;
    DEFINE FIELD IF NOT EXISTS question ON TABLE war_room TYPE string;
    DEFINE FIELD IF NOT EXISTS policy ON TABLE war_room TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE war_room TYPE string;
    DEFINE FIELD IF NOT EXISTS rounds ON TABLE war_room TYPE int;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE war_room TYPE string;
    DEFINE FIELD IF NOT EXISTS closed_at ON TABLE war_room TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS war_room_owner_record ON TABLE war_room FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS war_room_owner_state ON TABLE war_room FIELDS owner_id, state, created_at;

    DEFINE TABLE IF NOT EXISTS war_room_contribution SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE war_room_contribution TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE war_room_contribution TYPE string;
    DEFINE FIELD IF NOT EXISTS room_id ON TABLE war_room_contribution TYPE string;
    DEFINE FIELD IF NOT EXISTS round ON TABLE war_room_contribution TYPE int;
    DEFINE FIELD IF NOT EXISTS author ON TABLE war_room_contribution TYPE string;
    DEFINE FIELD IF NOT EXISTS stance ON TABLE war_room_contribution TYPE string;
    DEFINE FIELD IF NOT EXISTS body ON TABLE war_room_contribution TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE war_room_contribution TYPE string;
    DEFINE INDEX IF NOT EXISTS war_room_contribution_owner_record ON TABLE war_room_contribution FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS war_room_contribution_room_round ON TABLE war_room_contribution FIELDS owner_id, room_id, round, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS task_event SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE task_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE task_event TYPE string;
    DEFINE FIELD IF NOT EXISTS task_id ON TABLE task_event TYPE record<task> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE task_event TYPE number;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE task_event TYPE string;
    DEFINE FIELD IF NOT EXISTS from_state ON TABLE task_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS to_state ON TABLE task_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS worker_id ON TABLE task_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE task_event TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE task_event TYPE datetime;
    DEFINE INDEX IF NOT EXISTS task_event_task_seq ON TABLE task_event FIELDS task_id, seq UNIQUE;
    DEFINE INDEX IF NOT EXISTS task_event_proactive_failure_scan ON TABLE task_event FIELDS kind, to_state, created_at, record_id;
    DEFINE INDEX IF NOT EXISTS task_event_proactive_ready_scan ON TABLE task_event FIELDS kind, created_at, record_id;
    "#,
    // The task graph. The edges are record links, so the dependency walk is a
    // traversal and a delete of a task removes its edges with it. As with every
    // edge table, this one is schemaless and does not constrain `in` or `out`.
    r#"
    DEFINE TABLE IF NOT EXISTS task_dep TYPE RELATION IN task OUT task SCHEMAFULL;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE task_dep TYPE string DEFAULT 'depends_on';
    DEFINE FIELD IF NOT EXISTS weight ON TABLE task_dep TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE task_dep TYPE datetime;
    "#,
    // The run that executed one leased task attempt. This is a relation rather
    // than a column on the run so the task history survives run deletion policy
    // and the attempt ordering is queryable without a join table in Rust.
    r#"
    DEFINE TABLE IF NOT EXISTS task_run TYPE RELATION IN task OUT run SCHEMAFULL;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE task_run TYPE string;
    DEFINE FIELD IF NOT EXISTS attempt ON TABLE task_run TYPE number;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE task_run TYPE datetime;
    DEFINE INDEX IF NOT EXISTS task_run_edge ON TABLE task_run FIELDS in, out UNIQUE;
    DEFINE INDEX IF NOT EXISTS task_run_task ON TABLE task_run FIELDS owner_id, in, attempt;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS task_route SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE task_route TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE task_route TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE task_route TYPE record<goal> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS source_task_id ON TABLE task_route TYPE record<task> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS target_task_id ON TABLE task_route TYPE record<task> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS condition_json ON TABLE task_route TYPE string;
    DEFINE FIELD IF NOT EXISTS resolved ON TABLE task_route TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS taken ON TABLE task_route TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS evaluated_at ON TABLE task_route TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS task_route_edge ON TABLE task_route FIELDS source_task_id, target_task_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS task_route_goal ON TABLE task_route FIELDS owner_id, goal_id;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS bot SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS name ON TABLE bot TYPE string;
    DEFINE FIELD IF NOT EXISTS display_name ON TABLE bot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS role ON TABLE bot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS model ON TABLE bot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS soul ON TABLE bot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS department ON TABLE bot TYPE string DEFAULT 'engineering';
    DEFINE FIELD IF NOT EXISTS capabilities ON TABLE bot TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS toolsets ON TABLE bot TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS skills ON TABLE bot TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS budget ON TABLE bot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS max_concurrency ON TABLE bot TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS paused_reason ON TABLE bot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS paused_at ON TABLE bot TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE bot TYPE string DEFAULT 'active';
    DEFINE FIELD IF NOT EXISTS heartbeat_at ON TABLE bot TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS heartbeat_task_id ON TABLE bot TYPE option<record<task>>
        REFERENCE ON DELETE UNSET;
    DEFINE FIELD IF NOT EXISTS heartbeat_details ON TABLE bot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS version ON TABLE bot TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS event_seq ON TABLE bot TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS metadata ON TABLE bot TYPE option<object> FLEXIBLE;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE bot TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE bot TYPE datetime;
    DEFINE FIELD IF NOT EXISTS archived_at ON TABLE bot TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS bot_owner_name ON TABLE bot FIELDS owner_id, name UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS bot_profile_revision SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot_profile_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_profile_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_id ON TABLE bot_profile_revision TYPE record<bot> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS revision ON TABLE bot_profile_revision TYPE number;
    DEFINE FIELD IF NOT EXISTS soul ON TABLE bot_profile_revision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS source ON TABLE bot_profile_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS author ON TABLE bot_profile_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS note ON TABLE bot_profile_revision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE bot_profile_revision TYPE datetime;
    DEFINE INDEX IF NOT EXISTS bot_profile_revision_version ON TABLE bot_profile_revision FIELDS owner_id, bot_id, revision UNIQUE;
    DEFINE INDEX IF NOT EXISTS bot_profile_revision_history ON TABLE bot_profile_revision FIELDS owner_id, bot_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS bot_profile_proposal SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot_profile_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_profile_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_id ON TABLE bot_profile_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS base_version ON TABLE bot_profile_proposal TYPE number;
    DEFINE FIELD IF NOT EXISTS proposed_soul ON TABLE bot_profile_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS rationale ON TABLE bot_profile_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS evidence ON TABLE bot_profile_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS proposer ON TABLE bot_profile_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE bot_profile_proposal TYPE string DEFAULT 'pending';
    DEFINE FIELD IF NOT EXISTS reviewer ON TABLE bot_profile_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS review_note ON TABLE bot_profile_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE bot_profile_proposal TYPE datetime;
    DEFINE FIELD IF NOT EXISTS reviewed_at ON TABLE bot_profile_proposal TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS bot_profile_proposal_bot ON TABLE bot_profile_proposal FIELDS owner_id, bot_id, created_at;
    DEFINE INDEX IF NOT EXISTS bot_profile_proposal_state ON TABLE bot_profile_proposal FIELDS owner_id, state;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS workforce_event SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE workforce_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE workforce_event TYPE string;
    DEFINE FIELD IF NOT EXISTS entity_kind ON TABLE workforce_event TYPE string;
    DEFINE FIELD IF NOT EXISTS entity_id ON TABLE workforce_event TYPE string;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE workforce_event TYPE number;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE workforce_event TYPE string;
    DEFINE FIELD IF NOT EXISTS from_state ON TABLE workforce_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS to_state ON TABLE workforce_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS actor ON TABLE workforce_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS message ON TABLE workforce_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE workforce_event TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE workforce_event TYPE datetime;
    DEFINE INDEX IF NOT EXISTS workforce_event_seq ON TABLE workforce_event FIELDS owner_id, entity_kind, entity_id, seq UNIQUE;
    DEFINE INDEX IF NOT EXISTS workforce_event_history ON TABLE workforce_event FIELDS owner_id, entity_kind, entity_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS kill_switch SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE kill_switch TYPE string;
    DEFINE FIELD IF NOT EXISTS active ON TABLE kill_switch TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE kill_switch TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS actor ON TABLE kill_switch TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS event_seq ON TABLE kill_switch TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS changed_at ON TABLE kill_switch TYPE datetime;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS agent_message SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS swarm_id ON TABLE agent_message TYPE option<record<swarm>> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS topic ON TABLE agent_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS from_bot ON TABLE agent_message TYPE record<bot> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS to_bot ON TABLE agent_message TYPE option<record<bot>> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS content ON TABLE agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE agent_message TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS correlation_id ON TABLE agent_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE agent_message TYPE string DEFAULT 'unread';
    DEFINE FIELD IF NOT EXISTS read_at ON TABLE agent_message TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS acked_at ON TABLE agent_message TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE agent_message TYPE datetime;
        DEFINE FIELD IF NOT EXISTS group_id ON TABLE agent_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS pinned ON TABLE agent_message TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS reply_to ON TABLE agent_message TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS agent_message_inbox ON TABLE agent_message FIELDS owner_id, to_bot, status, created_at;
    DEFINE INDEX IF NOT EXISTS agent_message_group ON TABLE agent_message FIELDS owner_id, group_id, created_at;
    DEFINE INDEX IF NOT EXISTS agent_message_swarm ON TABLE agent_message FIELDS owner_id, swarm_id, status, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS bot_model_config SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot_model_config TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_model_config TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_name ON TABLE bot_model_config TYPE string;
    DEFINE FIELD IF NOT EXISTS model ON TABLE bot_model_config TYPE string;
    DEFINE FIELD IF NOT EXISTS provider ON TABLE bot_model_config TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS params ON TABLE bot_model_config TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE bot_model_config TYPE string;
    DEFINE INDEX IF NOT EXISTS bot_model_config_owner_bot ON TABLE bot_model_config FIELDS owner_id, bot_name UNIQUE;
    DEFINE TABLE IF NOT EXISTS bot_routine SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot_routine TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_routine TYPE string;
    DEFINE FIELD IF NOT EXISTS id ON TABLE bot_routine TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_name ON TABLE bot_routine TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE bot_routine TYPE string;
    DEFINE FIELD IF NOT EXISTS steps ON TABLE bot_routine TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS trigger ON TABLE bot_routine TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS state ON TABLE bot_routine TYPE string DEFAULT 'active';
    DEFINE FIELD IF NOT EXISTS runs ON TABLE bot_routine TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE bot_routine TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE bot_routine TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS bot_routine_owner_name ON TABLE bot_routine FIELDS owner_id, bot_name, name UNIQUE;
    DEFINE TABLE IF NOT EXISTS managed_subagent SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS id ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS role ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_name ON TABLE managed_subagent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS parent_run_id ON TABLE managed_subagent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS checkpoint ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS result ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS last_heartbeat_at ON TABLE managed_subagent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE managed_subagent TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS managed_subagent_owner_name ON TABLE managed_subagent FIELDS owner_id, name UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS swarm SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE swarm TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE swarm TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE swarm TYPE option<record<goal>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS name ON TABLE swarm TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE swarm TYPE string DEFAULT 'planning';
    DEFINE FIELD IF NOT EXISTS strategy ON TABLE swarm TYPE string DEFAULT 'goal_dag';
    DEFINE FIELD IF NOT EXISTS max_concurrency ON TABLE swarm TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS budget ON TABLE swarm TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS plan_summary ON TABLE swarm TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS result ON TABLE swarm TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS error ON TABLE swarm TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS terminal_reason ON TABLE swarm TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS event_seq ON TABLE swarm TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE swarm TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE swarm TYPE datetime;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE swarm TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS ended_at ON TABLE swarm TYPE option<datetime>;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS swarm_plan_revision SCHEMAFULL
        CHANGEFEED 365d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE swarm_plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE swarm_plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS swarm_id ON TABLE swarm_plan_revision TYPE record<swarm>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS version ON TABLE swarm_plan_revision TYPE number;
    DEFINE FIELD IF NOT EXISTS base_version ON TABLE swarm_plan_revision TYPE number;
    DEFINE FIELD IF NOT EXISTS state ON TABLE swarm_plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS plan_json ON TABLE swarm_plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS rationale ON TABLE swarm_plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS proposer ON TABLE swarm_plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS reviewer ON TABLE swarm_plan_revision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS review_note ON TABLE swarm_plan_revision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE swarm_plan_revision TYPE datetime;
    DEFINE FIELD IF NOT EXISTS reviewed_at ON TABLE swarm_plan_revision TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS swarm_plan_revision_version ON TABLE swarm_plan_revision FIELDS swarm_id, version UNIQUE;
    DEFINE INDEX IF NOT EXISTS swarm_plan_revision_state ON TABLE swarm_plan_revision FIELDS owner_id, swarm_id, state;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS swarm_member TYPE RELATION IN swarm OUT bot SCHEMAFULL;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE swarm_member TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS kind ON TABLE swarm_member TYPE string DEFAULT 'member';
    DEFINE FIELD IF NOT EXISTS weight ON TABLE swarm_member TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE swarm_member TYPE datetime;
    DEFINE FIELD IF NOT EXISTS role ON TABLE swarm_member TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE swarm_member TYPE string DEFAULT 'active';
    DEFINE FIELD IF NOT EXISTS joined_at ON TABLE swarm_member TYPE datetime;
    DEFINE INDEX IF NOT EXISTS swarm_member_edge ON TABLE swarm_member FIELDS in, out UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS tool_invocation SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE tool_invocation TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE tool_invocation TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE tool_invocation TYPE record<run>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS call_id ON TABLE tool_invocation TYPE string;
    DEFINE FIELD IF NOT EXISTS tool_name ON TABLE tool_invocation TYPE string;
    DEFINE FIELD IF NOT EXISTS args_digest ON TABLE tool_invocation TYPE string;
    DEFINE FIELD IF NOT EXISTS retry_safe ON TABLE tool_invocation TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS status ON TABLE tool_invocation TYPE string DEFAULT 'pending';
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE tool_invocation TYPE datetime;
    DEFINE FIELD IF NOT EXISTS finished_at ON TABLE tool_invocation TYPE option<datetime>;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS tool_effect_reconciliation SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE tool_effect_reconciliation TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE tool_effect_reconciliation TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE tool_effect_reconciliation TYPE record<run>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS call_id ON TABLE tool_effect_reconciliation TYPE string;
    DEFINE FIELD IF NOT EXISTS disposition ON TABLE tool_effect_reconciliation TYPE string ASSERT $value IN ['applied','not_applied','still_uncertain'];
    DEFINE FIELD IF NOT EXISTS reviewer ON TABLE tool_effect_reconciliation TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE tool_effect_reconciliation TYPE string;
    DEFINE FIELD IF NOT EXISTS evidence_json ON TABLE tool_effect_reconciliation TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE tool_effect_reconciliation TYPE datetime;
    DEFINE INDEX IF NOT EXISTS tool_effect_reconciliation_lookup ON TABLE tool_effect_reconciliation FIELDS owner_id, run_id, call_id, created_at;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS tool_invocation_call ON TABLE tool_invocation
        FIELDS run_id, call_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS tool_invocation_lookup ON TABLE tool_invocation
        FIELDS owner_id, run_id, tool_name, args_digest, started_at;
    DEFINE INDEX IF NOT EXISTS tool_invocation_pending ON TABLE tool_invocation
        FIELDS owner_id, status;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS approval SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE approval TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE approval TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE approval TYPE option<record<run>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE approval TYPE option<record<thread>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS call_id ON TABLE approval TYPE string;
    DEFINE FIELD IF NOT EXISTS tool_name ON TABLE approval TYPE string;
    DEFINE FIELD IF NOT EXISTS arguments ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS args_redacted ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS argument_digest ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS risk ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE approval TYPE string DEFAULT 'pending';
    DEFINE FIELD IF NOT EXISTS decided_by ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS decided_at ON TABLE approval TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE approval TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS consumed_at ON TABLE approval TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS decision_scope ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS note ON TABLE approval TYPE option<string>;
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
    DEFINE FIELD IF NOT EXISTS seq ON TABLE audit_event TYPE int;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS action ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS actor ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS actor_id ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE audit_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS session_id ON TABLE audit_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE audit_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tool_name ON TABLE audit_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tool_call_id ON TABLE audit_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS source_id ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS source_sequence ON TABLE audit_event TYPE int;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS audit_event_created ON TABLE audit_event FIELDS created_at;
    DEFINE INDEX IF NOT EXISTS audit_event_seq ON TABLE audit_event FIELDS seq UNIQUE;
    DEFINE INDEX IF NOT EXISTS audit_event_source ON TABLE audit_event FIELDS source_id, source_sequence UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS audit_cursor SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS key ON TABLE audit_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE audit_cursor TYPE int;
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
    DEFINE FIELD IF NOT EXISTS cached ON TABLE usage_record TYPE option<number>;
    DEFINE FIELD IF NOT EXISTS reasoning ON TABLE usage_record TYPE option<number>;
    DEFINE FIELD IF NOT EXISTS cost_micros ON TABLE usage_record TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS latency_ms ON TABLE usage_record TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS ok ON TABLE usage_record TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS error_kind ON TABLE usage_record TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE usage_record TYPE datetime;
    DEFINE INDEX IF NOT EXISTS usage_record_owner_record ON TABLE usage_record
        FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS usage_record_owner_run ON TABLE usage_record
        FIELDS owner_id, run_id;
    DEFINE INDEX IF NOT EXISTS usage_record_owner_created ON TABLE usage_record
        FIELDS owner_id, created_at;
    "#,
    // Routing decisions for operator review.
    r#"
    DEFINE TABLE IF NOT EXISTS routing_decision SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE routing_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE routing_decision TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE routing_decision TYPE option<record<run>>
        REFERENCE ON DELETE UNSET;
    DEFINE FIELD IF NOT EXISTS parent_run_id ON TABLE routing_decision TYPE option<record<run>>
        REFERENCE ON DELETE UNSET;
    DEFINE FIELD IF NOT EXISTS task_digest ON TABLE routing_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS required_capabilities ON TABLE routing_decision TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS candidates_json ON TABLE routing_decision TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS selected_bot_id ON TABLE routing_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS selected_bot_name ON TABLE routing_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS method ON TABLE routing_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE routing_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE routing_decision TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS routing_decision_owner ON TABLE routing_decision FIELDS owner_id, created_at;
    "#,
    // Goal loops (persistent objectives with acceptance criteria).
    r#"
    DEFINE TABLE IF NOT EXISTS goal_loop SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE goal_loop TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE goal_loop TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE goal_loop TYPE record<thread>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS objective ON TABLE goal_loop TYPE string;
    DEFINE FIELD IF NOT EXISTS acceptance ON TABLE goal_loop TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS state ON TABLE goal_loop TYPE string;
    DEFINE FIELD IF NOT EXISTS max_turns ON TABLE goal_loop TYPE int DEFAULT 4;
    DEFINE FIELD IF NOT EXISTS turns_used ON TABLE goal_loop TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS last_verdict ON TABLE goal_loop TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS last_reason ON TABLE goal_loop TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE goal_loop TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE goal_loop TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS goal_loop_owner_thread ON TABLE goal_loop FIELDS owner_id, thread_id, created_at;
    "#,
    // Individual turns of a goal loop.
    r#"
    DEFINE TABLE IF NOT EXISTS goal_loop_turn SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE goal_loop_turn TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE goal_loop_turn TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS goal_loop_id ON TABLE goal_loop_turn TYPE record<goal_loop>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS turn ON TABLE goal_loop_turn TYPE int;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE goal_loop_turn TYPE option<record<run>>
        REFERENCE ON DELETE UNSET;
    DEFINE FIELD IF NOT EXISTS verdict ON TABLE goal_loop_turn TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE goal_loop_turn TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS raw_verdict ON TABLE goal_loop_turn TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE goal_loop_turn TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS goal_loop_turn_goal ON TABLE goal_loop_turn FIELDS goal_loop_id, turn;
    "#,
    // Projects: the tenant unit of collaborative multi-agent work. Every satellite
    // table references its project with ON DELETE CASCADE, so deleting a project
    // removes its decisions, locks, handoffs, conflicts and history atomically.
    r#"
    DEFINE TABLE IF NOT EXISTS project SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS name ON TABLE project TYPE string;
    DEFINE FIELD IF NOT EXISTS description ON TABLE project TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS constitution ON TABLE project TYPE string;
    DEFINE FIELD IF NOT EXISTS phase ON TABLE project TYPE string DEFAULT 'discovery';
    DEFINE FIELD IF NOT EXISTS state ON TABLE project TYPE string DEFAULT 'active';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE project TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS archived_at ON TABLE project TYPE option<datetime>;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS project_name ON TABLE project FIELDS owner_id, name UNIQUE;
    DEFINE INDEX IF NOT EXISTS project_state ON TABLE project FIELDS owner_id, state;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS project_decision SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_decision TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_decision TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS title ON TABLE project_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE project_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS options ON TABLE project_decision TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_decision TYPE string DEFAULT 'open';
    DEFINE FIELD IF NOT EXISTS author ON TABLE project_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_decision TYPE datetime;
    DEFINE FIELD IF NOT EXISTS decided_at ON TABLE project_decision TYPE option<datetime>;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS project_decision_project
        ON TABLE project_decision FIELDS project_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS project_lock SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_lock TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_lock TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_lock TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS resource ON TABLE project_lock TYPE string;
    DEFINE FIELD IF NOT EXISTS holder ON TABLE project_lock TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_lock TYPE string DEFAULT 'held';
    DEFINE FIELD IF NOT EXISTS detail ON TABLE project_lock TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_lock TYPE datetime;
    DEFINE FIELD IF NOT EXISTS released_at ON TABLE project_lock TYPE option<datetime>;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS project_lock_resource
        ON TABLE project_lock FIELDS project_id, resource, state;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS project_lock_request SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_lock_request TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_lock_request TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_lock_request TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS resource ON TABLE project_lock_request TYPE string;
    DEFINE FIELD IF NOT EXISTS requester ON TABLE project_lock_request TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_lock_request TYPE string DEFAULT 'pending';
    DEFINE FIELD IF NOT EXISTS reason ON TABLE project_lock_request TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_lock_request TYPE datetime;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE project_lock_request TYPE option<datetime>;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS project_lock_request_project
        ON TABLE project_lock_request FIELDS project_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS project_handoff SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_handoff TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_handoff TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS from_agent ON TABLE project_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS to_agent ON TABLE project_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE project_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS context ON TABLE project_handoff TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_handoff TYPE string DEFAULT 'offered';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_handoff TYPE datetime;
    DEFINE FIELD IF NOT EXISTS accepted_at ON TABLE project_handoff TYPE option<datetime>;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS project_handoff_project
        ON TABLE project_handoff FIELDS project_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS project_conflict SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_conflict TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_conflict TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE project_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS subject ON TABLE project_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE project_conflict TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_conflict TYPE string DEFAULT 'open';
    DEFINE FIELD IF NOT EXISTS resolution ON TABLE project_conflict TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_conflict TYPE datetime;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE project_conflict TYPE option<datetime>;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS project_conflict_project
        ON TABLE project_conflict FIELDS project_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS project_checkpoint SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_checkpoint TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_checkpoint TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_checkpoint TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS label ON TABLE project_checkpoint TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_checkpoint TYPE string DEFAULT 'active';
    DEFINE FIELD IF NOT EXISTS diff ON TABLE project_checkpoint TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_checkpoint TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS project_checkpoint_project
        ON TABLE project_checkpoint FIELDS project_id, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS project_crew SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_crew TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_crew TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_crew TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS agent ON TABLE project_crew TYPE string;
    DEFINE FIELD IF NOT EXISTS role ON TABLE project_crew TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_crew TYPE string DEFAULT 'active';
    DEFINE FIELD IF NOT EXISTS joined_at ON TABLE project_crew TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS project_crew_member
        ON TABLE project_crew FIELDS project_id, agent UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS project_presence SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_presence TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_presence TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_presence TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS agent ON TABLE project_presence TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE project_presence TYPE string DEFAULT 'online';
    DEFINE FIELD IF NOT EXISTS last_seen_at ON TABLE project_presence TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS project_presence_member
        ON TABLE project_presence FIELDS project_id, agent UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS project_event SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_event TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_event TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE project_event TYPE number;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE project_event TYPE string;
    DEFINE FIELD IF NOT EXISTS actor ON TABLE project_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS message ON TABLE project_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE project_event TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_event TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS project_event_seq
        ON TABLE project_event FIELDS project_id, seq UNIQUE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS project_trajectory SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_trajectory TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_trajectory TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_trajectory TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE project_trajectory TYPE string;
    DEFINE FIELD IF NOT EXISTS step ON TABLE project_trajectory TYPE number;
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_trajectory TYPE string DEFAULT 'pending';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_trajectory TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS project_trajectory_goal
        ON TABLE project_trajectory FIELDS project_id, goal_id, step;
    "#,
    // Bot revisions, agent messages, workforce events, and the fleet kill switch
    // are defined once in SCHEMA. Repeating them here used incompatible field
    // types that IF NOT EXISTS silently ignored on an existing installation.
    // The exact swarm assignment of a task. An edge rather than a column, so a
    // task's swarm history survives reassignment and is queryable as a traversal.
    r#"
    DEFINE TABLE IF NOT EXISTS task_swarm TYPE RELATION IN swarm OUT task SCHEMAFULL;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE task_swarm TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS kind ON TABLE task_swarm TYPE string DEFAULT 'assigned';
    DEFINE FIELD IF NOT EXISTS assigned_at ON TABLE task_swarm TYPE datetime;
    DEFINE FIELD IF NOT EXISTS assigned_bot ON TABLE task_swarm TYPE option<record<bot>>
        REFERENCE ON DELETE UNSET;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS task_swarm_edge ON TABLE task_swarm FIELDS in, out UNIQUE;
    "#,
    // The turn scorecards: one self-review row per reviewed turn. The
    // efficacy signal Hermes's file-shaped telemetry cannot express —
    // transactional, owner-scoped, queryable per thread and across threads.
    r#"
    DEFINE TABLE IF NOT EXISTS review_scorecard SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE review_scorecard TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE review_scorecard TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE review_scorecard TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE review_scorecard TYPE string;
    DEFINE FIELD IF NOT EXISTS turn ON TABLE review_scorecard TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS verdict ON TABLE review_scorecard TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_adherence ON TABLE review_scorecard TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS tool_efficiency ON TABLE review_scorecard TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS verification_evidence ON TABLE review_scorecard TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS what_worked ON TABLE review_scorecard TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS what_failed ON TABLE review_scorecard TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS next_turn_improvement ON TABLE review_scorecard TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS proposals ON TABLE review_scorecard TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS model ON TABLE review_scorecard TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS duration_ms ON TABLE review_scorecard TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE review_scorecard TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS review_scorecard_owner_thread ON TABLE review_scorecard FIELDS owner_id, thread_id, created_at;
    DEFINE INDEX IF NOT EXISTS review_scorecard_owner_recent ON TABLE review_scorecard FIELDS owner_id, created_at;
    "#,
    // Archive-only import envelopes are defined by isolated conversion tooling.
    // Existing archive tables/records are not removed from populated datastores.
    // Operator notifications and preferences are scoped by authenticated owner.
    r#"
    DEFINE TABLE IF NOT EXISTS ops_notification SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE ops_notification TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE ops_notification TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE ops_notification TYPE string;
    DEFINE FIELD IF NOT EXISTS title ON TABLE ops_notification TYPE string;
    DEFINE FIELD IF NOT EXISTS body ON TABLE ops_notification TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS subject ON TABLE ops_notification TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS state ON TABLE ops_notification TYPE string
        ASSERT $value IN ['unread', 'read'];
    DEFINE FIELD IF NOT EXISTS read_at ON TABLE ops_notification TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE ops_notification TYPE string;
    DEFINE INDEX IF NOT EXISTS ops_notification_owner_record ON TABLE ops_notification
        FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS ops_notification_owner_state_created ON TABLE ops_notification
        FIELDS owner_id, state, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS ops_notification_preference SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE ops_notification_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE ops_notification_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE ops_notification_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE ops_notification_preference TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS channel ON TABLE ops_notification_preference TYPE string DEFAULT 'inapp';
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE ops_notification_preference TYPE string;
    DEFINE INDEX IF NOT EXISTS ops_notification_preference_owner_kind ON TABLE ops_notification_preference
        FIELDS owner_id, kind UNIQUE;
    "#,
    // Installation-level operator records. Credential values never enter this schema;
    // only requests and their lifecycle are persisted here.
    r#"
    DEFINE TABLE IF NOT EXISTS benchmark_result SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE benchmark_result TYPE string;
    DEFINE FIELD IF NOT EXISTS suite ON TABLE benchmark_result TYPE string;
    DEFINE FIELD IF NOT EXISTS score ON TABLE benchmark_result TYPE float ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS cases ON TABLE benchmark_result TYPE string;
    DEFINE FIELD IF NOT EXISTS passed ON TABLE benchmark_result TYPE int;
    DEFINE FIELD IF NOT EXISTS failed ON TABLE benchmark_result TYPE int;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE benchmark_result TYPE string;
    DEFINE INDEX IF NOT EXISTS benchmark_result_record_id ON TABLE benchmark_result FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS benchmark_result_suite_created ON TABLE benchmark_result FIELDS suite, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS credential_request SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE credential_request TYPE string;
    DEFINE FIELD IF NOT EXISTS provider ON TABLE credential_request TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE credential_request TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE credential_request TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE credential_request TYPE string ASSERT $value IN ['pending', 'supplied', 'cleared'];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE credential_request TYPE string;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE credential_request TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS credential_request_record_id ON TABLE credential_request FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS credential_request_state_created ON TABLE credential_request FIELDS state, created_at;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS rsi_prediction SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE rsi_prediction TYPE string;
    DEFINE FIELD IF NOT EXISTS predicted ON TABLE rsi_prediction TYPE float ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE rsi_prediction TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE rsi_prediction TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE rsi_prediction TYPE string;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE rsi_prediction TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS rsi_prediction_record_id ON TABLE rsi_prediction FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS rsi_prediction_created ON TABLE rsi_prediction FIELDS created_at;
    DEFINE TABLE IF NOT EXISTS repair_attempt SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE repair_attempt TYPE string;
    DEFINE FIELD IF NOT EXISTS loop_id ON TABLE repair_attempt TYPE string;
    DEFINE FIELD IF NOT EXISTS iteration ON TABLE repair_attempt TYPE int ASSERT $value >= 1;
    DEFINE FIELD IF NOT EXISTS command ON TABLE repair_attempt TYPE string;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE repair_attempt TYPE string ASSERT $value IN ['passed', 'failed', 'error'];
    DEFINE FIELD IF NOT EXISTS failure_class ON TABLE repair_attempt TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE repair_attempt TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE repair_attempt TYPE string;
    DEFINE INDEX IF NOT EXISTS repair_attempt_record_id ON TABLE repair_attempt FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS repair_attempt_loop_iteration ON TABLE repair_attempt FIELDS loop_id, iteration;
    DEFINE TABLE IF NOT EXISTS repair_handoff SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE repair_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS loop_id ON TABLE repair_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE repair_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE repair_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS attempts ON TABLE repair_handoff TYPE int;
    DEFINE FIELD IF NOT EXISTS state ON TABLE repair_handoff TYPE string ASSERT $value IN ['open', 'resolved'];
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE repair_handoff TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE repair_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE repair_handoff TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS resolution ON TABLE repair_handoff TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS repair_handoff_record_id ON TABLE repair_handoff FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS repair_handoff_state_created ON TABLE repair_handoff FIELDS state, created_at;
    DEFINE TABLE IF NOT EXISTS phoenix_estop SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_estop TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE phoenix_estop TYPE string ASSERT $value IN ['global', 'owner'];
    DEFINE FIELD IF NOT EXISTS reason ON TABLE phoenix_estop TYPE string ASSERT string::len($value) > 0 AND string::len($value) <= 2000;
    DEFINE FIELD IF NOT EXISTS raised_by ON TABLE phoenix_estop TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_estop TYPE string ASSERT $value IN ['active', 'cleared'];
    DEFINE FIELD IF NOT EXISTS active_scope ON TABLE phoenix_estop TYPE option<string> VALUE IF state = 'active' { scope } ELSE { NONE };
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_estop TYPE string;
    DEFINE FIELD IF NOT EXISTS cleared_at ON TABLE phoenix_estop TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS cleared_by ON TABLE phoenix_estop TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS note ON TABLE phoenix_estop TYPE option<string> ASSERT $value = NONE OR string::len($value) <= 2000;
    DEFINE INDEX IF NOT EXISTS phoenix_estop_record_id ON TABLE phoenix_estop FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_estop_active_scope ON TABLE phoenix_estop FIELDS active_scope UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_estop_created ON TABLE phoenix_estop FIELDS created_at;
    "#,
];

/// The statements that create the event triggers.
///
/// SurrealDB events fire *after* the transaction commits, which is exactly the point
/// Phoenix needs: a side effect must never be able to fail the write it observes.
///
/// Both triggers below are **invariants, not logging**. A trigger that only writes a
/// log line is a trigger that nothing depends on; a trigger that maintains a
/// constraint the write itself would otherwise break is the reason the feature exists.
pub const EVENT_SCHEMA: &[&str] = &[
    r#"
    DEFINE EVENT IF NOT EXISTS memory_item_supersedes ON TABLE memory_item
        WHEN $event = 'CREATE' AND $after.key != NONE
        THEN {
            -- A keyed record *is* the current value of that key, so creating one
            -- supersedes the record it replaces. Enforcing the rule here, inside the
            -- same commit as the write that breaks it, means no reader can ever
            -- observe two live records with the same key.
            UPDATE memory_item SET
                state = 'superseded',
                superseded_by = $after.record_id,
                updated_at = time::now()
            WHERE scope = $after.scope
              AND owner_id = $after.owner_id
              AND key = $after.key
              AND state = 'active'
              AND record_id != $after.record_id;
        };
    "#,
    r#"
    DEFINE EVENT IF NOT EXISTS run_event_closes_run ON TABLE run_event
        WHEN $event = 'CREATE' AND $after.kind IN ['completed', 'failed', 'cancelled']
        THEN {
            -- The journal is the source of truth and the run row is a projection of
            -- it, so a terminal event is what closes the run. `run_id` is already a
            -- record, so it is compared against the record id itself. `UPDATE … WHERE`
            -- never creates a record, so a terminal event for a run that has already
            -- been deleted is a no-op rather than a sparse, invalid record.
            UPDATE run SET state = $after.kind, ended_at = time::now(), updated_at = time::now()
            WHERE id = $after.run_id
              AND owner_id = $after.owner_id
              AND state NOT IN ['completed', 'failed', 'cancelled'];
        };
    "#,
];

/// Mod policy rules, review holds and immutable decision history.
pub const MOD_SCHEMA: &[&str] = &[r#"
    DEFINE TABLE IF NOT EXISTS mod_rule SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE mod_rule TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE mod_rule TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS origin ON TABLE mod_rule TYPE string;
    DEFINE FIELD IF NOT EXISTS position ON TABLE mod_rule TYPE int;
    DEFINE FIELD IF NOT EXISTS command_pattern ON TABLE mod_rule TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS argument_contains ON TABLE mod_rule TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS action ON TABLE mod_rule TYPE string ASSERT $value IN ['hold', 'deny', 'note'];
    DEFINE FIELD IF NOT EXISTS reason ON TABLE mod_rule TYPE string;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE mod_rule TYPE bool;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE mod_rule TYPE string;
    DEFINE INDEX IF NOT EXISTS mod_rule_record_id ON TABLE mod_rule FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS mod_rule_order ON TABLE mod_rule FIELDS position, created_at;

    DEFINE TABLE IF NOT EXISTS mod_hold SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE mod_hold TYPE string;
    DEFINE FIELD IF NOT EXISTS command ON TABLE mod_hold TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS arguments ON TABLE mod_hold TYPE string;
    DEFINE FIELD IF NOT EXISTS rule_id ON TABLE mod_hold TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE mod_hold TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE mod_hold TYPE string ASSERT $value IN ['held', 'released', 'approved'];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE mod_hold TYPE string;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE mod_hold TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS resolved_by ON TABLE mod_hold TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS note ON TABLE mod_hold TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS mod_hold_record_id ON TABLE mod_hold FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS mod_hold_state_created ON TABLE mod_hold FIELDS state, created_at;

    DEFINE TABLE IF NOT EXISTS mod_audit SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE mod_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS command ON TABLE mod_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS decision ON TABLE mod_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS rule_id ON TABLE mod_audit TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE mod_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS actor ON TABLE mod_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE mod_audit TYPE string;
    DEFINE INDEX IF NOT EXISTS mod_audit_record_id ON TABLE mod_audit FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS mod_audit_created ON TABLE mod_audit FIELDS created_at;
"#];

/// Owner-scoped Company OS aggregates and append-only autonomous-loop ticks.
pub const COMPANY_OS_SCHEMA: &[&str] = &[r#"
    DEFINE TABLE IF NOT EXISTS phoenix_company_document SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_company_document TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS company_id ON TABLE phoenix_company_document TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS revision ON TABLE phoenix_company_document TYPE int ASSERT $value > 0;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE phoenix_company_document TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_company_document TYPE string;
    DEFINE INDEX IF NOT EXISTS phoenix_company_document_owner_company ON TABLE phoenix_company_document FIELDS owner_id, company_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS phoenix_company_tick SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_company_tick TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS company_id ON TABLE phoenix_company_tick TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS tick_id ON TABLE phoenix_company_tick TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE phoenix_company_tick TYPE float;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_company_tick TYPE string;
    DEFINE INDEX IF NOT EXISTS phoenix_company_tick_identity ON TABLE phoenix_company_tick FIELDS owner_id, company_id, tick_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_company_tick_recent ON TABLE phoenix_company_tick FIELDS owner_id, company_id, started_at;

    DEFINE TABLE IF NOT EXISTS phoenix_company_figure SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_company_figure TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS company_id ON TABLE phoenix_company_figure TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS figure_id ON TABLE phoenix_company_figure TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS basis ON TABLE phoenix_company_figure TYPE string ASSERT $value IN ['actual', 'budgeted', 'projected', 'quote'];
    DEFINE FIELD IF NOT EXISTS recorded_at ON TABLE phoenix_company_figure TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_company_figure TYPE string;
    DEFINE INDEX IF NOT EXISTS phoenix_company_figure_identity ON TABLE phoenix_company_figure FIELDS owner_id, company_id, figure_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_company_figure_recent ON TABLE phoenix_company_figure FIELDS owner_id, company_id, recorded_at;
    DEFINE INDEX IF NOT EXISTS phoenix_company_figure_basis ON TABLE phoenix_company_figure FIELDS owner_id, company_id, basis, recorded_at;
"#];

/// Installed skill records and their curation lifecycle.
pub const SKILL_SCHEMA: &[&str] = &[r#"
    DEFINE TABLE IF NOT EXISTS skill SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE skill TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE skill TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS version ON TABLE skill TYPE string;
    DEFINE FIELD IF NOT EXISTS path ON TABLE skill TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS description ON TABLE skill TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS manifest ON TABLE skill TYPE string;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE skill TYPE bool;
    DEFINE FIELD IF NOT EXISTS installed_at ON TABLE skill TYPE string;
    DEFINE FIELD IF NOT EXISTS checksum ON TABLE skill TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS skill_name ON TABLE skill FIELDS name UNIQUE;

    DEFINE TABLE IF NOT EXISTS skill_tier SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS skill_name ON TABLE skill_tier TYPE string;
    DEFINE FIELD IF NOT EXISTS tier ON TABLE skill_tier TYPE string ASSERT $value IN ['observed', 'candidate', 'loadable', 'graduated', 'quarantined'];
    DEFINE FIELD IF NOT EXISTS reason ON TABLE skill_tier TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS promoted_at ON TABLE skill_tier TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE skill_tier TYPE string;
    DEFINE INDEX IF NOT EXISTS skill_tier_name ON TABLE skill_tier FIELDS skill_name UNIQUE;
    DEFINE INDEX IF NOT EXISTS skill_tier_tier ON TABLE skill_tier FIELDS tier, skill_name;

    DEFINE TABLE IF NOT EXISTS skill_proposal SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS skill_name ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS title ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS body ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS rationale ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS evidence ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE skill_proposal TYPE string ASSERT $value IN ['proposed', 'evaluated', 'approved', 'rejected'];
    DEFINE FIELD IF NOT EXISTS author ON TABLE skill_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS reviewed_at ON TABLE skill_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS reviewed_by ON TABLE skill_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS review_note ON TABLE skill_proposal TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS skill_proposal_record_id ON TABLE skill_proposal FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS skill_proposal_skill_state_created ON TABLE skill_proposal FIELDS skill_name, state, created_at;

    DEFINE TABLE IF NOT EXISTS skill_usage SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS skill_name ON TABLE skill_usage TYPE string;
    DEFINE FIELD IF NOT EXISTS count ON TABLE skill_usage TYPE int DEFAULT 0 ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS last_used_at ON TABLE skill_usage TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE skill_usage TYPE string;
    DEFINE INDEX IF NOT EXISTS skill_usage_name ON TABLE skill_usage FIELDS skill_name UNIQUE;
    DEFINE INDEX IF NOT EXISTS skill_usage_count ON TABLE skill_usage FIELDS count;

    DEFINE TABLE IF NOT EXISTS skill_pin SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS skill_name ON TABLE skill_pin TYPE string;
    DEFINE FIELD IF NOT EXISTS pinned_at ON TABLE skill_pin TYPE string;
    DEFINE INDEX IF NOT EXISTS skill_pin_name ON TABLE skill_pin FIELDS skill_name UNIQUE;

    DEFINE TABLE IF NOT EXISTS skill_revision SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE skill_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS skill_name ON TABLE skill_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS version ON TABLE skill_revision TYPE int ASSERT $value > 0;
    DEFINE FIELD IF NOT EXISTS body ON TABLE skill_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS checksum ON TABLE skill_revision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS source ON TABLE skill_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE skill_revision TYPE string;
    DEFINE INDEX IF NOT EXISTS skill_revision_record_id ON TABLE skill_revision FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS skill_revision_version ON TABLE skill_revision FIELDS skill_name, version UNIQUE;

    DEFINE TABLE IF NOT EXISTS skill_graph SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS from_skill ON TABLE skill_graph TYPE string;
    DEFINE FIELD IF NOT EXISTS to_skill ON TABLE skill_graph TYPE string;
    DEFINE FIELD IF NOT EXISTS relation ON TABLE skill_graph TYPE string ASSERT $value IN ['requires', 'complements', 'supersedes', 'conflicts'];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE skill_graph TYPE string;
    DEFINE INDEX IF NOT EXISTS skill_graph_edge ON TABLE skill_graph FIELDS from_skill, to_skill, relation UNIQUE;

    DEFINE TABLE IF NOT EXISTS skill_curator SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE skill_curator TYPE string;
    DEFINE FIELD IF NOT EXISTS action ON TABLE skill_curator TYPE string;
    DEFINE FIELD IF NOT EXISTS skill_name ON TABLE skill_curator TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE skill_curator TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE skill_curator TYPE string;
    DEFINE INDEX IF NOT EXISTS skill_curator_record_id ON TABLE skill_curator FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS skill_curator_created ON TABLE skill_curator FIELDS created_at;
"#];

/// Capability profiles, observations and named team compositions.
pub const CAPABILITY_SCHEMA: &[&str] = &[r#"
    DEFINE TABLE IF NOT EXISTS capability_profile SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS bot_name ON TABLE capability_profile TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS capabilities ON TABLE capability_profile TYPE string;
    DEFINE FIELD IF NOT EXISTS calibration ON TABLE capability_profile TYPE string;
    DEFINE FIELD IF NOT EXISTS version ON TABLE capability_profile TYPE int DEFAULT 1 ASSERT $value > 0;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE capability_profile TYPE string;
    DEFINE INDEX IF NOT EXISTS capability_profile_bot ON TABLE capability_profile FIELDS bot_name UNIQUE;

    DEFINE TABLE IF NOT EXISTS capability_record SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS id ON TABLE capability_record TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_name ON TABLE capability_record TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS capability ON TABLE capability_record TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS status ON TABLE capability_record TYPE string ASSERT $value IN ['observed', 'assigned', 'shadowed', 'retired'];
    DEFINE FIELD IF NOT EXISTS score ON TABLE capability_record TYPE float ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS samples ON TABLE capability_record TYPE int ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE capability_record TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE capability_record TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE capability_record TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS capability_record_id ON TABLE capability_record FIELDS id UNIQUE;
    DEFINE INDEX IF NOT EXISTS capability_record_bot_capability ON TABLE capability_record FIELDS bot_name, capability UNIQUE;

    DEFINE TABLE IF NOT EXISTS capability_composition SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS id ON TABLE capability_composition TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE capability_composition TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS members ON TABLE capability_composition TYPE string;
    DEFINE FIELD IF NOT EXISTS intent ON TABLE capability_composition TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE capability_composition TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE capability_composition TYPE string;
    DEFINE INDEX IF NOT EXISTS capability_composition_id ON TABLE capability_composition FIELDS id UNIQUE;
    DEFINE INDEX IF NOT EXISTS capability_composition_name ON TABLE capability_composition FIELDS name UNIQUE;
"#];

/// Durable plans, run snapshots, ordered run events, triggers and recovery records.
pub const WORKFLOW_SCHEMA: &[&str] = &[r#"
    DEFINE TABLE IF NOT EXISTS phoenix_workflow SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_workflow TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_workflow TYPE string;
    DEFINE FIELD IF NOT EXISTS workflow_id ON TABLE phoenix_workflow TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE phoenix_workflow TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_workflow TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS version ON TABLE phoenix_workflow TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE phoenix_workflow TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS name ON TABLE phoenix_workflow TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_workflow TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS due_at ON TABLE phoenix_workflow TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE phoenix_workflow TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS node ON TABLE phoenix_workflow TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS path ON TABLE phoenix_workflow TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_workflow_id ON TABLE phoenix_workflow FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_workflow_name ON TABLE phoenix_workflow FIELDS name UNIQUE;

    DEFINE TABLE IF NOT EXISTS phoenix_workflow_plan SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_workflow_plan TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_workflow_plan TYPE string;
    DEFINE FIELD IF NOT EXISTS workflow_id ON TABLE phoenix_workflow_plan TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE phoenix_workflow_plan TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_workflow_plan TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS version ON TABLE phoenix_workflow_plan TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE phoenix_workflow_plan TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS name ON TABLE phoenix_workflow_plan TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_workflow_plan TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS due_at ON TABLE phoenix_workflow_plan TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE phoenix_workflow_plan TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS node ON TABLE phoenix_workflow_plan TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS path ON TABLE phoenix_workflow_plan TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_workflow_plan_id ON TABLE phoenix_workflow_plan FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_workflow_plan_version ON TABLE phoenix_workflow_plan FIELDS workflow_id, version UNIQUE;

    DEFINE TABLE IF NOT EXISTS phoenix_workflow_run SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_workflow_run TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_workflow_run TYPE string;
    DEFINE FIELD IF NOT EXISTS workflow_id ON TABLE phoenix_workflow_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE phoenix_workflow_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_workflow_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS version ON TABLE phoenix_workflow_run TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE phoenix_workflow_run TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS name ON TABLE phoenix_workflow_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_workflow_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS due_at ON TABLE phoenix_workflow_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE phoenix_workflow_run TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS node ON TABLE phoenix_workflow_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS path ON TABLE phoenix_workflow_run TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_workflow_run_id ON TABLE phoenix_workflow_run FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_workflow_run_created ON TABLE phoenix_workflow_run FIELDS workflow_id, created_at;

    DEFINE TABLE IF NOT EXISTS phoenix_workflow_event SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_workflow_event TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_workflow_event TYPE string;
    DEFINE FIELD IF NOT EXISTS workflow_id ON TABLE phoenix_workflow_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE phoenix_workflow_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_workflow_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS version ON TABLE phoenix_workflow_event TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE phoenix_workflow_event TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS name ON TABLE phoenix_workflow_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_workflow_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS due_at ON TABLE phoenix_workflow_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE phoenix_workflow_event TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS node ON TABLE phoenix_workflow_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS path ON TABLE phoenix_workflow_event TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_workflow_event_id ON TABLE phoenix_workflow_event FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_workflow_event_seq ON TABLE phoenix_workflow_event FIELDS run_id, seq UNIQUE;

    DEFINE TABLE IF NOT EXISTS phoenix_workflow_trigger SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_workflow_trigger TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_workflow_trigger TYPE string;
    DEFINE FIELD IF NOT EXISTS workflow_id ON TABLE phoenix_workflow_trigger TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE phoenix_workflow_trigger TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_workflow_trigger TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS version ON TABLE phoenix_workflow_trigger TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE phoenix_workflow_trigger TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS name ON TABLE phoenix_workflow_trigger TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_workflow_trigger TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS due_at ON TABLE phoenix_workflow_trigger TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE phoenix_workflow_trigger TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS node ON TABLE phoenix_workflow_trigger TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS path ON TABLE phoenix_workflow_trigger TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_workflow_trigger_id ON TABLE phoenix_workflow_trigger FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_workflow_trigger_due ON TABLE phoenix_workflow_trigger FIELDS enabled, due_at;

    DEFINE TABLE IF NOT EXISTS phoenix_workflow_quarantine SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_workflow_quarantine TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_workflow_quarantine TYPE string;
    DEFINE FIELD IF NOT EXISTS workflow_id ON TABLE phoenix_workflow_quarantine TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE phoenix_workflow_quarantine TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_workflow_quarantine TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS version ON TABLE phoenix_workflow_quarantine TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE phoenix_workflow_quarantine TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS name ON TABLE phoenix_workflow_quarantine TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_workflow_quarantine TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS due_at ON TABLE phoenix_workflow_quarantine TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE phoenix_workflow_quarantine TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS node ON TABLE phoenix_workflow_quarantine TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS path ON TABLE phoenix_workflow_quarantine TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_workflow_quarantine_id ON TABLE phoenix_workflow_quarantine FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_workflow_quarantine_created ON TABLE phoenix_workflow_quarantine FIELDS created_at;

    DEFINE TABLE IF NOT EXISTS phoenix_workflow_worktree SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_workflow_worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_workflow_worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS workflow_id ON TABLE phoenix_workflow_worktree TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE phoenix_workflow_worktree TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_workflow_worktree TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS version ON TABLE phoenix_workflow_worktree TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE phoenix_workflow_worktree TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS name ON TABLE phoenix_workflow_worktree TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_workflow_worktree TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS due_at ON TABLE phoenix_workflow_worktree TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE phoenix_workflow_worktree TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS node ON TABLE phoenix_workflow_worktree TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS path ON TABLE phoenix_workflow_worktree TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_workflow_worktree_id ON TABLE phoenix_workflow_worktree FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_workflow_worktree_run ON TABLE phoenix_workflow_worktree FIELDS run_id, created_at;
"#];

/// OpenAI-compatible assistant/thread/run id mappings over native Phoenix records.
pub const ASSISTANT_SCHEMA: &[&str] = &[r#"
    DEFINE TABLE IF NOT EXISTS assistant_compat SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS id ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_id ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS model ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS instructions ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE assistant_compat TYPE string ASSERT $value IN ['active', 'deleted'];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS deleted_at ON TABLE assistant_compat TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS assistant_compat_record_id ON TABLE assistant_compat FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_compat_owner_id ON TABLE assistant_compat FIELDS owner_id, id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_compat_owner_state_created ON TABLE assistant_compat FIELDS owner_id, state, created_at;

    DEFINE TABLE IF NOT EXISTS assistant_thread SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE assistant_thread TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE assistant_thread TYPE string;
    DEFINE FIELD IF NOT EXISTS compat_id ON TABLE assistant_thread TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE assistant_thread TYPE string;
    DEFINE FIELD IF NOT EXISTS assistant_id ON TABLE assistant_thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE assistant_thread TYPE string;
    DEFINE INDEX IF NOT EXISTS assistant_thread_record_id ON TABLE assistant_thread FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_thread_owner_compat ON TABLE assistant_thread FIELDS owner_id, compat_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_thread_owner_thread ON TABLE assistant_thread FIELDS owner_id, thread_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_thread_owner_created ON TABLE assistant_thread FIELDS owner_id, created_at;

    DEFINE TABLE IF NOT EXISTS assistant_run SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE assistant_run TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE assistant_run TYPE string;
    DEFINE FIELD IF NOT EXISTS compat_id ON TABLE assistant_run TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE assistant_run TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE assistant_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS assistant_id ON TABLE assistant_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE assistant_run TYPE string;
    DEFINE INDEX IF NOT EXISTS assistant_run_record_id ON TABLE assistant_run FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_run_owner_compat ON TABLE assistant_run FIELDS owner_id, compat_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_run_owner_native ON TABLE assistant_run FIELDS owner_id, run_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_run_owner_thread_created ON TABLE assistant_run FIELDS owner_id, thread_id, created_at;
"#];

/// Self-evolution experiments, candidate provenance, evaluation, trace and promotion history.
pub const EVOLUTION_SCHEMA: &[&str] = &[r#"
    DEFINE TABLE IF NOT EXISTS evolution_experiment SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE evolution_experiment TYPE string;
    DEFINE FIELD IF NOT EXISTS target_kind ON TABLE evolution_experiment TYPE string;
    DEFINE FIELD IF NOT EXISTS target_name ON TABLE evolution_experiment TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE evolution_experiment TYPE string;
    DEFINE FIELD IF NOT EXISTS stage ON TABLE evolution_experiment TYPE string;
    DEFINE FIELD IF NOT EXISTS iteration ON TABLE evolution_experiment TYPE int;
    DEFINE FIELD IF NOT EXISTS config_json ON TABLE evolution_experiment TYPE string;
    DEFINE FIELD IF NOT EXISTS dataset_source ON TABLE evolution_experiment TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS baseline_score ON TABLE evolution_experiment TYPE option<float>;
    DEFINE FIELD IF NOT EXISTS best_score ON TABLE evolution_experiment TYPE option<float>;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE evolution_experiment TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS error ON TABLE evolution_experiment TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE evolution_experiment TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE evolution_experiment TYPE string;
    DEFINE INDEX IF NOT EXISTS evolution_experiment_record_id ON TABLE evolution_experiment FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS evolution_experiment_target ON TABLE evolution_experiment FIELDS target_kind, target_name, created_at;
    DEFINE INDEX IF NOT EXISTS evolution_experiment_owner ON TABLE evolution_experiment FIELDS owner_id, created_at;
    DEFINE INDEX IF NOT EXISTS evolution_experiment_owner_status ON TABLE evolution_experiment FIELDS owner_id, status, created_at;

    DEFINE TABLE IF NOT EXISTS evolution_candidate SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE evolution_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS experiment_id ON TABLE evolution_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE evolution_candidate TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS iteration ON TABLE evolution_candidate TYPE int;
    DEFINE FIELD IF NOT EXISTS target_kind ON TABLE evolution_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS target_name ON TABLE evolution_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS body ON TABLE evolution_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS parent_id ON TABLE evolution_candidate TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE evolution_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS score_json ON TABLE evolution_candidate TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS composite ON TABLE evolution_candidate TYPE option<float>;
    DEFINE FIELD IF NOT EXISTS constraints_json ON TABLE evolution_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS rejection_reason ON TABLE evolution_candidate TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS rationale ON TABLE evolution_candidate TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE evolution_candidate TYPE string;
    DEFINE INDEX IF NOT EXISTS evolution_candidate_record_id ON TABLE evolution_candidate FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS evolution_candidate_experiment ON TABLE evolution_candidate FIELDS experiment_id, iteration, created_at;
    DEFINE INDEX IF NOT EXISTS evolution_candidate_owner_experiment ON TABLE evolution_candidate FIELDS owner_id, experiment_id, iteration, created_at;

    DEFINE TABLE IF NOT EXISTS evolution_evaluation SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE evolution_evaluation TYPE string;
    DEFINE FIELD IF NOT EXISTS experiment_id ON TABLE evolution_evaluation TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE evolution_evaluation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS candidate_id ON TABLE evolution_evaluation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS dataset_name ON TABLE evolution_evaluation TYPE string;
    DEFINE FIELD IF NOT EXISTS split ON TABLE evolution_evaluation TYPE string;
    DEFINE FIELD IF NOT EXISTS examples ON TABLE evolution_evaluation TYPE int;
    DEFINE FIELD IF NOT EXISTS score ON TABLE evolution_evaluation TYPE float;
    DEFINE FIELD IF NOT EXISTS metrics_json ON TABLE evolution_evaluation TYPE string;
    DEFINE FIELD IF NOT EXISTS report_json ON TABLE evolution_evaluation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE evolution_evaluation TYPE string;
    DEFINE INDEX IF NOT EXISTS evolution_evaluation_record_id ON TABLE evolution_evaluation FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS evolution_evaluation_experiment ON TABLE evolution_evaluation FIELDS experiment_id, created_at;
    DEFINE INDEX IF NOT EXISTS evolution_evaluation_owner_experiment ON TABLE evolution_evaluation FIELDS owner_id, experiment_id, created_at;

    DEFINE TABLE IF NOT EXISTS evolution_example SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE evolution_example TYPE string;
    DEFINE FIELD IF NOT EXISTS experiment_id ON TABLE evolution_example TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE evolution_example TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS dataset_name ON TABLE evolution_example TYPE string;
    DEFINE FIELD IF NOT EXISTS split ON TABLE evolution_example TYPE string;
    DEFINE FIELD IF NOT EXISTS source ON TABLE evolution_example TYPE string;
    DEFINE FIELD IF NOT EXISTS task_input ON TABLE evolution_example TYPE string;
    DEFINE FIELD IF NOT EXISTS expected_behavior ON TABLE evolution_example TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE evolution_example TYPE string;
    DEFINE INDEX IF NOT EXISTS evolution_example_record_id ON TABLE evolution_example FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS evolution_example_experiment ON TABLE evolution_example FIELDS experiment_id, split;
    DEFINE INDEX IF NOT EXISTS evolution_example_owner_experiment ON TABLE evolution_example FIELDS owner_id, experiment_id, split;

    DEFINE TABLE IF NOT EXISTS evolution_trace SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE evolution_trace TYPE string;
    DEFINE FIELD IF NOT EXISTS experiment_id ON TABLE evolution_trace TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE evolution_trace TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS candidate_id ON TABLE evolution_trace TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS example_id ON TABLE evolution_trace TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS success ON TABLE evolution_trace TYPE bool;
    DEFINE FIELD IF NOT EXISTS score ON TABLE evolution_trace TYPE float;
    DEFINE FIELD IF NOT EXISTS duration_ms ON TABLE evolution_trace TYPE int;
    DEFINE FIELD IF NOT EXISTS retries ON TABLE evolution_trace TYPE int;
    DEFINE FIELD IF NOT EXISTS trace_json ON TABLE evolution_trace TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE evolution_trace TYPE string;
    DEFINE INDEX IF NOT EXISTS evolution_trace_experiment ON TABLE evolution_trace FIELDS experiment_id, created_at;
    DEFINE INDEX IF NOT EXISTS evolution_trace_owner_experiment ON TABLE evolution_trace FIELDS owner_id, experiment_id, created_at;

    DEFINE TABLE IF NOT EXISTS evolution_version SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE evolution_version TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE evolution_version TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS target_kind ON TABLE evolution_version TYPE string;
    DEFINE FIELD IF NOT EXISTS target_name ON TABLE evolution_version TYPE string;
    DEFINE FIELD IF NOT EXISTS version ON TABLE evolution_version TYPE int;
    DEFINE FIELD IF NOT EXISTS body ON TABLE evolution_version TYPE string;
    DEFINE FIELD IF NOT EXISTS live ON TABLE evolution_version TYPE bool;
    DEFINE FIELD IF NOT EXISTS source_candidate_id ON TABLE evolution_version TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS note ON TABLE evolution_version TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE evolution_version TYPE string;
    DEFINE INDEX IF NOT EXISTS evolution_version_record_id ON TABLE evolution_version FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS evolution_version_unique ON TABLE evolution_version FIELDS owner_id, target_kind, target_name, version UNIQUE;
    DEFINE INDEX IF NOT EXISTS evolution_version_history ON TABLE evolution_version FIELDS owner_id, target_kind, target_name, version;

    DEFINE TABLE IF NOT EXISTS evolution_decision SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE evolution_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS experiment_id ON TABLE evolution_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE evolution_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS candidate_id ON TABLE evolution_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS decision ON TABLE evolution_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE evolution_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS decided_by ON TABLE evolution_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE evolution_decision TYPE string;
    DEFINE INDEX IF NOT EXISTS evolution_decision_record_id ON TABLE evolution_decision FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS evolution_decision_experiment ON TABLE evolution_decision FIELDS experiment_id, created_at;
    DEFINE INDEX IF NOT EXISTS evolution_decision_owner_experiment ON TABLE evolution_decision FIELDS owner_id, experiment_id, created_at;
"#];

/// Every statement, in the order they must be applied.
/// Persisted feedback, decision-cache, and legacy belief records.
pub const LEARNING_SCHEMA: &[&str] = &[r#"
    DEFINE TABLE IF NOT EXISTS learning_feedback SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE learning_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS id ON TABLE learning_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE learning_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS tool ON TABLE learning_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS success ON TABLE learning_feedback TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS error_kind ON TABLE learning_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS message ON TABLE learning_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE learning_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE learning_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS digest ON TABLE learning_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE learning_feedback TYPE string;
    DEFINE INDEX IF NOT EXISTS learning_feedback_id ON TABLE learning_feedback FIELDS id UNIQUE;
    DEFINE INDEX IF NOT EXISTS learning_feedback_kind_created ON TABLE learning_feedback FIELDS kind, created_at;

    DEFINE TABLE IF NOT EXISTS learning_decision SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE learning_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS digest ON TABLE learning_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS tool ON TABLE learning_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS canonical ON TABLE learning_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS output ON TABLE learning_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS is_error ON TABLE learning_decision TYPE bool;
    DEFINE FIELD IF NOT EXISTS saved_tokens ON TABLE learning_decision TYPE int;
    DEFINE FIELD IF NOT EXISTS recorded_at ON TABLE learning_decision TYPE string;
    DEFINE INDEX IF NOT EXISTS learning_decision_digest ON TABLE learning_decision FIELDS digest UNIQUE;
    DEFINE INDEX IF NOT EXISTS learning_decision_recorded ON TABLE learning_decision FIELDS recorded_at;

    DEFINE TABLE IF NOT EXISTS learning_belief SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE learning_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS key ON TABLE learning_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE learning_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE learning_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS origin ON TABLE learning_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS recorded_at ON TABLE learning_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS last_verified ON TABLE learning_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS hits ON TABLE learning_belief TYPE int;
    DEFINE FIELD IF NOT EXISTS last_used ON TABLE learning_belief TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notes ON TABLE learning_belief TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS learning_belief_key ON TABLE learning_belief FIELDS key UNIQUE;
    DEFINE INDEX IF NOT EXISTS learning_belief_confidence_key ON TABLE learning_belief FIELDS confidence, key;
"#];

/// Nested group hierarchy edges and bounded message-relay provenance.
pub const GROUP_GRAPH_SCHEMA: &[&str] = &[r#"
    DEFINE TABLE IF NOT EXISTS phoenix_group SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_group TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE phoenix_group TYPE string;
    DEFINE FIELD IF NOT EXISTS parent_id ON TABLE phoenix_group TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_group TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS description ON TABLE phoenix_group TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_group TYPE string;
    DEFINE FIELD IF NOT EXISTS policy ON TABLE phoenix_group TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_group TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_group TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE phoenix_group TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS archived_at ON TABLE phoenix_group TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_group_record_id ON TABLE phoenix_group FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_group_name ON TABLE phoenix_group FIELDS name UNIQUE;

    DEFINE TABLE IF NOT EXISTS phoenix_group_parent SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS group_id ON TABLE phoenix_group_parent TYPE string;
    DEFINE FIELD IF NOT EXISTS parent_id ON TABLE phoenix_group_parent TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE phoenix_group_parent TYPE string;
    DEFINE FIELD IF NOT EXISTS authority_scope ON TABLE phoenix_group_parent TYPE option<string> VALUE IF kind = 'authority' { group_id } ELSE { NONE };
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_group_parent TYPE string;
    DEFINE INDEX IF NOT EXISTS phoenix_group_parent_unique ON TABLE phoenix_group_parent FIELDS group_id, parent_id, kind UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_group_parent_authority ON TABLE phoenix_group_parent FIELDS authority_scope UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_group_parent_list ON TABLE phoenix_group_parent FIELDS group_id, kind, created_at;

    DEFINE TABLE IF NOT EXISTS phoenix_group_relay SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_group_relay TYPE string;
    DEFINE FIELD IF NOT EXISTS message_id ON TABLE phoenix_group_relay TYPE string;
    DEFINE FIELD IF NOT EXISTS from_group_id ON TABLE phoenix_group_relay TYPE string;
    DEFINE FIELD IF NOT EXISTS to_group_id ON TABLE phoenix_group_relay TYPE string;
    DEFINE FIELD IF NOT EXISTS forwarded_from ON TABLE phoenix_group_relay TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS hops ON TABLE phoenix_group_relay TYPE int;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_group_relay TYPE string;
    DEFINE INDEX IF NOT EXISTS phoenix_group_relay_record_id ON TABLE phoenix_group_relay FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_group_relay_hop ON TABLE phoenix_group_relay FIELDS message_id, hops UNIQUE;

    DEFINE TABLE IF NOT EXISTS phoenix_group_document SCHEMALESS CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_group_document TYPE string;
    DEFINE FIELD IF NOT EXISTS domain ON TABLE phoenix_group_document TYPE string;
    DEFINE FIELD IF NOT EXISTS group_id ON TABLE phoenix_group_document TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS key1 ON TABLE phoenix_group_document TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS key2 ON TABLE phoenix_group_document TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS key3 ON TABLE phoenix_group_document TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE phoenix_group_document TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS order_num ON TABLE phoenix_group_document TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_group_document TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_group_document TYPE string;
    DEFINE INDEX IF NOT EXISTS phoenix_group_document_record ON TABLE phoenix_group_document FIELDS domain, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_group_document_group ON TABLE phoenix_group_document FIELDS domain, group_id, created_at;
    DEFINE INDEX IF NOT EXISTS phoenix_group_document_key1 ON TABLE phoenix_group_document FIELDS domain, group_id, key1;
    DEFINE INDEX IF NOT EXISTS phoenix_group_document_order ON TABLE phoenix_group_document FIELDS domain, group_id, order_num;
"#];

/// Project domain rows that use the legacy project schema's structured fields.
/// Payload remains the serialized typed row while owner/project ids stay queryable.
pub const PROJECT_DOMAIN_SCHEMA: &[&str] = &[r#"
    DEFINE TABLE IF NOT EXISTS phoenix_project_decision SCHEMALESS CHANGEFEED 30d;
    DEFINE TABLE IF NOT EXISTS phoenix_project_lock SCHEMALESS CHANGEFEED 30d;
    DEFINE TABLE IF NOT EXISTS phoenix_project_lock_request SCHEMALESS CHANGEFEED 30d;
    DEFINE TABLE IF NOT EXISTS phoenix_project_handoff SCHEMALESS CHANGEFEED 30d;
    DEFINE TABLE IF NOT EXISTS phoenix_project_conflict SCHEMALESS CHANGEFEED 30d;
    DEFINE TABLE IF NOT EXISTS phoenix_project_checkpoint SCHEMALESS CHANGEFEED 30d;
    DEFINE TABLE IF NOT EXISTS phoenix_project_claim SCHEMALESS CHANGEFEED 30d;
    DEFINE TABLE IF NOT EXISTS phoenix_project_evidence SCHEMALESS CHANGEFEED 30d;
    DEFINE TABLE IF NOT EXISTS phoenix_project_approval SCHEMALESS CHANGEFEED 30d;
    DEFINE TABLE IF NOT EXISTS phoenix_project_crew SCHEMALESS CHANGEFEED 30d;
    DEFINE TABLE IF NOT EXISTS phoenix_project_presence SCHEMALESS CHANGEFEED 30d;
    DEFINE TABLE IF NOT EXISTS phoenix_project_event SCHEMALESS CHANGEFEED 30d;
    DEFINE TABLE IF NOT EXISTS phoenix_project_goal SCHEMALESS CHANGEFEED 30d;
    DEFINE TABLE IF NOT EXISTS phoenix_project_trajectory SCHEMALESS CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_project_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_project_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project_lock TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project_lock TYPE string;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_project_lock TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_project_lock TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project_lock_request TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project_lock_request TYPE string;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_project_lock_request TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_project_lock_request TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_project_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_project_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_project_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_project_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project_checkpoint TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project_checkpoint TYPE string;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_project_checkpoint TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_project_checkpoint TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project_claim TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project_claim TYPE string;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_project_claim TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_project_claim TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project_evidence TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project_evidence TYPE string;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_project_evidence TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_project_evidence TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project_approval TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project_approval TYPE string;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_project_approval TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_project_approval TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project_crew TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project_crew TYPE string;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_project_crew TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_project_crew TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project_presence TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project_presence TYPE string;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_project_presence TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_project_presence TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project_event TYPE string;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_project_event TYPE string;
    DEFINE FIELD IF NOT EXISTS sequence ON TABLE phoenix_project_event TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_project_event TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project_goal TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project_goal TYPE string;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_project_goal TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_project_goal TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project_trajectory TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project_trajectory TYPE string;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_project_trajectory TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_project_trajectory TYPE string;
    DEFINE INDEX IF NOT EXISTS phoenix_project_decision_scope ON TABLE phoenix_project_decision COLUMNS owner_id, project_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_lock_scope ON TABLE phoenix_project_lock COLUMNS owner_id, project_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_lock_request_scope ON TABLE phoenix_project_lock_request COLUMNS owner_id, project_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_handoff_scope ON TABLE phoenix_project_handoff COLUMNS owner_id, project_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_conflict_scope ON TABLE phoenix_project_conflict COLUMNS owner_id, project_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_checkpoint_scope ON TABLE phoenix_project_checkpoint COLUMNS owner_id, project_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_claim_scope ON TABLE phoenix_project_claim COLUMNS owner_id, project_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_evidence_scope ON TABLE phoenix_project_evidence COLUMNS owner_id, project_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_approval_scope ON TABLE phoenix_project_approval COLUMNS owner_id, project_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_crew_scope ON TABLE phoenix_project_crew COLUMNS owner_id, project_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_presence_scope ON TABLE phoenix_project_presence COLUMNS owner_id, project_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_event_scope ON TABLE phoenix_project_event COLUMNS owner_id, project_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_event_sequence ON TABLE phoenix_project_event COLUMNS owner_id, project_id, sequence UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_goal_scope ON TABLE phoenix_project_goal COLUMNS owner_id, project_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_trajectory_scope ON TABLE phoenix_project_trajectory COLUMNS owner_id, project_id, record_id UNIQUE;
"#];

/// The Phoenix Graph Engine schema.
///
/// Design notes, in the order the statements appear:
///
/// * Every table carries `owner_id` and `workspace`, and every access path
///   indexes them, so one datastore can host several isolated graphs.
/// * `graph_rel` is a native relation `graph_entity -> graph_entity` with
///   bi-temporal fields: `valid_at`/`invalid_at` describe when the fact was
///   true in the world, `expired_at`/`created_at` describe when Phoenix
///   learned and invalidated it. Contradictions expire edges; they never
///   delete them.
/// * `graph_mentions` is the episode-provenance edge from a chunk to the
///   entities extracted from it, so source tracking is a traversal.
/// * The vector tables mirror the record tables and carry the HNSW indexes,
///   so an embedding model can be replaced by rebuilding only those tables.
pub const GRAPH_SCHEMA: &[&str] = &[
    // The documents the graph was built from.
    r#"
    DEFINE TABLE IF NOT EXISTS graph_document SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS document_id ON TABLE graph_document TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_document TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_document TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS title ON TABLE graph_document TYPE string;
    DEFINE FIELD IF NOT EXISTS source_kind ON TABLE graph_document TYPE string DEFAULT 'text';
    DEFINE FIELD IF NOT EXISTS source_ref ON TABLE graph_document TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS content_hash ON TABLE graph_document TYPE string;
    DEFINE FIELD IF NOT EXISTS chunk_count ON TABLE graph_document TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS entity_count ON TABLE graph_document TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS relation_count ON TABLE graph_document TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS status ON TABLE graph_document TYPE string DEFAULT 'indexed';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE graph_document TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE graph_document TYPE datetime;
    DEFINE INDEX IF NOT EXISTS graph_document_scope ON TABLE graph_document FIELDS owner_id, workspace, document_id UNIQUE;
    "#,
    // The text units.
    r#"
    DEFINE TABLE IF NOT EXISTS graph_chunk SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS chunk_id ON TABLE graph_chunk TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_chunk TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_chunk TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS document_id ON TABLE graph_chunk TYPE string;
    DEFINE FIELD IF NOT EXISTS ordinal ON TABLE graph_chunk TYPE int;
    DEFINE FIELD IF NOT EXISTS text ON TABLE graph_chunk TYPE string;
    DEFINE FIELD IF NOT EXISTS token_estimate ON TABLE graph_chunk TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS content_hash ON TABLE graph_chunk TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE graph_chunk TYPE datetime;
    DEFINE INDEX IF NOT EXISTS graph_chunk_scope ON TABLE graph_chunk FIELDS owner_id, workspace, chunk_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS graph_chunk_document ON TABLE graph_chunk FIELDS document_id, ordinal;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS graph_chunk_fts
        ON TABLE graph_chunk
        FIELDS text
        FULLTEXT ANALYZER phoenix_prose
        BM25;
    "#,
    // The derived chunk vectors.
    r#"
    DEFINE TABLE IF NOT EXISTS graph_chunk_vec SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS chunk_id ON TABLE graph_chunk_vec TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_chunk_vec TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_chunk_vec TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE graph_chunk_vec TYPE array<float>;
    DEFINE FIELD IF NOT EXISTS embedding_model ON TABLE graph_chunk_vec TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE graph_chunk_vec TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS graph_chunk_vec_hnsw
        ON TABLE graph_chunk_vec
        FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    "#,
    // The entities.
    r#"
    DEFINE TABLE IF NOT EXISTS graph_entity SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS entity_id ON TABLE graph_entity TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_entity TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_entity TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS name ON TABLE graph_entity TYPE string;
    DEFINE FIELD IF NOT EXISTS normalized_name ON TABLE graph_entity TYPE string;
    DEFINE FIELD IF NOT EXISTS entity_type ON TABLE graph_entity TYPE string DEFAULT 'unknown';
    DEFINE FIELD IF NOT EXISTS description ON TABLE graph_entity TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS source_chunk_ids ON TABLE graph_entity TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS source_count ON TABLE graph_entity TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS degree ON TABLE graph_entity TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS pagerank ON TABLE graph_entity TYPE float DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS community_id ON TABLE graph_entity TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS valid_from ON TABLE graph_entity TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS valid_to ON TABLE graph_entity TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE graph_entity TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE graph_entity TYPE datetime;
    DEFINE FIELD IF NOT EXISTS search_text ON TABLE graph_entity TYPE string
        VALUE string::concat(name, ' ', entity_type, ' ', description);
    DEFINE INDEX IF NOT EXISTS graph_entity_scope ON TABLE graph_entity FIELDS owner_id, workspace, entity_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS graph_entity_name ON TABLE graph_entity FIELDS owner_id, workspace, normalized_name UNIQUE;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS graph_entity_fts
        ON TABLE graph_entity
        FIELDS search_text
        FULLTEXT ANALYZER phoenix_prose
        BM25;
    "#,
    // The derived entity vectors.
    r#"
    DEFINE TABLE IF NOT EXISTS graph_entity_vec SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS entity_id ON TABLE graph_entity_vec TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_entity_vec TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_entity_vec TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE graph_entity_vec TYPE array<float>;
    DEFINE FIELD IF NOT EXISTS embedding_model ON TABLE graph_entity_vec TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE graph_entity_vec TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS graph_entity_vec_hnsw
        ON TABLE graph_entity_vec
        FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    "#,
    // The relations. `graph_rel` is a native relation with typed endpoints and
    // bi-temporal validity; contradiction resolution expires, never deletes.
    r#"
    DEFINE TABLE IF NOT EXISTS graph_rel TYPE RELATION IN graph_entity OUT graph_entity;
    DEFINE FIELD IF NOT EXISTS relation_id ON TABLE graph_rel TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_rel TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_rel TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS predicate ON TABLE graph_rel TYPE string DEFAULT 'related';
    DEFINE FIELD IF NOT EXISTS fact ON TABLE graph_rel TYPE string;
    DEFINE FIELD IF NOT EXISTS weight ON TABLE graph_rel TYPE float DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE graph_rel TYPE float DEFAULT 0.5;
    DEFINE FIELD IF NOT EXISTS polarity ON TABLE graph_rel TYPE string DEFAULT 'positive';
    DEFINE FIELD IF NOT EXISTS source_chunk_ids ON TABLE graph_rel TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS source_count ON TABLE graph_rel TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS valid_at ON TABLE graph_rel TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS invalid_at ON TABLE graph_rel TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS expired_at ON TABLE graph_rel TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE graph_rel TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE graph_rel TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS graph_rel_scope ON TABLE graph_rel FIELDS owner_id, workspace, relation_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS graph_rel_out ON TABLE graph_rel FIELDS out;
    DEFINE INDEX IF NOT EXISTS graph_rel_in ON TABLE graph_rel FIELDS in;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS graph_rel_fts
        ON TABLE graph_rel
        FIELDS fact
        FULLTEXT ANALYZER phoenix_prose
        BM25;
    "#,
    // The derived relation vectors.
    r#"
    DEFINE TABLE IF NOT EXISTS graph_rel_vec SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS relation_id ON TABLE graph_rel_vec TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_rel_vec TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_rel_vec TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE graph_rel_vec TYPE array<float>;
    DEFINE FIELD IF NOT EXISTS embedding_model ON TABLE graph_rel_vec TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE graph_rel_vec TYPE datetime;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS graph_rel_vec_hnsw
        ON TABLE graph_rel_vec
        FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    "#,
    // The claims (GraphRAG covariates).
    r#"
    DEFINE TABLE IF NOT EXISTS graph_claim SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS claim_id ON TABLE graph_claim TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_claim TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_claim TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS subject_id ON TABLE graph_claim TYPE string;
    DEFINE FIELD IF NOT EXISTS predicate ON TABLE graph_claim TYPE string;
    DEFINE FIELD IF NOT EXISTS object_id ON TABLE graph_claim TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS claim_text ON TABLE graph_claim TYPE string;
    DEFINE FIELD IF NOT EXISTS claim_type ON TABLE graph_claim TYPE string DEFAULT 'fact';
    DEFINE FIELD IF NOT EXISTS status ON TABLE graph_claim TYPE string DEFAULT 'open';
    DEFINE FIELD IF NOT EXISTS source_chunk_id ON TABLE graph_claim TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE graph_claim TYPE datetime;
    DEFINE INDEX IF NOT EXISTS graph_claim_scope ON TABLE graph_claim FIELDS owner_id, workspace, claim_id UNIQUE;
    "#,
    // Episode provenance: chunk -> entity mentions.
    r#"
    DEFINE TABLE IF NOT EXISTS graph_mentions TYPE RELATION IN graph_chunk OUT graph_entity;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_mentions TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_mentions TYPE string DEFAULT 'default';
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS graph_mentions_out ON TABLE graph_mentions FIELDS out;
    "#,
    // The communities.
    r#"
    DEFINE TABLE IF NOT EXISTS graph_community SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS community_id ON TABLE graph_community TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_community TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_community TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS level ON TABLE graph_community TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS parent_id ON TABLE graph_community TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS title ON TABLE graph_community TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE graph_community TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS report ON TABLE graph_community TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS rank ON TABLE graph_community TYPE float DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS node_count ON TABLE graph_community TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS edge_count ON TABLE graph_community TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS member_ids ON TABLE graph_community TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE graph_community TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE graph_community TYPE datetime;
    DEFINE FIELD IF NOT EXISTS search_text ON TABLE graph_community TYPE string
        VALUE string::concat(title, ' ', summary);
    DEFINE INDEX IF NOT EXISTS graph_community_scope ON TABLE graph_community FIELDS owner_id, workspace, community_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS graph_community_level ON TABLE graph_community FIELDS owner_id, workspace, level;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS graph_community_fts
        ON TABLE graph_community
        FIELDS search_text
        FULLTEXT ANALYZER phoenix_prose
        BM25;
    "#,
    // Community membership.
    r#"
    DEFINE TABLE IF NOT EXISTS graph_member TYPE RELATION IN graph_community OUT graph_entity;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_member TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_member TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS level ON TABLE graph_member TYPE int DEFAULT 0;
    "#,
    // The retrieval audit trail.
    r#"
    DEFINE TABLE IF NOT EXISTS graph_query_trace SCHEMAFULL
        CHANGEFEED 3d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS trace_id ON TABLE graph_query_trace TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_query_trace TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_query_trace TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS mode ON TABLE graph_query_trace TYPE string;
    DEFINE FIELD IF NOT EXISTS query ON TABLE graph_query_trace TYPE string;
    DEFINE FIELD IF NOT EXISTS duration_ms ON TABLE graph_query_trace TYPE int;
    DEFINE FIELD IF NOT EXISTS candidates ON TABLE graph_query_trace TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE graph_query_trace TYPE datetime;
    "#,
];

/// The agent-memory substrate's own DDL (`docs/AGENTIC_MEMORY_SURREALDB_PLAN.md`
/// §2-§3, milestone M1), kept as one unit so
/// `crate::memory_substrate::MemorySubstrate::apply_schema` can apply exactly
/// this subset — and so the block reads as the plan's schema sketch, adapted to
/// the EXISTING `memory_item` table rather than a parallel `memory_record` one.
///
/// Everything here is `IF NOT EXISTS` idempotent and additive over the
/// substrate block inside `SCHEMA` (pillar/category/trust/tri-temporal
/// fields, the `recalled` trace relation, `uncertain_about`):
///
/// * `trigger_when` — the prospective trigger object (`{ at: <datetime>, ... }`
///   for time cues, free-form otherwise). `FLEXIBLE` because the shape is the
///   caller's.
/// * `steps` — the procedural step list. `FLEXIBLE` for the same reason.
/// * `level` / `covers` — hierarchical summary nodes (`level` in the tree,
///   `covers` the time range the node summarizes).
/// * `embedding` — the substrate's OWN vector column. The house rule keeps the
///   derived `memory_vector` table (and its index) in place so the pre-substrate
///   reads keep working (plan M1's exit gate); the substrate additionally
///   carries the embedding on the record so plan §3's one-query recall reads
///   `vector::similarity::cosine(embedding, $qvec)` in the same statement as
///   the BM25 half. The index matches the existing `memory_vector` HNSW —
///   `DIMENSION 384` because that is what Phoenix's local embedder produces
///   ([`EMBEDDING_DIMENSION`]; the plan sketch's `768` is the product's default,
///   not Phoenix's).
/// * `linked_to` / `corroborated_by` — the two plan §2.2/§2.3 relations the
///   recall and the collective pillar walk.
/// * `payload` on `memory_blackboard` — the structured half of a blackboard
///   post. The substrate's `blackboard_post` writes the section into the
///   existing `topic` column and the payload JSON into `content`, so the table
///   stays ONE blackboard.
///
/// # PERMISSIONS (plan §2.1) — written but disabled, documented
///
/// The plan's tenant fence is:
///
/// ```surql
/// DEFINE TABLE OVERWRITE memory_item
///     PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
/// ```
///
/// `$auth` binds only under a record/`SIGNIN` session against a **SurrealDB
/// server**. Phoenix's default datastore is the EMBEDDED SurrealKV engine,
/// which has no authenticated user context (Phoenix fences owner partitions in
/// Rust, via the `owner_id = $owner` predicate every query in
/// `crate::memory_substrate` and `crate::repositories::memory` carries). That
/// is exactly plan §7's open item — *"verify `PERMISSIONS` + `$auth` binding
/// works on SurrealKV embedded (not just server mode) in M1"* — so the clause
/// stays a comment until that audit lands. Enabling it on the embedded engine
/// as-is would make every record invisible to every query, which is worse than
/// an explicit, documented `PERMISSIONS NONE`.
pub const SUBSTRATE_SCHEMA: &[&str] = &[
    // The remaining substrate columns on the canonical record.
    r#"
    DEFINE FIELD IF NOT EXISTS trigger_when ON TABLE memory_item TYPE option<object> FLEXIBLE;
    DEFINE FIELD IF NOT EXISTS steps ON TABLE memory_item TYPE option<array>;
    DEFINE FIELD IF NOT EXISTS level ON TABLE memory_item TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS covers ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE memory_item TYPE option<array<float>>;
    // Temporal-KG facts (plan W3.2): the predicate/object pair rides on the
    // canonical record, so a bi-temporal fact needs no parallel table.
    DEFINE FIELD IF NOT EXISTS predicate ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS object ON TABLE memory_item TYPE option<string>;
    // The typed spatial payload (roadmap §4.4): point / region / path with
    // frame, units and uncertainty. FLEXIBLE so callers can extend the shape;
    // validation lives in Rust (`crate::memory_substrate`).
    DEFINE FIELD IF NOT EXISTS spatial ON TABLE memory_item TYPE option<object> FLEXIBLE;
    DEFINE INDEX IF NOT EXISTS memory_item_fact
        ON TABLE memory_item FIELDS owner_id, about, predicate, state;
    DEFINE INDEX IF NOT EXISTS memory_item_intentions
        ON TABLE memory_item FIELDS owner_id, category, state;
    "#,
    // The substrate's own HNSW index — same style and dimension as the existing
    // `memory_vector` index (384, cosine), because both serve the same embedder.
    r#"
    DEFINE INDEX IF NOT EXISTS memory_item_hnsw
        ON TABLE memory_item
        FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    "#,
    // Associations (plan §2.2): `elaborates`/`contradicts`/`supports`/
    // `derives_from` edges, graph-native like `memory_rel`.
    r#"
    DEFINE TABLE IF NOT EXISTS linked_to TYPE RELATION IN memory_item OUT memory_item;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE linked_to TYPE string DEFAULT 'elaborates'
        ASSERT $value IN ['elaborates','contradicts','supports','derives_from'];
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE linked_to TYPE number DEFAULT 0.7
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS at ON TABLE linked_to TYPE datetime;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE linked_to TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE linked_to TYPE string DEFAULT 'global';
    DEFINE INDEX IF NOT EXISTS linked_to_out ON TABLE linked_to FIELDS out, kind;
    DEFINE INDEX IF NOT EXISTS linked_to_in ON TABLE linked_to FIELDS in, kind;
    "#,
    // Corroboration provenance (plan §2.3): the corroborating agent rides the
    // edge, so the distinct-agent count is one indexed projection.
    r#"
    DEFINE TABLE IF NOT EXISTS corroborated_by TYPE RELATION IN memory_item OUT memory_item;
    DEFINE FIELD IF NOT EXISTS by_agent ON TABLE corroborated_by TYPE string;
    DEFINE FIELD IF NOT EXISTS at ON TABLE corroborated_by TYPE datetime;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE corroborated_by TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE corroborated_by TYPE string DEFAULT 'global';
    DEFINE INDEX IF NOT EXISTS corroborated_by_target ON TABLE corroborated_by FIELDS out, by_agent;
    DEFINE INDEX IF NOT EXISTS corroborated_by_source ON TABLE corroborated_by FIELDS in;
    "#,
    // The blackboard's structured payload (the substrate posts land on the
    // EXISTING `memory_blackboard` table: section -> `topic`, payload ->
    // `payload`, writer -> `written_by`). A `LIVE SELECT` on this table is the
    // realtime layer's feed (plan §2.4's changefeed-driven jobs read the same
    // stream); it is opened by the runtime layer, not by the schema.
    r#"
    DEFINE FIELD IF NOT EXISTS payload ON TABLE memory_blackboard TYPE option<object> FLEXIBLE;
    DEFINE INDEX IF NOT EXISTS memory_blackboard_section
        ON TABLE memory_blackboard FIELDS owner_id, swarm_id, topic, key, state;
    DEFINE INDEX IF NOT EXISTS memory_blackboard_section_state
        ON TABLE memory_blackboard FIELDS owner_id, swarm_id, topic, state, updated_at;
    "#,
];

pub const SURREALDB4_AGENTIC_SCHEMA: &[&str] = &[
    // Incremental CHANGEFEED cursor tracking so background cognition, decay,
    // and Company/Project DISKANN indexers resume from their last versionstamp.
    r#"
    DEFINE TABLE IF NOT EXISTS changefeed_cursor SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS consumer_id ON TABLE changefeed_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS table_name ON TABLE changefeed_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS last_versionstamp ON TABLE changefeed_cursor TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE changefeed_cursor TYPE datetime;
    DEFINE INDEX IF NOT EXISTS changefeed_cursor_unique
        ON TABLE changefeed_cursor FIELDS consumer_id, table_name UNIQUE;
    "#,
    // Company OS & Project DISKANN + FULLTEXT BM25 hybrid retrieval columns/indexes.
    // Using DISKANN keeps large local Company/Project corpora on disk with a
    // bounded RAM cache, avoiding OOM on consumer hardware.
    r#"
    DEFINE FIELD IF NOT EXISTS search_text ON TABLE phoenix_company_document TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE phoenix_company_document TYPE option<array<float>>;
    DEFINE INDEX IF NOT EXISTS phoenix_company_doc_fts
        ON TABLE phoenix_company_document
        FIELDS search_text
        FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS phoenix_company_doc_diskann
        ON TABLE phoenix_company_document
        FIELDS embedding
        DISKANN DIMENSION 384 DIST COSINE TYPE F32;
    "#,
    r#"
    DEFINE FIELD IF NOT EXISTS search_text ON TABLE project_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE project_decision TYPE option<array<float>>;
    DEFINE INDEX IF NOT EXISTS project_decision_fts
        ON TABLE project_decision
        FIELDS search_text
        FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS project_decision_diskann
        ON TABLE project_decision
        FIELDS embedding
        DISKANN DIMENSION 384 DIST COSINE TYPE F32;
    "#,
    // Cold archival memory table using DISKANN + F16 quantization for
    // larger-than-memory local agent history.
    r#"
    DEFINE TABLE IF NOT EXISTS memory_item_archive SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_item_archive TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_item_archive TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_item_archive TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_item_archive TYPE string;
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE memory_item_archive TYPE option<array<float>>;
    DEFINE FIELD IF NOT EXISTS archived_at ON TABLE memory_item_archive TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_item_archive_record
        ON TABLE memory_item_archive FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_item_archive_fts
        ON TABLE memory_item_archive
        FIELDS content
        FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS memory_item_archive_diskann
        ON TABLE memory_item_archive
        FIELDS embedding
        DISKANN DIMENSION 384 DIST COSINE TYPE F16;
    "#,
    // Native GraphRAG provenance edges connecting Project Decisions, Handoffs,
    // and Company OS documents directly to canonical MemorySubstrate records.
    r#"
    DEFINE TABLE IF NOT EXISTS decision_grounded_in TYPE RELATION IN project_decision OUT memory_item;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE decision_grounded_in TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS role ON TABLE decision_grounded_in TYPE string DEFAULT 'evidence';
    DEFINE FIELD IF NOT EXISTS at ON TABLE decision_grounded_in TYPE datetime;
    DEFINE INDEX IF NOT EXISTS decision_grounded_in_in ON TABLE decision_grounded_in FIELDS in;
    DEFINE INDEX IF NOT EXISTS decision_grounded_in_out ON TABLE decision_grounded_in FIELDS out;

    DEFINE TABLE IF NOT EXISTS handoff_grounded_in TYPE RELATION IN project_handoff OUT memory_item;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE handoff_grounded_in TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS role ON TABLE handoff_grounded_in TYPE string DEFAULT 'context';
    DEFINE FIELD IF NOT EXISTS at ON TABLE handoff_grounded_in TYPE datetime;
    DEFINE INDEX IF NOT EXISTS handoff_grounded_in_in ON TABLE handoff_grounded_in FIELDS in;
    DEFINE INDEX IF NOT EXISTS handoff_grounded_in_out ON TABLE handoff_grounded_in FIELDS out;

    DEFINE TABLE IF NOT EXISTS company_doc_memory TYPE RELATION IN phoenix_company_document OUT memory_item;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE company_doc_memory TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS role ON TABLE company_doc_memory TYPE string DEFAULT 'source';
    DEFINE FIELD IF NOT EXISTS at ON TABLE company_doc_memory TYPE datetime;
    DEFINE INDEX IF NOT EXISTS company_doc_memory_in ON TABLE company_doc_memory FIELDS in;
    DEFINE INDEX IF NOT EXISTS company_doc_memory_out ON TABLE company_doc_memory FIELDS out;
    "#,
    // In-DB multi-signal hybrid memory scoring function (vector + BM25 + graph + trust).
    r#"
    DEFINE FUNCTION IF NOT EXISTS fn::memory::hybrid_score(
        $vec_sim: number,
        $bm25: number,
        $graph_deg: number,
        $confidence: number,
        $trust: number
    ) {
        LET $v = math::max([0.0, math::min([1.0, $vec_sim])]);
        LET $t = math::max([0.0, math::min([1.0, $bm25 / (1.0 + $bm25)])]);
        LET $g = math::min([1.0, $graph_deg / 3.0]);
        LET $base = (0.6 * $v) + (0.3 * $t) + (0.1 * $g);
        LET $prior = 0.5 + (0.25 * $confidence) + (0.25 * $trust);
        RETURN math::min([1.0, $base * $prior]);
    };
    "#,
    // SurrealDB 4.0 COMPUTED fields: evaluated dynamically on every read with
    // zero background sync jobs.
    r#"
    DEFINE FIELD IF NOT EXISTS is_currently_valid ON TABLE memory_item
        COMPUTED (state = 'active' AND (valid_until = NONE OR valid_until > time::now()));
    DEFINE FIELD IF NOT EXISTS live_recency ON TABLE memory_item
        COMPUTED fn::memory::recency(updated_at, 14);
    DEFINE FIELD IF NOT EXISTS evidence_count ON TABLE project_decision
        COMPUTED array::len(->decision_grounded_in);
    "#,
    // SurrealDB 4.0 native transactional File Bucket & File Pointer support.
    r#"
    DEFINE BUCKET IF NOT EXISTS phoenix_local_files BACKEND "memory";
    DEFINE FIELD IF NOT EXISTS file_ref ON TABLE thread_artifact TYPE option<file<phoenix_local_files>>;
    "#,
    // Phase A/B Graph Engineering bridges over existing `graph_community` & `graph_entity`:
    // 1. Add F16 DISKANN vector index on Leiden `graph_community` for Global Search.
    // 2. Add `graph_entity_uncertain` for ambiguous Entity Resolution matches (0.75..0.90).
    r#"
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE graph_community TYPE option<array<float>>;
    DEFINE INDEX IF NOT EXISTS graph_community_diskann
        ON TABLE graph_community
        FIELDS embedding
        DISKANN DIMENSION 384 DIST COSINE TYPE F16;

    DEFINE TABLE IF NOT EXISTS graph_entity_uncertain TYPE RELATION IN graph_entity OUT graph_entity;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_entity_uncertain TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS similarity ON TABLE graph_entity_uncertain TYPE float DEFAULT 0.8;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE graph_entity_uncertain TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS at ON TABLE graph_entity_uncertain TYPE datetime;
    DEFINE INDEX IF NOT EXISTS graph_entity_uncertain_in ON TABLE graph_entity_uncertain FIELDS in;
    "#,
];

pub fn all_statements() -> Vec<&'static str> {
    let mut out = Vec::new();
    out.extend_from_slice(SCHEMA);
    // COGNITION_SCHEMA defines memory_blackboard, which SUBSTRATE_SCHEMA
    // extends (payload field + section index), so it must run first.
    out.extend_from_slice(COGNITION_SCHEMA);
    out.extend_from_slice(SUBSTRATE_SCHEMA);
    out.extend_from_slice(CORE_SCHEMA);
    out.extend_from_slice(MOD_SCHEMA);
    out.extend_from_slice(COMPANY_OS_SCHEMA);
    out.extend_from_slice(SKILL_SCHEMA);
    out.extend_from_slice(EVOLUTION_SCHEMA);
    out.extend_from_slice(CAPABILITY_SCHEMA);
    out.extend_from_slice(WORKFLOW_SCHEMA);
    out.extend_from_slice(ASSISTANT_SCHEMA);
    out.extend_from_slice(LEARNING_SCHEMA);
    out.extend_from_slice(GROUP_GRAPH_SCHEMA);
    out.extend_from_slice(GRAPH_SCHEMA);
    out.extend_from_slice(PROJECT_DOMAIN_SCHEMA);
    out.extend_from_slice(ARTIFACT_SCHEMA);
    out.extend_from_slice(EVENT_SCHEMA);
    out.extend_from_slice(PROACTIVE_SCHEMA);
    out.extend_from_slice(crate::execution_schema::EXECUTION_SCHEMA);
    out.extend_from_slice(SURREALDB4_AGENTIC_SCHEMA);
    out.extend_from_slice(UNIFICATION_SCHEMA);
    out
}

/// Database-enforced `PERMISSIONS` and `DEFINE ACCESS` DDL for local
/// multi-process server mode (`ws://127.0.0.1:...`), where `$auth.owner` is
/// bound by a `SIGNIN` session. Not applied on embedded `SurrealKV`/`kv-mem`
/// datastores (which have no `$auth` session).
pub const SERVER_PERMISSIONS_SCHEMA: &[&str] = &[
    r#"
    DEFINE TABLE OVERWRITE memory_item SCHEMAFULL CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_company_document SCHEMAFULL CHANGEFEED 90d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE project SCHEMAFULL
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE project_decision SCHEMAFULL
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE project_handoff SCHEMAFULL
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    "#,
];

/// The tables that carry an owner label, with the columns that make a row
/// unique inside one owner.
///
/// The list is read from the schema statements themselves rather than kept
/// beside them, so a table that declares an `owner_id` field is owner-scoped by
/// construction and the repairs that work on owner labels cover exactly those
/// tables. A field that merely ends in `owner_id` (`conversation_owner_id`) is a
/// different thing and is not one of them.
///
/// The columns are the unique index's, when the table has one that includes the
/// owner. Such a table cannot hold two rows with the same logical key under two
/// owner labels: the second row is a duplicate, and the repair has to merge the
/// pair instead of moving the second one.
pub fn owner_scoped_tables() -> Vec<String> {
    let mut tables: Vec<String> = Vec::new();
    for (table, _) in owner_scoped_keys() {
        if !tables.iter().any(|existing| existing == &table) {
            tables.push(table);
        }
    }
    tables
}

/// The owner-scoped tables with their unique key columns.
///
/// Only the tables whose unique index includes the owner carry a key: the others
/// are free to hold the same logical row under two labels.
pub fn owner_scoped_keys() -> Vec<(String, Vec<String>)> {
    let unique = owner_unique_index_columns();
    let mut keys: Vec<(String, Vec<String>)> = Vec::new();
    for table in owner_scoped_fields() {
        let columns = unique.get(&table).cloned().unwrap_or_default();
        if !keys.iter().any(|(existing, _)| existing == &table) {
            keys.push((table, columns));
        }
    }
    keys
}

/// The tables that carry an owner label.
///
/// The list is read from the schema statements themselves rather than kept
/// beside them, so a table that declares an `owner_id` field is owner-scoped by
/// construction and the repairs that work on owner labels cover exactly those
/// tables. A field that merely ends in `owner_id` (`conversation_owner_id`) is a
/// different thing and is not one of them.
fn owner_scoped_fields() -> Vec<String> {
    let mut tables: Vec<String> = Vec::new();
    for statement in all_statements() {
        for clause in statement.split(';') {
            let clause = clause.trim();
            let Some(rest) = clause.strip_prefix("DEFINE FIELD") else {
                continue;
            };
            let rest = rest.trim_start();
            let rest = rest
                .strip_prefix("IF NOT EXISTS")
                .or_else(|| rest.strip_prefix("OVERWRITE"))
                .unwrap_or(rest)
                .trim_start();
            if rest.split_whitespace().next() != Some("owner_id") {
                continue;
            }
            let Some((_, after)) = rest.split_once(" ON TABLE ") else {
                continue;
            };
            let table = after.trim_start().split_whitespace().next().unwrap_or_default();
            if !table.is_empty() && !tables.iter().any(|existing| existing == table) {
                tables.push(table.to_string());
            }
        }
    }
    tables
}

/// The unique index columns of every table whose unique index names the owner.
///
/// A table whose unique index names the owner cannot hold the same logical key
/// twice under two owner labels, and the repair needs to know the key to merge
/// the pair. The index is read from the schema's own statements, so a table that
/// gains one is covered without a second list to keep in step.
fn owner_unique_index_columns() -> std::collections::BTreeMap<String, Vec<String>> {
    let mut columns = std::collections::BTreeMap::new();
    for statement in all_statements() {
        for clause in statement.split(';') {
            let clause = clause.trim();
            let Some(rest) = clause.strip_prefix("DEFINE INDEX") else {
                continue;
            };
            let rest = rest.trim_start();
            let rest = rest
                .strip_prefix("IF NOT EXISTS")
                .or_else(|| rest.strip_prefix("OVERWRITE"))
                .unwrap_or(rest)
                .trim_start();
            let Some((_, after)) = rest.split_once(" ON TABLE ") else {
                continue;
            };
            let mut parts = after.split_whitespace();
            let Some(table) = parts.next() else {
                continue;
            };
            if !matches!(parts.next(), Some("FIELDS") | Some("COLUMNS")) {
                continue;
            }
            let listed = parts
                .filter(|part| *part != "UNIQUE")
                .collect::<Vec<_>>()
                .join(" ");
            let listed = listed
                .split(',')
                .map(|column| column.trim().to_string())
                .filter(|column| !column.is_empty())
                .collect::<Vec<_>>();
            if listed.iter().any(|column| column == "owner_id") {
                columns
                    .entry(table.to_string())
                    .or_insert(listed);
            }
        }
    }
    columns
}

/// Durable schema for Phoenix's evidence-backed proactive agenda. These tables
/// are additive and use stable record ids, so applying them on an existing
/// datastore is safe and does not rewrite or remove existing records.
const PROACTIVE_SCHEMA: &[&str] = &[r#"
    DEFINE TABLE IF NOT EXISTS proactive_candidate SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE proactive_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE proactive_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS dedup_key ON TABLE proactive_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS source ON TABLE proactive_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS source_event_id ON TABLE proactive_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS title ON TABLE proactive_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE proactive_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS evidence_json ON TABLE proactive_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE proactive_candidate TYPE number;
    DEFINE FIELD IF NOT EXISTS urgency ON TABLE proactive_candidate TYPE number;
    DEFINE FIELD IF NOT EXISTS impact ON TABLE proactive_candidate TYPE number;
    DEFINE FIELD IF NOT EXISTS risk ON TABLE proactive_candidate TYPE number;
    DEFINE FIELD IF NOT EXISTS priority ON TABLE proactive_candidate TYPE number;
    DEFINE FIELD IF NOT EXISTS rationale ON TABLE proactive_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE proactive_candidate TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE proactive_candidate TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS promoted_goal_id ON TABLE proactive_candidate TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS decision_reason ON TABLE proactive_candidate TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS suppress_until ON TABLE proactive_candidate TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS snoozed_until ON TABLE proactive_candidate TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE proactive_candidate TYPE datetime;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE proactive_candidate TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE proactive_candidate TYPE datetime;
    DEFINE FIELD IF NOT EXISTS last_seen_at ON TABLE proactive_candidate TYPE datetime;
    DEFINE FIELD IF NOT EXISTS score_version ON TABLE proactive_candidate TYPE int;
    DEFINE INDEX IF NOT EXISTS proactive_candidate_owner_status ON TABLE proactive_candidate FIELDS owner_id, status, priority, created_at;
    DEFINE INDEX IF NOT EXISTS proactive_candidate_dedup ON TABLE proactive_candidate FIELDS owner_id, dedup_key UNIQUE;

    DEFINE TABLE IF NOT EXISTS proactive_candidate_event SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE proactive_candidate_event TYPE string;
    DEFINE FIELD IF NOT EXISTS candidate_id ON TABLE proactive_candidate_event TYPE record<proactive_candidate>;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE proactive_candidate_event TYPE string;
    DEFINE FIELD IF NOT EXISTS event_type ON TABLE proactive_candidate_event TYPE string;
    DEFINE FIELD IF NOT EXISTS from_status ON TABLE proactive_candidate_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS to_status ON TABLE proactive_candidate_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS details_json ON TABLE proactive_candidate_event TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE proactive_candidate_event TYPE datetime;
    DEFINE INDEX IF NOT EXISTS proactive_candidate_event_history ON TABLE proactive_candidate_event FIELDS owner_id, candidate_id, created_at;

    DEFINE TABLE IF NOT EXISTS proactive_signal_receipt SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE proactive_signal_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE proactive_signal_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS source ON TABLE proactive_signal_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS source_event_id ON TABLE proactive_signal_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS candidate_id ON TABLE proactive_signal_receipt TYPE option<record<proactive_candidate>>;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE proactive_signal_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE proactive_signal_receipt TYPE datetime;
    DEFINE INDEX IF NOT EXISTS proactive_signal_receipt_idempotency ON TABLE proactive_signal_receipt FIELDS owner_id, source, source_event_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS proactive_signal_inbox SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE proactive_signal_inbox TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE proactive_signal_inbox TYPE string;
    DEFINE FIELD IF NOT EXISTS source ON TABLE proactive_signal_inbox TYPE string;
    DEFINE FIELD IF NOT EXISTS origin ON TABLE proactive_signal_inbox TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS source_event_id ON TABLE proactive_signal_inbox TYPE string;
    DEFINE FIELD IF NOT EXISTS input_json ON TABLE proactive_signal_inbox TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE proactive_signal_inbox TYPE string;
    DEFINE FIELD IF NOT EXISTS attempts ON TABLE proactive_signal_inbox TYPE int;
    DEFINE FIELD IF NOT EXISTS cycle_attempts ON TABLE proactive_signal_inbox TYPE int;
    DEFINE FIELD IF NOT EXISTS retry_cycles ON TABLE proactive_signal_inbox TYPE int;
    DEFINE FIELD IF NOT EXISTS available_at ON TABLE proactive_signal_inbox TYPE datetime;
    DEFINE FIELD IF NOT EXISTS lease_until ON TABLE proactive_signal_inbox TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS lease_token ON TABLE proactive_signal_inbox TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS last_error ON TABLE proactive_signal_inbox TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE proactive_signal_inbox TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE proactive_signal_inbox TYPE datetime;
    DEFINE INDEX IF NOT EXISTS proactive_signal_inbox_dispatch ON TABLE proactive_signal_inbox FIELDS status, available_at;
    DEFINE INDEX IF NOT EXISTS proactive_signal_inbox_dedup ON TABLE proactive_signal_inbox FIELDS owner_id, source, source_event_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS proactive_signal_event SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE proactive_signal_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE proactive_signal_event TYPE string;
    DEFINE FIELD IF NOT EXISTS signal_id ON TABLE proactive_signal_event TYPE record<proactive_signal_inbox>;
    DEFINE FIELD IF NOT EXISTS event_type ON TABLE proactive_signal_event TYPE string;
    DEFINE FIELD IF NOT EXISTS details_json ON TABLE proactive_signal_event TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE proactive_signal_event TYPE datetime;
    DEFINE INDEX IF NOT EXISTS proactive_signal_event_history ON TABLE proactive_signal_event FIELDS owner_id, signal_id, created_at;

    DEFINE TABLE IF NOT EXISTS proactive_source_cursor SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE proactive_source_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS source ON TABLE proactive_source_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS last_event_at ON TABLE proactive_source_cursor TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS last_event_id ON TABLE proactive_source_cursor TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE proactive_source_cursor TYPE datetime;
    DEFINE INDEX IF NOT EXISTS proactive_source_cursor_source ON TABLE proactive_source_cursor FIELDS source UNIQUE;

    DEFINE TABLE IF NOT EXISTS proactive_notification_preference SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE proactive_notification_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE proactive_notification_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE proactive_notification_preference TYPE bool;
    DEFINE FIELD IF NOT EXISTS minimum_priority ON TABLE proactive_notification_preference TYPE number;
    DEFINE FIELD IF NOT EXISTS quiet_start ON TABLE proactive_notification_preference TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS quiet_end ON TABLE proactive_notification_preference TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS timezone ON TABLE proactive_notification_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE proactive_notification_preference TYPE datetime;
    DEFINE INDEX IF NOT EXISTS proactive_notification_preference_owner ON TABLE proactive_notification_preference FIELDS owner_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS proactive_notification_outbox SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE proactive_notification_outbox TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE proactive_notification_outbox TYPE string;
    DEFINE FIELD IF NOT EXISTS candidate_id ON TABLE proactive_notification_outbox TYPE record<proactive_candidate>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE proactive_notification_outbox TYPE string;
    DEFINE FIELD IF NOT EXISTS attempts ON TABLE proactive_notification_outbox TYPE int;
    DEFINE FIELD IF NOT EXISTS cycle_attempts ON TABLE proactive_notification_outbox TYPE int;
    DEFINE FIELD IF NOT EXISTS channel ON TABLE proactive_notification_outbox TYPE string;
    DEFINE FIELD IF NOT EXISTS available_at ON TABLE proactive_notification_outbox TYPE datetime;
    DEFINE FIELD IF NOT EXISTS lease_until ON TABLE proactive_notification_outbox TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS lease_token ON TABLE proactive_notification_outbox TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS delivered_at ON TABLE proactive_notification_outbox TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS last_error ON TABLE proactive_notification_outbox TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE proactive_notification_outbox TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE proactive_notification_outbox TYPE datetime;
    DEFINE INDEX IF NOT EXISTS proactive_notification_outbox_delivery ON TABLE proactive_notification_outbox FIELDS state, available_at;
    DEFINE INDEX IF NOT EXISTS proactive_notification_outbox_candidate ON TABLE proactive_notification_outbox FIELDS owner_id, candidate_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS proactive_plan_approval SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE proactive_plan_approval TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE proactive_plan_approval TYPE string;
    DEFINE FIELD IF NOT EXISTS candidate_id ON TABLE proactive_plan_approval TYPE record<proactive_candidate>;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE proactive_plan_approval TYPE record<goal>;
    DEFINE FIELD IF NOT EXISTS plan_digest ON TABLE proactive_plan_approval TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE proactive_plan_approval TYPE string;
    DEFINE FIELD IF NOT EXISTS approved_at ON TABLE proactive_plan_approval TYPE datetime;
    DEFINE FIELD IF NOT EXISTS activated_at ON TABLE proactive_plan_approval TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS proactive_plan_approval_owner ON TABLE proactive_plan_approval FIELDS owner_id, candidate_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS proactive_goal_event SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE proactive_goal_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE proactive_goal_event TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE proactive_goal_event TYPE record<goal>;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE proactive_goal_event TYPE int;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE proactive_goal_event TYPE string;
    DEFINE FIELD IF NOT EXISTS from_state ON TABLE proactive_goal_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS to_state ON TABLE proactive_goal_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE proactive_goal_event TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE proactive_goal_event TYPE datetime;
    DEFINE INDEX IF NOT EXISTS proactive_goal_event_sequence ON TABLE proactive_goal_event FIELDS owner_id, goal_id, seq UNIQUE;

    DEFINE TABLE IF NOT EXISTS proactive_outcome SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE proactive_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE proactive_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS candidate_id ON TABLE proactive_outcome TYPE record<proactive_candidate>;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE proactive_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS source ON TABLE proactive_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS rating ON TABLE proactive_outcome TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE proactive_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE proactive_outcome TYPE datetime;
    DEFINE INDEX IF NOT EXISTS proactive_outcome_candidate ON TABLE proactive_outcome FIELDS owner_id, candidate_id, created_at;
"#];

const ARTIFACT_SCHEMA: &[&str] = &[r#"
    DEFINE TABLE IF NOT EXISTS artifact_lineage_guard SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE artifact_lineage_guard TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE artifact_lineage_guard TYPE string;
    DEFINE FIELD IF NOT EXISTS path ON TABLE artifact_lineage_guard TYPE string;
    DEFINE FIELD IF NOT EXISTS sequence ON TABLE artifact_lineage_guard TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE artifact_lineage_guard TYPE datetime;
    DEFINE INDEX IF NOT EXISTS artifact_lineage_guard_owner_path ON TABLE artifact_lineage_guard FIELDS owner_id, path UNIQUE;
    DEFINE TABLE IF NOT EXISTS artifact_lineage SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE artifact_lineage TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE artifact_lineage TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE artifact_lineage TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE artifact_lineage TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS path ON TABLE artifact_lineage TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE artifact_lineage TYPE string;
    DEFINE FIELD IF NOT EXISTS digest ON TABLE artifact_lineage TYPE string;
    DEFINE FIELD IF NOT EXISTS previous_digest ON TABLE artifact_lineage TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS sequence ON TABLE artifact_lineage TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS tool ON TABLE artifact_lineage TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS bytes ON TABLE artifact_lineage TYPE int;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE artifact_lineage TYPE datetime;
    DEFINE INDEX IF NOT EXISTS artifact_lineage_owner_path ON TABLE artifact_lineage FIELDS owner_id, path, sequence;
    DEFINE INDEX IF NOT EXISTS artifact_lineage_owner_run ON TABLE artifact_lineage FIELDS owner_id, run_id, created_at;
    DEFINE TABLE IF NOT EXISTS file_write_intent SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE file_write_intent TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE file_write_intent TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE file_write_intent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE file_write_intent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS path ON TABLE file_write_intent TYPE string;
    DEFINE FIELD IF NOT EXISTS scope_prefix ON TABLE file_write_intent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS recursive ON TABLE file_write_intent TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS operation ON TABLE file_write_intent TYPE string;
    DEFINE FIELD IF NOT EXISTS tool ON TABLE file_write_intent TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE file_write_intent TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE file_write_intent TYPE datetime;
    DEFINE FIELD IF NOT EXISTS heartbeat_at ON TABLE file_write_intent TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS finished_at ON TABLE file_write_intent TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS reconciled_by ON TABLE file_write_intent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS resolution_reason ON TABLE file_write_intent TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS file_write_intent_owner_path_state ON TABLE file_write_intent FIELDS owner_id, path, state, created_at;
    DEFINE INDEX IF NOT EXISTS file_write_intent_record ON TABLE file_write_intent FIELDS record_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS file_write_intent_resolution SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE file_write_intent_resolution TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE file_write_intent_resolution TYPE string;
    DEFINE FIELD IF NOT EXISTS intent_id ON TABLE file_write_intent_resolution TYPE string;
    DEFINE FIELD IF NOT EXISTS actor ON TABLE file_write_intent_resolution TYPE string;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE file_write_intent_resolution TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE file_write_intent_resolution TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE file_write_intent_resolution TYPE datetime;
    DEFINE INDEX IF NOT EXISTS file_write_intent_resolution_record ON TABLE file_write_intent_resolution FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS file_write_intent_resolution_owner_time ON TABLE file_write_intent_resolution FIELDS owner_id, created_at;

    // ----------------------------------------------------- plan evolution
    DEFINE TABLE IF NOT EXISTS plan_revision SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS parent_revision_id ON TABLE plan_revision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS revision_no ON TABLE plan_revision TYPE int;
    DEFINE FIELD IF NOT EXISTS status ON TABLE plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS changes ON TABLE plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS dag_valid ON TABLE plan_revision TYPE bool;
    DEFINE FIELD IF NOT EXISTS applied_at ON TABLE plan_revision TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE plan_revision TYPE datetime;
    DEFINE FIELD IF NOT EXISTS note ON TABLE plan_revision TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS plan_revision_record ON TABLE plan_revision FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS plan_revision_goal ON TABLE plan_revision FIELDS owner_id, goal_id, revision_no;

    // ----------------------------------------------------- assessment ledger
    DEFINE TABLE IF NOT EXISTS assessment SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS metric ON TABLE assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS direction ON TABLE assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS baseline ON TABLE assessment TYPE float;
    DEFINE FIELD IF NOT EXISTS target ON TABLE assessment TYPE float;
    DEFINE FIELD IF NOT EXISTS stop_rule ON TABLE assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS iterations ON TABLE assessment TYPE int;
    DEFINE FIELD IF NOT EXISTS converged ON TABLE assessment TYPE bool;
    DEFINE FIELD IF NOT EXISTS last_measured ON TABLE assessment TYPE option<float>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE assessment TYPE datetime;
    DEFINE INDEX IF NOT EXISTS assessment_record ON TABLE assessment FIELDS record_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS assessment_iteration SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS step ON TABLE assessment_iteration TYPE int;
    DEFINE FIELD IF NOT EXISTS baseline ON TABLE assessment_iteration TYPE float;
    DEFINE FIELD IF NOT EXISTS target ON TABLE assessment_iteration TYPE float;
    DEFINE FIELD IF NOT EXISTS evidence ON TABLE assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS action ON TABLE assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS measured ON TABLE assessment_iteration TYPE float;
    DEFINE FIELD IF NOT EXISTS delta ON TABLE assessment_iteration TYPE float;
    DEFINE FIELD IF NOT EXISTS stopped ON TABLE assessment_iteration TYPE bool;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE assessment_iteration TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE assessment_iteration TYPE datetime;
    DEFINE INDEX IF NOT EXISTS assessment_iteration_record ON TABLE assessment_iteration FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assessment_iteration_goal ON TABLE assessment_iteration FIELDS owner_id, goal_id, step;

    // ----------------------------------------------------- scope registry
    DEFINE TABLE IF NOT EXISTS scope_grant SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE scope_grant TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE scope_grant TYPE string;
    DEFINE FIELD IF NOT EXISTS scope_id ON TABLE scope_grant TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE scope_grant TYPE string;
    DEFINE FIELD IF NOT EXISTS target ON TABLE scope_grant TYPE string;
    DEFINE FIELD IF NOT EXISTS access ON TABLE scope_grant TYPE string;
    DEFINE FIELD IF NOT EXISTS note ON TABLE scope_grant TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE scope_grant TYPE datetime;
    DEFINE INDEX IF NOT EXISTS scope_grant_record ON TABLE scope_grant FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS scope_grant_scope ON TABLE scope_grant FIELDS owner_id, scope_id;

    // ----------------------------------------------------- worktrees
    DEFINE TABLE IF NOT EXISTS worktree SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS scope_id ON TABLE worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS base_branch ON TABLE worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS branch ON TABLE worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS path ON TABLE worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS assignee ON TABLE worktree TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE worktree TYPE datetime;
    DEFINE INDEX IF NOT EXISTS worktree_record ON TABLE worktree FIELDS record_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS worktree_change SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE worktree_change TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE worktree_change TYPE string;
    DEFINE FIELD IF NOT EXISTS worktree_id ON TABLE worktree_change TYPE string;
    DEFINE FIELD IF NOT EXISTS path ON TABLE worktree_change TYPE string;
    DEFINE FIELD IF NOT EXISTS change ON TABLE worktree_change TYPE string;
    DEFINE FIELD IF NOT EXISTS conflicted ON TABLE worktree_change TYPE bool;
    DEFINE INDEX IF NOT EXISTS worktree_change_record ON TABLE worktree_change FIELDS record_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS worktree_integration SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE worktree_integration TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE worktree_integration TYPE string;
    DEFINE FIELD IF NOT EXISTS worktree_id ON TABLE worktree_integration TYPE string;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE worktree_integration TYPE string;
    DEFINE FIELD IF NOT EXISTS files_integrated ON TABLE worktree_integration TYPE int;
    DEFINE FIELD IF NOT EXISTS conflicts ON TABLE worktree_integration TYPE int;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE worktree_integration TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE worktree_integration TYPE datetime;
    DEFINE INDEX IF NOT EXISTS worktree_integration_record ON TABLE worktree_integration FIELDS record_id UNIQUE;

    // ----------------------------------------------------- session snapshots
    DEFINE TABLE IF NOT EXISTS session_snapshot SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE session_snapshot TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE session_snapshot TYPE string;
    DEFINE FIELD IF NOT EXISTS session_id ON TABLE session_snapshot TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE session_snapshot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS version ON TABLE session_snapshot TYPE int;
    DEFINE FIELD IF NOT EXISTS state ON TABLE session_snapshot TYPE string;
    DEFINE FIELD IF NOT EXISTS checksum ON TABLE session_snapshot TYPE string;
    DEFINE FIELD IF NOT EXISTS current ON TABLE session_snapshot TYPE bool;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE session_snapshot TYPE datetime;
    DEFINE INDEX IF NOT EXISTS session_snapshot_record ON TABLE session_snapshot FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS session_snapshot_session ON TABLE session_snapshot FIELDS owner_id, session_id, current;

    DEFINE TABLE IF NOT EXISTS snapshot_import SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE snapshot_import TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE snapshot_import TYPE string;
    DEFINE FIELD IF NOT EXISTS adapter ON TABLE snapshot_import TYPE string;
    DEFINE FIELD IF NOT EXISTS external_id ON TABLE snapshot_import TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS normalized_state ON TABLE snapshot_import TYPE string;
    DEFINE FIELD IF NOT EXISTS findings ON TABLE snapshot_import TYPE array;
    DEFINE FIELD IF NOT EXISTS review ON TABLE snapshot_import TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE snapshot_import TYPE datetime;
    DEFINE INDEX IF NOT EXISTS snapshot_import_record ON TABLE snapshot_import FIELDS record_id UNIQUE;

    // ----------------------------------------------------- provider diagnostics
    DEFINE TABLE IF NOT EXISTS provider_diagnostic SCHEMAFULL CHANGEFEED 90d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE provider_diagnostic TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE provider_diagnostic TYPE string;
    DEFINE FIELD IF NOT EXISTS provider ON TABLE provider_diagnostic TYPE string;
    DEFINE FIELD IF NOT EXISTS model ON TABLE provider_diagnostic TYPE string;
    DEFINE FIELD IF NOT EXISTS failure_class ON TABLE provider_diagnostic TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE provider_diagnostic TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS latency_ms ON TABLE provider_diagnostic TYPE int;
    DEFINE FIELD IF NOT EXISTS attempt ON TABLE provider_diagnostic TYPE int;
    DEFINE FIELD IF NOT EXISTS recovered ON TABLE provider_diagnostic TYPE bool;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE provider_diagnostic TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE provider_diagnostic TYPE datetime;
    DEFINE INDEX IF NOT EXISTS provider_diagnostic_record ON TABLE provider_diagnostic FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS provider_diagnostic_provider ON TABLE provider_diagnostic FIELDS owner_id, provider, created_at;

    DEFINE TABLE IF NOT EXISTS provider_route SCHEMAFULL CHANGEFEED 365d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE provider_route TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE provider_route TYPE string;
    DEFINE FIELD IF NOT EXISTS capability ON TABLE provider_route TYPE string;
    DEFINE FIELD IF NOT EXISTS providers ON TABLE provider_route TYPE array;
    DEFINE FIELD IF NOT EXISTS max_attempts ON TABLE provider_route TYPE int;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE provider_route TYPE datetime;
    DEFINE INDEX IF NOT EXISTS provider_route_record ON TABLE provider_route FIELDS record_id UNIQUE;

    // ----------------------------------------------------- run recovery
    DEFINE TABLE IF NOT EXISTS run_recovery SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE run_recovery TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE run_recovery TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE run_recovery TYPE string;
    DEFINE FIELD IF NOT EXISTS checkpoint_id ON TABLE run_recovery TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE run_recovery TYPE string;
    DEFINE FIELD IF NOT EXISTS ambiguous ON TABLE run_recovery TYPE int;
    DEFINE FIELD IF NOT EXISTS reconciled ON TABLE run_recovery TYPE int;
    DEFINE FIELD IF NOT EXISTS note ON TABLE run_recovery TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE run_recovery TYPE datetime;
    DEFINE INDEX IF NOT EXISTS run_recovery_record ON TABLE run_recovery FIELDS record_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS ambiguous_outcome SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE ambiguous_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE ambiguous_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE ambiguous_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS tool ON TABLE ambiguous_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS call_id ON TABLE ambiguous_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS observed ON TABLE ambiguous_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS resolution ON TABLE ambiguous_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE ambiguous_outcome TYPE datetime;
    DEFINE INDEX IF NOT EXISTS ambiguous_outcome_record ON TABLE ambiguous_outcome FIELDS record_id UNIQUE;

    // ----------------------------------------------------- background runs
    DEFINE TABLE IF NOT EXISTS background_run SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE background_run TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE background_run TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE background_run TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE background_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE background_run TYPE string;
    DEFINE FIELD IF NOT EXISTS budget ON TABLE background_run TYPE string;
    DEFINE FIELD IF NOT EXISTS steps ON TABLE background_run TYPE int;
    DEFINE FIELD IF NOT EXISTS tokens ON TABLE background_run TYPE int;
    DEFINE FIELD IF NOT EXISTS cost_micros ON TABLE background_run TYPE int;
    DEFINE FIELD IF NOT EXISTS progress ON TABLE background_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE background_run TYPE int;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE background_run TYPE datetime;
    DEFINE INDEX IF NOT EXISTS background_run_record ON TABLE background_run FIELDS record_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS run_progress SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE run_progress TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE run_progress TYPE string;
    DEFINE FIELD IF NOT EXISTS background_run_id ON TABLE run_progress TYPE string;
    DEFINE FIELD IF NOT EXISTS steps ON TABLE run_progress TYPE int;
    DEFINE FIELD IF NOT EXISTS tokens ON TABLE run_progress TYPE int;
    DEFINE FIELD IF NOT EXISTS cost_micros ON TABLE run_progress TYPE int;
    DEFINE FIELD IF NOT EXISTS message ON TABLE run_progress TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE run_progress TYPE datetime;
    DEFINE INDEX IF NOT EXISTS run_progress_record ON TABLE run_progress FIELDS record_id UNIQUE;

    // ----------------------------------------------------- capability ledger
    // The durable home of every capability added for Alpha frontend parity.
    // `body_json` is deliberately opaque: the ledger guarantees durability,
    // ordering and owner isolation, while each capability owns its payload shape.
    DEFINE TABLE IF NOT EXISTS capability_doc SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS collection ON TABLE capability_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE capability_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE capability_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE capability_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS version ON TABLE capability_doc TYPE int;
    DEFINE FIELD IF NOT EXISTS body_json ON TABLE capability_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE capability_doc TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE capability_doc TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE capability_doc TYPE datetime;
    DEFINE INDEX IF NOT EXISTS capability_doc_owner ON TABLE capability_doc FIELDS owner_id, collection, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS capability_doc_state ON TABLE capability_doc FIELDS owner_id, collection, state;
    DEFINE INDEX IF NOT EXISTS capability_doc_thread ON TABLE capability_doc FIELDS owner_id, collection, thread_id, updated_at;
    // Internal lifecycle recovery scans across owners but only for a bounded
    // collection/state page. This additive index is reversible with:
    // REMOVE INDEX IF EXISTS capability_doc_recovery ON TABLE capability_doc;
    DEFINE INDEX IF NOT EXISTS capability_doc_recovery ON TABLE capability_doc FIELDS collection, state, updated_at, owner_id, record_id;
    UPDATE capability_doc SET thread_id = encoding::json::decode(body_json).thread_id WHERE collection = 'thread_subagent_batch' AND thread_id = NONE;

    DEFINE TABLE IF NOT EXISTS capability_doc_event SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS event_id ON TABLE capability_doc_event TYPE string;
    DEFINE FIELD IF NOT EXISTS collection ON TABLE capability_doc_event TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE capability_doc_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE capability_doc_event TYPE string;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE capability_doc_event TYPE int;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE capability_doc_event TYPE string;
    DEFINE FIELD IF NOT EXISTS body_json ON TABLE capability_doc_event TYPE string;
    DEFINE FIELD IF NOT EXISTS at ON TABLE capability_doc_event TYPE datetime;
    DEFINE INDEX IF NOT EXISTS capability_doc_event_event ON TABLE capability_doc_event FIELDS event_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS capability_doc_event_seq ON TABLE capability_doc_event FIELDS owner_id, collection, record_id, seq UNIQUE;
"#];

/// Unified SurrealDB 4.0 tables for skills, souls/personas, prompt history, and operator preferences.
pub const UNIFICATION_SCHEMA: &[&str] = &[r#"
    DEFINE TABLE IF NOT EXISTS skill_doc SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id       ON TABLE skill_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS slug           ON TABLE skill_doc TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS name           ON TABLE skill_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS description    ON TABLE skill_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS body_md        ON TABLE skill_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS tier           ON TABLE skill_doc TYPE string ASSERT $value IN ['bundled', 'curated', 'custom', 'proposed'];
    DEFINE FIELD IF NOT EXISTS active_version ON TABLE skill_doc TYPE int DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS source_hash    ON TABLE skill_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS embedding      ON TABLE skill_doc TYPE option<array<float>>;
    DEFINE FIELD IF NOT EXISTS updated_at     ON TABLE skill_doc TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS skill_doc_unique_idx ON TABLE skill_doc FIELDS owner_id, slug UNIQUE;
    DEFINE INDEX IF NOT EXISTS skill_doc_name_bm25  ON TABLE skill_doc FIELDS name FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS skill_doc_desc_bm25  ON TABLE skill_doc FIELDS description FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS skill_doc_body_bm25  ON TABLE skill_doc FIELDS body_md FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS skill_doc_vec_idx    ON TABLE skill_doc FIELDS embedding DISKANN DIMENSION 384 DIST COSINE TYPE F16;

    DEFINE TABLE IF NOT EXISTS uses_skill TYPE RELATION IN phoenix_project|bot OUT skill_doc SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE uses_skill TYPE datetime DEFAULT time::now();

    DEFINE TABLE IF NOT EXISTS soul_doc SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE soul_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS kind       ON TABLE soul_doc TYPE string ASSERT $value IN ['soul', 'user'];
    DEFINE FIELD IF NOT EXISTS scope_id   ON TABLE soul_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS body_md    ON TABLE soul_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS version    ON TABLE soul_doc TYPE int DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE soul_doc TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS soul_doc_unique_idx ON TABLE soul_doc FIELDS owner_id, kind, scope_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS prompt_history SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE prompt_history TYPE string;
    DEFINE FIELD IF NOT EXISTS session_id ON TABLE prompt_history TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS text       ON TABLE prompt_history TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE prompt_history TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS prompt_history_bm25_idx ON TABLE prompt_history FIELDS text FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS prompt_history_time_idx ON TABLE prompt_history FIELDS owner_id, created_at;

    DEFINE TABLE IF NOT EXISTS operator_pref SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE operator_pref TYPE string;
    DEFINE FIELD IF NOT EXISTS namespace  ON TABLE operator_pref TYPE string;
    DEFINE FIELD IF NOT EXISTS payload    ON TABLE operator_pref TYPE object;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE operator_pref TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS operator_pref_unique_idx ON TABLE operator_pref FIELDS owner_id, namespace UNIQUE;

    DEFINE TABLE IF NOT EXISTS read_cursor SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE read_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS channel    ON TABLE read_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS scope_id   ON TABLE read_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS seen_at    ON TABLE read_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE read_cursor TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS read_cursor_unique_idx ON TABLE read_cursor FIELDS owner_id, channel, scope_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS plugin_state SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE plugin_state TYPE string;
    DEFINE FIELD IF NOT EXISTS plugin_id  ON TABLE plugin_state TYPE string;
    DEFINE FIELD IF NOT EXISTS enabled    ON TABLE plugin_state TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS config_json ON TABLE plugin_state TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE plugin_state TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS plugin_state_unique_idx ON TABLE plugin_state FIELDS owner_id, plugin_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS prompt_template SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE prompt_template TYPE string;
    DEFINE FIELD IF NOT EXISTS kind       ON TABLE prompt_template TYPE string;
    DEFINE FIELD IF NOT EXISTS name       ON TABLE prompt_template TYPE string;
    DEFINE FIELD IF NOT EXISTS body_md    ON TABLE prompt_template TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE prompt_template TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS prompt_template_unique_idx ON TABLE prompt_template FIELDS owner_id, kind, name UNIQUE;

    DEFINE TABLE IF NOT EXISTS recipe_doc SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id    ON TABLE recipe_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS slug        ON TABLE recipe_doc TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS title       ON TABLE recipe_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS description ON TABLE recipe_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS prompt      ON TABLE recipe_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS params_json ON TABLE recipe_doc TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at  ON TABLE recipe_doc TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS recipe_doc_unique_idx ON TABLE recipe_doc FIELDS owner_id, slug UNIQUE;
    DEFINE INDEX IF NOT EXISTS recipe_doc_title_bm25 ON TABLE recipe_doc FIELDS title FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS recipe_doc_desc_bm25  ON TABLE recipe_doc FIELDS description FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS recipe_doc_prompt_bm25 ON TABLE recipe_doc FIELDS prompt FULLTEXT ANALYZER phoenix_prose BM25;

    DEFINE TABLE IF NOT EXISTS learning_entry SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id      ON TABLE learning_entry TYPE string;
    DEFINE FIELD IF NOT EXISTS entry_id      ON TABLE learning_entry TYPE string;
    DEFINE FIELD IF NOT EXISTS kind          ON TABLE learning_entry TYPE string;
    DEFINE FIELD IF NOT EXISTS title         ON TABLE learning_entry TYPE string;
    DEFINE FIELD IF NOT EXISTS body          ON TABLE learning_entry TYPE string;
    DEFINE FIELD IF NOT EXISTS metadata_json ON TABLE learning_entry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at    ON TABLE learning_entry TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS learning_entry_unique_idx ON TABLE learning_entry FIELDS owner_id, entry_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS learning_entry_title_bm25 ON TABLE learning_entry FIELDS title FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS learning_entry_body_bm25  ON TABLE learning_entry FIELDS body FULLTEXT ANALYZER phoenix_prose BM25;

    DEFINE TABLE IF NOT EXISTS roaming_node SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id     ON TABLE roaming_node TYPE string;
    DEFINE FIELD IF NOT EXISTS node_id      ON TABLE roaming_node TYPE string;
    DEFINE FIELD IF NOT EXISTS kind         ON TABLE roaming_node TYPE string;
    DEFINE FIELD IF NOT EXISTS payload_json ON TABLE roaming_node TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at   ON TABLE roaming_node TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS roaming_node_unique_idx ON TABLE roaming_node FIELDS owner_id, kind, node_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS trusts_peer TYPE RELATION IN roaming_node OUT roaming_node SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS trust_level ON TABLE trusts_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at  ON TABLE trusts_peer TYPE datetime DEFAULT time::now();

    DEFINE TABLE IF NOT EXISTS workflow_gate SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id     ON TABLE workflow_gate TYPE string;
    DEFINE FIELD IF NOT EXISTS gate_id      ON TABLE workflow_gate TYPE string;
    DEFINE FIELD IF NOT EXISTS payload_json ON TABLE workflow_gate TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at   ON TABLE workflow_gate TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS workflow_gate_unique_idx ON TABLE workflow_gate FIELDS owner_id, gate_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS lane_state SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id     ON TABLE lane_state TYPE string;
    DEFINE FIELD IF NOT EXISTS lane_id      ON TABLE lane_state TYPE string;
    DEFINE FIELD IF NOT EXISTS payload_json ON TABLE lane_state TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at   ON TABLE lane_state TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS lane_state_unique_idx ON TABLE lane_state FIELDS owner_id, lane_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS learned_from TYPE RELATION IN learning_entry OUT skill_doc|session SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE learned_from TYPE datetime DEFAULT time::now();

    DEFINE TABLE IF NOT EXISTS unification_audit SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS kind       ON TABLE unification_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS target_id  ON TABLE unification_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS event_name ON TABLE unification_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS at         ON TABLE unification_audit TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS unification_audit_at_idx ON TABLE unification_audit FIELDS kind, at;

    DEFINE EVENT IF NOT EXISTS skill_doc_audit_event ON TABLE skill_doc
        WHEN $event IN ['CREATE', 'UPDATE'] THEN {
            CREATE unification_audit SET
                kind = 'skill_doc',
                target_id = $after.slug,
                event_name = $event,
                at = time::now();
        };

    DEFINE EVENT IF NOT EXISTS soul_doc_audit_event ON TABLE soul_doc
        WHEN $event IN ['CREATE', 'UPDATE'] THEN {
            CREATE unification_audit SET
                kind = 'soul_doc',
                target_id = string::concat($after.kind, ':', $after.scope_id),
                event_name = $event,
                at = time::now();
        };
"#];
