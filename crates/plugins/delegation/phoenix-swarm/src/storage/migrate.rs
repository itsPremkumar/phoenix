//! Schema migration catalog for the SurrealDB backend.
//!
//! This module is intentionally NOT feature-gated and contains no database client code.
//! It exposes the SurrealQL schema catalog for inspection and tooling. The concrete
//! backend owns its operational, idempotent `migrate()` implementation; it does not yet
//! execute this catalog. Keep this distinction explicit until migration execution,
//! version tracking, and rollback semantics are unified.

use crate::error::Result;
use crate::storage::SwarmStore;

/// Latest additive Swarm schema revision represented by the current backend setup.
/// Keep synchronized with the SurrealDB operational migrator.
pub const CURRENT_SCHEMA_VERSION: u32 = 8;

/// A single named schema revision in the inspection catalog.
///
/// `up` holds the SurrealQL DDL. [`migrations`] returns the full list.
#[derive(Debug, Clone)]
pub struct Migration {
    pub version: u32,
    pub name: String,
    pub up: &'static str,
}

/// The SurrealQL schema catalog (SurrealQL `DEFINE TABLE` / `DEFINE INDEX`),
/// mirroring every field in `crate::types` (credentials, sessions, leases,
/// messages, events, notes, proposals).
pub fn migrations() -> Vec<Migration> {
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
