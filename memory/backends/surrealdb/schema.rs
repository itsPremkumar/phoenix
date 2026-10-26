//! Idempotent SurrealQL schema applied on every `open()`.
//!
//! Mirrors the Phoenix memory schema shape from the project docs: a canonical
//! `memory_item` row, a relation table `memory_rel` for the graph, a derived
//! `memory_vector` table, and bounded `memory_trace` tables. All statements are
//! `IF NOT EXISTS` so applying them repeatedly never destroys data.

pub const SCHEMA: &[&str] = &[
    // ── Canonical memory record ───────────────────────────────────────────
    "DEFINE TABLE IF NOT EXISTS memory_item;",
    "DEFINE FIELD IF NOT EXISTS owner ON memory_item TYPE string;",
    "DEFINE FIELD IF NOT EXISTS scope ON memory_item TYPE string;",
    "DEFINE FIELD IF NOT EXISTS kind ON memory_item TYPE string;",
    "DEFINE FIELD IF NOT EXISTS tier ON memory_item TYPE string;",
    "DEFINE FIELD IF NOT EXISTS content ON memory_item TYPE object;",
    "DEFINE FIELD IF NOT EXISTS text ON memory_item TYPE string;",
    "DEFINE FIELD IF NOT EXISTS confidence ON memory_item TYPE float;",
    "DEFINE FIELD IF NOT EXISTS state ON memory_item TYPE string;",
    "DEFINE FIELD IF NOT EXISTS revision ON memory_item TYPE int;",
    "DEFINE FIELD IF NOT EXISTS observed_at ON memory_item TYPE number;",
    "DEFINE FIELD IF NOT EXISTS known_at ON memory_item TYPE number;",
    "DEFINE FIELD IF NOT EXISTS valid_from ON memory_item TYPE number;",
    "DEFINE FIELD IF NOT EXISTS valid_to ON memory_item TYPE option<number>;",
    "DEFINE FIELD IF NOT EXISTS content_hash ON memory_item TYPE string;",
    "DEFINE FIELD IF NOT EXISTS embedding_status ON memory_item TYPE string;",
    "DEFINE INDEX IF NOT EXISTS memory_owner_scope ON memory_item FIELDS owner, scope;",
    "DEFINE INDEX IF NOT EXISTS memory_kind ON memory_item FIELDS kind;",
    "DEFINE INDEX IF NOT EXISTS memory_tier ON memory_item FIELDS tier;",
    // FULLTEXT/BM25 lexical index (engine-dependent).
    "DEFINE FULLTEXT INDEX IF NOT EXISTS memory_fts ON memory_item FIELDS text;",
    // ── Graph relations ───────────────────────────────────────────────────
    "DEFINE TABLE IF NOT EXISTS memory_rel TYPE RELATION FROM memory_item TO memory_item;",
    "DEFINE FIELD IF NOT EXISTS kind ON memory_rel TYPE string;",
    "DEFINE FIELD IF NOT EXISTS confidence ON memory_rel TYPE float;",
    "DEFINE FIELD IF NOT EXISTS valid_from ON memory_rel TYPE number;",
    "DEFINE FIELD IF NOT EXISTS valid_to ON memory_rel TYPE option<number>;",
    // ── Derived vectors (rebuildable) ─────────────────────────────────────
    "DEFINE TABLE IF NOT EXISTS memory_vector;",
    "DEFINE FIELD IF NOT EXISTS record_id ON memory_vector TYPE string;",
    "DEFINE FIELD IF NOT EXISTS vector ON memory_vector TYPE array;",
    "DEFINE FIELD IF NOT EXISTS model_id ON memory_vector TYPE string;",
    "DEFINE INDEX IF NOT EXISTS memory_vector_record ON memory_vector FIELDS record_id;",
    // ── Bounded traces (recall / decision / response) ─────────────────────
    "DEFINE TABLE IF NOT EXISTS memory_trace;",
    "DEFINE FIELD IF NOT EXISTS trace_type ON memory_trace TYPE string;",
    "DEFINE FIELD IF NOT EXISTS payload ON memory_trace TYPE object;",
    "DEFINE FIELD IF NOT EXISTS created_at ON memory_trace TYPE number;",
];
