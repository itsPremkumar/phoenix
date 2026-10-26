//! Backend-agnostic schema migration helpers.
//!
//! This module is intentionally NOT feature-gated: it contains no database client code.
//! It is the canonical source of DDL for both backends. Each concrete [`SwarmStore`]
//! implementation consumes [`migrations`] from within its own `migrate()` to apply the
//! schema, so the schemas stay in one place and can never drift between SQLite and
//! SurrealDB.
//!
//! [`run_migrations`] is the idempotent entry point: it delegates to the store's own
//! `migrate()`, which creates an idempotent `_schema_version` marker (SQLite) / tables
//! (SurrealDB) and applies exactly the statements enumerated here.

use crate::error::Result;
use crate::storage::SwarmStore;

/// The two SQL dialects we emit DDL for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// SQLite (`rusqlite`).
    Sqlite,
    /// SurrealDB (SurrealQL `DEFINE TABLE` / `DEFINE INDEX`).
    Surreal,
}

/// A single, named, idempotent schema migration.
///
/// `up` holds the dialect-specific DDL. [`migrations`] returns the list for a chosen
/// [`Dialect`]; [`migrations`] (no argument) returns the SQLite variant for convenience.
#[derive(Debug, Clone)]
pub struct Migration {
    pub version: u32,
    pub name: String,
    pub up: &'static str,
}

/// Return the canonical migration list for `dialect`, mirroring every field in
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
    ]
}

/// SurrealDB variant of the migration list (SurrealQL `DEFINE TABLE` / `DEFINE INDEX`).
pub fn migrations_surreal() -> Vec<Migration> {
    vec![
        Migration {
            version: 1,
            name: "credentials".into(),
            up: "DEFINE TABLE IF NOT EXISTS credential SCHEMAFULL;
                 DEFINE INDEX IF NOT EXISTS cred_swarm ON TABLE credential FIELDS swarm_id;",
        },
        Migration {
            version: 2,
            name: "sessions".into(),
            up: "DEFINE TABLE IF NOT EXISTS session SCHEMAFULL;
                 DEFINE INDEX IF NOT EXISTS sess_worker ON TABLE session FIELDS swarm_id, worker_id;",
        },
        Migration {
            version: 3,
            name: "leases".into(),
            up: "DEFINE TABLE IF NOT EXISTS task_lease SCHEMAFULL;
                 DEFINE INDEX IF NOT EXISTS lease_task ON TABLE task_lease FIELDS task_id;",
        },
        Migration {
            version: 4,
            name: "messages".into(),
            up: "DEFINE TABLE IF NOT EXISTS message SCHEMAFULL;",
        },
        Migration {
            version: 5,
            name: "events".into(),
            up: "DEFINE TABLE IF NOT EXISTS swarm_event SCHEMAFULL;
                 DEFINE INDEX IF NOT EXISTS event_seq ON TABLE swarm_event FIELDS seq;",
        },
        Migration {
            version: 6,
            name: "notes".into(),
            up: "DEFINE TABLE IF NOT EXISTS note SCHEMAFULL;
                 DEFINE INDEX IF NOT EXISTS note_swarm ON TABLE note FIELDS swarm_id;",
        },
        Migration {
            version: 7,
            name: "proposals".into(),
            up: "DEFINE TABLE IF NOT EXISTS proposal SCHEMAFULL;
                 DEFINE INDEX IF NOT EXISTS prop_swarm ON TABLE proposal FIELDS swarm_id;",
        },
    ]
}

/// Apply the schema for any [`SwarmStore`].
///
/// The trait exposes no raw-SQL primitive, so the actual DDL application lives inside
/// each backend's `migrate()` (which consumes [`migrations_for`]). This function is the
/// idempotent orchestrator: calling it repeatedly is safe. The store's `migrate()`
/// creates a `_schema_version` marker (SQLite) / declares the tables (SurrealDB) so the
/// work is performed exactly once per store.
pub async fn run_migrations<S: SwarmStore + ?Sized>(store: &S) -> Result<()> {
    store.migrate().await
}
