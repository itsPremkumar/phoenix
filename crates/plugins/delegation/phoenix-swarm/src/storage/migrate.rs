use crate::error::Result;
use crate::storage::SwarmStore;

pub const CURRENT_SCHEMA_VERSION: u32 = 8;

#[derive(Debug, Clone)]
pub struct Migration {
    pub version: u32,
    pub name: String,
    pub up: &'static str,
}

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
            // The shared `session` table is SCHEMAFULL in core schema; defining
            // it SCHEMALESS here made core typing lose depending on init order.
            // Swarm sessions live in the prefixed table via self.table("session").
            up: "",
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
            // `message` is SCHEMAFULL in core schema; don't redefine it SCHEMALESS.
            up: "",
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

pub async fn run_migrations<S: SwarmStore + ?Sized>(store: &S) -> Result<()> {
    store.migrate().await
}
