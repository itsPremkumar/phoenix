//! Backend-agnostic schema migration helpers.
//!
//! This module is intentionally NOT feature-gated and contains no database client code.
//! It exposes a dialect-specific schema catalog for inspection and tooling. The concrete
//! backends currently own their operational, idempotent `migrate()` implementations;
//! they do not yet execute this catalog. Keep this distinction explicit until migration
//! execution, version tracking, and rollback semantics are unified across both backends.
//!
//! [`run_migrations`] delegates to the selected store's `migrate()` implementation. It
//! does not currently provide a transactional, reversible migration runner.

use crate::error::Result;
use crate::storage::SwarmStore;

/// Latest additive Swarm schema revision represented by the current backend setup.
/// Keep synchronized with the SQLite and SurrealDB operational migrators below.
pub const CURRENT_SCHEMA_VERSION: u32 = 8;

/// The two SQL dialects we emit DDL for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// SQLite (`rusqlite`).
    Sqlite,
    /// SurrealDB (SurrealQL `DEFINE TABLE` / `DEFINE INDEX`).
    Surreal,
}

/// A single named schema revision in the inspection catalog.
///
/// `up` holds the dialect-specific DDL. [`migrations`] returns the list for a chosen
/// [`Dialect`]; [`migrations`] (no argument) returns the SQLite variant for convenience.
#[derive(Debug, Clone)]
pub struct Migration {
    pub version: u32,
    pub name: String,
    pub up: &'static str,
}

/// Return the schema catalog for `dialect`, mirroring every field in
/// `crate::types` (credentials, sessions, leases, messages, events, notes, proposals).
pub fn migrations_for(dialect: Dialect) -> Vec<Migration> {
    match dialect {
        Dialect::Sqlite => migrations(),
        Dialect::Surreal => migrations_surreal(),
    }
}

/// SQLite variant of the migration list (default for [`Migration`]-returning callers).
pub fn migrations() -> Vec<Migration> {
    vec![
        Migration {
            version: 1,
            name: "credentials".into(),
            up: r#"
                CREATE TABLE IF NOT EXISTS credentials (
                    id TEXT PRIMARY KEY, owner_id TEXT NOT NULL, worker_id TEXT NOT NULL,
                    swarm_id TEXT NOT NULL, token_hash TEXT NOT NULL, scopes TEXT NOT NULL,
                    issued_at TEXT NOT NULL, expires_at TEXT NOT NULL, rotated_from TEXT,
                    revoked_at TEXT, revoke_reason TEXT);
                CREATE INDEX IF NOT EXISTS idx_cred_swarm ON credentials(swarm_id);
            "#,
        },
        Migration {
            version: 2,
            name: "sessions".into(),
            up: r#"
                CREATE TABLE IF NOT EXISTS sessions (
                    session_id TEXT PRIMARY KEY, worker_id TEXT NOT NULL, owner_id TEXT NOT NULL,
                    swarm_id TEXT NOT NULL, credential_id TEXT NOT NULL, fence INTEGER NOT NULL,
                    status TEXT NOT NULL, registered_at TEXT NOT NULL, last_heartbeat TEXT NOT NULL,
                    label TEXT, reconnect_token TEXT);
                CREATE INDEX IF NOT EXISTS idx_sess_worker ON sessions(swarm_id, worker_id);
            "#,
        },
        Migration {
            version: 3,
            name: "leases".into(),
            up: r#"
                CREATE TABLE IF NOT EXISTS leases (
                    lease_id TEXT PRIMARY KEY, task_id TEXT NOT NULL UNIQUE, swarm_id TEXT NOT NULL,
                    owner_id TEXT NOT NULL, worker_id TEXT, fence INTEGER NOT NULL,
                    generation INTEGER NOT NULL, state TEXT NOT NULL, claimed_at TEXT, expires_at TEXT,
                    partial_result TEXT, reclaim_reason TEXT, retries INTEGER NOT NULL DEFAULT 0);
                CREATE INDEX IF NOT EXISTS idx_lease_task ON leases(task_id);
                CREATE INDEX IF NOT EXISTS idx_lease_state ON leases(state, expires_at);
            "#,
        },
        Migration {
            version: 4,
            name: "messages".into(),
            up: r#"
                CREATE TABLE IF NOT EXISTS messages (
                    id TEXT PRIMARY KEY, correlation_id TEXT, from_worker TEXT NOT NULL,
                    target_type TEXT NOT NULL, target_worker TEXT, target_topic TEXT, target_swarm TEXT,
                    target_json TEXT NOT NULL, body_json TEXT NOT NULL, ttl_secs INTEGER,
                    created_at TEXT NOT NULL, expires_at TEXT, acked INTEGER NOT NULL DEFAULT 0,
                    acked_at TEXT, payload_size INTEGER NOT NULL, signature TEXT);
                CREATE INDEX IF NOT EXISTS idx_msg_worker ON messages(target_type, target_worker);
                CREATE INDEX IF NOT EXISTS idx_msg_topic ON messages(target_type, target_topic);
            "#,
        },
        Migration {
            version: 5,
            name: "events".into(),
            up: r#"
                CREATE TABLE IF NOT EXISTS events (
                    seq INTEGER PRIMARY KEY, id TEXT NOT NULL, swarm_id TEXT, task_id TEXT,
                    worker_id TEXT, kind TEXT NOT NULL, payload TEXT NOT NULL, ts TEXT NOT NULL);
                CREATE INDEX IF NOT EXISTS idx_event_seq ON events(seq);
                CREATE INDEX IF NOT EXISTS idx_event_swarm_seq ON events(swarm_id, seq);
            "#,
        },
        Migration {
            version: 6,
            name: "notes".into(),
            up: r#"
                CREATE TABLE IF NOT EXISTS notes (
                    id TEXT PRIMARY KEY, swarm_id TEXT NOT NULL, task_id TEXT, run_id TEXT,
                    author TEXT NOT NULL, body TEXT NOT NULL, evidence TEXT NOT NULL,
                    confidence REAL NOT NULL, trust TEXT NOT NULL, revision_of TEXT,
                    supersedes TEXT NOT NULL, tags TEXT NOT NULL, created_at TEXT NOT NULL);
                CREATE INDEX IF NOT EXISTS idx_note_swarm ON notes(swarm_id);
            "#,
        },
        Migration {
            version: 7,
            name: "proposals".into(),
            up: r#"
                CREATE TABLE IF NOT EXISTS proposals (
                    id TEXT PRIMARY KEY, swarm_id TEXT NOT NULL, owner_id TEXT NOT NULL,
                    parent_plan_id TEXT, tasks TEXT NOT NULL, edges TEXT NOT NULL,
                    requested_roles TEXT NOT NULL, budget TEXT NOT NULL, acceptance TEXT NOT NULL,
                    status TEXT NOT NULL, created_at TEXT NOT NULL, validated_at TEXT,
                    activated_at TEXT, activated_by TEXT, reject_reason TEXT);
                CREATE INDEX IF NOT EXISTS idx_prop_swarm ON proposals(swarm_id);
            "#,
        },
        Migration {
            version: 8,
            name: "swarm_event_scope_index".into(),
            up: "CREATE INDEX IF NOT EXISTS idx_event_swarm_seq ON events(swarm_id, seq);",
        },
    ]
}

/// SurrealDB variant of the migration list (SurrealQL `DEFINE TABLE` / `DEFINE INDEX`).
pub fn migrations_surreal() -> Vec<Migration> {
    vec![
        Migration {
            version: 1,
            name: "credentials".into(),
            up: "DEFINE TABLE IF NOT EXISTS credential SCHEMALESS;
                 DEFINE INDEX IF NOT EXISTS cred_swarm ON TABLE credential FIELDS swarm_id;",
        },
        Migration {
            version: 2,
            name: "sessions".into(),
            up: "DEFINE TABLE IF NOT EXISTS session SCHEMALESS;
                 DEFINE INDEX IF NOT EXISTS sess_worker ON TABLE session FIELDS swarm_id, worker_id;",
        },
        Migration {
            version: 3,
            name: "leases".into(),
            up: "DEFINE TABLE IF NOT EXISTS task_lease SCHEMALESS;
                 DEFINE INDEX IF NOT EXISTS lease_task ON TABLE task_lease FIELDS task_id;",
        },
        Migration {
            version: 4,
            name: "messages".into(),
            up: "DEFINE TABLE IF NOT EXISTS message SCHEMALESS;",
        },
        Migration {
            version: 5,
            name: "events".into(),
            up: "DEFINE TABLE IF NOT EXISTS swarm_event SCHEMALESS;
                 DEFINE INDEX IF NOT EXISTS event_seq ON TABLE swarm_event FIELDS seq;",
        },
        Migration {
            version: 6,
            name: "notes".into(),
            up: "DEFINE TABLE IF NOT EXISTS note SCHEMALESS;
                 DEFINE INDEX IF NOT EXISTS note_swarm ON TABLE note FIELDS swarm_id;",
        },
        Migration {
            version: 7,
            name: "proposals".into(),
            up: "DEFINE TABLE IF NOT EXISTS proposal SCHEMALESS;
                 DEFINE INDEX IF NOT EXISTS prop_swarm ON TABLE proposal FIELDS swarm_id;",
        },
        Migration {
            version: 8,
            name: "swarm_event_scope_index".into(),
            up: "DEFINE INDEX IF NOT EXISTS event_swarm_seq ON TABLE swarm_event FIELDS swarm_id, seq;",
        },
    ]
}

/// Apply the schema for any [`SwarmStore`].
///
/// The trait exposes no raw-SQL primitive, so actual DDL application lives inside each
/// backend's `migrate()`. This function delegates to that idempotent setup. It does not
/// yet apply this catalog, track SurrealDB revisions, or offer rollback operations.
pub async fn run_migrations<S: SwarmStore + ?Sized>(store: &S) -> Result<()> {
    store.migrate().await
}
