//! Moving a Phoenix installation from SQLite to SurrealDB.
//!
//! SQLite stays the migration source. This module reads a Phoenix SQLite file and
//! writes its records into a SurrealDB datastore, so the operator can move an
//! installation without re-running the agent's history by hand.
//!
//! # What it moves
//!
//! The tables whose records are the agent's own history, and whose shape survives the
//! move without loss:
//!
//! | SQLite table | SurrealDB table |
//! |---|---|
//! | `threads` | `thread` |
//! | `messages` | `message` |
//! | `runs` | `run` |
//! | `run_events` | `run_event` |
//! | `goals` | `goal` |
//! | `tasks` | `task` |
//! | `bots` | `bot` |
//! | `swarms` | `swarm` |
//! | `memory_items` | `memory_item` |
//! | `approvals` | `approval` |
//! | `audit_events` | `audit_event` |
//! | `kv` | `kv` |
//!
//! # What it does not move
//!
//! The tables that are **derived** are rebuilt by the engine rather than copied:
//!
//! * the FTS5 index and its shadow tables, which become the SurrealDB `FULLTEXT`
//!   index;
//! * the embeddings, which live in the derived `memory_vector` table and are
//!   re-embedded from the record's content;
//! * the `WITHOUT ROWID` tables, whose edges become record links.
//!
//! That is the same rule the schema follows: a record is authoritative, an index is
//! derived.
//!
//! # Safety
//!
//! The migration **reads** the SQLite file and **writes** to the SurrealDB
//! datastore. It never writes to the SQLite file, so a failed migration leaves the
//! source untouched and the operator can fix the problem and run it again.

use std::collections::BTreeMap;

use crate::engine::SurrealEngine;
use crate::error::{SurrealError, SurrealResult};
use crate::schema;

/// What a migration did.
#[derive(Debug, Clone, Default)]
pub struct MigrationReport {
    /// How many rows each table contributed.
    pub rows: BTreeMap<String, usize>,
    /// The tables that were read.
    pub tables: Vec<String>,
    /// The tables that were not moved, and why.
    pub skipped: Vec<(String, &'static str)>,
}

impl MigrationReport {
    /// The total number of rows moved.
    pub fn total(&self) -> usize {
        self.rows.values().sum()
    }
}

/// The mapping from a SQLite table to a SurrealDB table.
const MAPPING: &[(&str, &str)] = &[
    ("threads", "thread"),
    ("messages", "message"),
    ("runs", "run"),
    ("run_events", "run_event"),
    ("goals", "goal"),
    ("tasks", "task"),
    ("bots", "bot"),
    ("swarms", "swarm"),
    ("memory_items", "memory_item"),
    ("approvals", "approval"),
    ("audit_events", "audit_event"),
    ("kv", "kv"),
];

/// The tables that are derived and are rebuilt rather than copied.
const DERIVED: &[(&str, &'static str)] = &[
    ("messages_fts", "rebuilt as the SurrealDB full-text index"),
    (
        "messages_fts_config",
        "rebuilt as the SurrealDB full-text index",
    ),
    (
        "messages_fts_idx",
        "rebuilt as the SurrealDB full-text index",
    ),
    ("memory_fts", "rebuilt as the SurrealDB full-text index"),
    (
        "memory_fts_config",
        "rebuilt as the SurrealDB full-text index",
    ),
    ("memory_fts_idx", "rebuilt as the SurrealDB full-text index"),
    ("memory_episodic", "merged into the memory record's type"),
    ("memory_semantic", "merged into the memory record's type"),
    ("memory_procedural", "merged into the memory record's type"),
    ("memory_prospective", "merged into the memory record's type"),
    ("memory_working", "merged into the memory record's type"),
];

/// Move a Phoenix SQLite database into a SurrealDB datastore.
///
/// The SQLite file is opened read-only, so the source is never modified.
pub async fn migrate_sqlite(
    sqlite_path: &std::path::Path,
    engine: &SurrealEngine,
) -> SurrealResult<MigrationReport> {
    let source = rusqlite::Connection::open_with_flags(
        sqlite_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|error| {
        SurrealError::Backup(format!(
            "cannot open the SQLite database read-only: {error}"
        ))
    })?;

    let mut report = MigrationReport::default();

    for (sqlite_table, surreal_table) in MAPPING {
        if !table_exists(&source, sqlite_table)? {
            report.skipped.push((
                (*sqlite_table).to_string(),
                "the table is not in this installation",
            ));
            continue;
        }
        let moved = copy_table(&source, engine, sqlite_table, surreal_table).await?;
        report.rows.insert((*sqlite_table).to_string(), moved);
        report.tables.push((*sqlite_table).to_string());
    }

    for (table, reason) in DERIVED {
        if table_exists(&source, table)? {
            report.skipped.push(((*table).to_string(), reason));
        }
    }

    Ok(report)
}

/// Copy one table's rows into its SurrealDB counterpart.
async fn copy_table(
    source: &rusqlite::Connection,
    engine: &SurrealEngine,
    sqlite_table: &str,
    surreal_table: &str,
) -> SurrealResult<usize> {
    let mut statement = source
        .prepare(&format!("SELECT * FROM \"{sqlite_table}\""))
        .map_err(|error| {
            SurrealError::Backup(format!("cannot read the table {sqlite_table}: {error}"))
        })?;

    let columns: Vec<String> = statement
        .column_names()
        .iter()
        .map(|name| name.to_string())
        .collect();

    let mut moved = 0usize;
    let mut rows = statement.query([]).map_err(|error| {
        SurrealError::Backup(format!("cannot read the table {sqlite_table}: {error}"))
    })?;

    while let Some(row) = rows.next().map_err(|error| {
        SurrealError::Backup(format!("cannot read the table {sqlite_table}: {error}"))
    })? {
        let mut fields: Vec<(String, surrealdb::types::Value)> = Vec::new();
        // The record id is the Phoenix identifier, so a re-run updates rather than
        // duplicates. It is read from the source row directly rather than from the
        // converted fields, because a converted value is not a string any more.
        let mut identifier: Option<String> = None;
        for (index, column) in columns.iter().enumerate() {
            if column == "id" {
                // `id` is the record id in SurrealDB, so Phoenix's own identifier
                // is carried in `record_id` instead.
                let value: Option<String> = row.get(index).ok();
                if let Some(value) = value {
                    identifier = Some(value.clone());
                    fields.push(("record_id".to_string(), crate::engine::value(value)));
                }
                continue;
            }
            let value = sql_value(row, index);
            if let Some(value) = value {
                fields.push((column.clone(), value));
            }
        }

        let identifier = identifier.unwrap_or_else(|| format!("{sqlite_table}-{moved}"));

        let id = surrealdb::types::RecordId::new(surreal_table, identifier);
        let mut object = surrealdb::types::Object::new();
        for (name, value) in fields {
            object.insert(name, value);
        }
        engine
            .db()
            .upsert::<Option<surrealdb::types::Value>>(id)
            .content(surrealdb::types::Value::from(object))
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot write a row of {sqlite_table}: {error}"))
            })?;
        moved += 1;
    }

    Ok(moved)
}

/// Read one column as a SurrealDB value.
fn sql_value(row: &rusqlite::Row<'_>, index: usize) -> Option<surrealdb::types::Value> {
    use rusqlite::types::ValueRef;

    match row.get_ref(index).ok()? {
        ValueRef::Null => None,
        ValueRef::Integer(value) => Some(crate::engine::value(value as i64)),
        ValueRef::Real(value) => Some(crate::engine::value(value)),
        ValueRef::Text(value) => Some(crate::engine::value(
            String::from_utf8_lossy(value).into_owned(),
        )),
        ValueRef::Blob(value) => Some(crate::engine::value(
            value.iter().map(|byte| *byte as i64).collect::<Vec<i64>>(),
        )),
    }
}

/// Whether a table exists in the SQLite database.
fn table_exists(connection: &rusqlite::Connection, table: &str) -> rusqlite::Result<bool> {
    let count: i64 = connection.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [table],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

/// The tables the schema declares, for a report.
pub fn schema_tables() -> &'static [&'static str] {
    &[
        schema::MEMORY_TABLE,
        schema::MEMORY_VECTOR_TABLE,
        schema::MEMORY_RELATION_TABLE,
        schema::MEMORY_TRACE_TABLE,
    ]
}
