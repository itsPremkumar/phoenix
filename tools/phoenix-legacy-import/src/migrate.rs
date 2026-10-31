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
//! | `task_deps` | `task_dep` relation |
//! | `swarm_members` | `swarm_member` relation |
//! | `memory_items` | `memory_item` |
//! | `memory_episodic` | `memory_episodic` |
//! | `memory_semantic` | `memory_semantic` |
//! | `memory_procedural` | `memory_procedural` |
//! | `memory_working` | `memory_working` |
//! | `memory_prospective` | `memory_prospective` |
//! | `memory_recall_log` | `memory_recall_trace` |
//! | `memory_consolidation_log` | `memory_consolidation_event` |
//! | `memory_preferences` | `memory_preference` |
//! | `memory_summaries` | `memory_summary` |
//! | `memory_beliefs` | `memory_belief` |
//! | `memory_experiences` | `memory_experience` |
//! | `memory_lifecycle` | `memory_lifecycle` |
//! | `memory_conflicts` | `memory_conflict` |
//! | `memory_consolidation_proposals` | `memory_consolidation` |
//! | `approvals` | `approval` |
//! | `audit_events` | `audit_event` |
//! | `users` | `auth_user` |
//! | `sessions` | `auth_session` |
//! | `personal_access_tokens` | `personal_access_token` |
//! | `automations` | `automation` |
//! | `automation_runs` | `automation_run` |
//! | `automation_receipts` | `automation_receipt` |
//! | `kv` | `kv` |
//!
//! The table below is a typed row mapping, not proof that every corresponding
//! production repository has been switched to SurrealDB. `legacy_row` is a
//! recovery archive only; application workflows cannot use its opaque values.
//!
//! # Derived data and tables without a domain mapping
//!
//! The data that is **derived** is rebuilt by the engine rather than copied:
//!
//! * the FTS5 index and its shadow tables, which become the SurrealDB `FULLTEXT`
//!   index;
//! * the embeddings, which live in the derived `memory_vector` table and are
//!   re-embedded from the record's content;
//!
//! Every other source table without an explicit Phoenix domain mapping is preserved
//! in `legacy_row` with its source table, ordered column names, SQLite storage types,
//! and byte-preserving cell values. These archived rows prevent data loss, but Phoenix
//! cannot use them through domain operations until an adapter is added. The migration
//! report keeps the typed-mapped and archived row counts separate. A table must be
//! explicitly classified as active, derived, retired, or archive-only before runtime
//! cutover; archive presence is not repository parity.
//!
//! # Safety
//!
//! The migration **reads** the SQLite file and **writes** to the SurrealDB
//! datastore. It never writes to the SQLite file, so a failed migration leaves the
//! source untouched and the operator can fix the problem and run it again.

use std::collections::BTreeMap;

use crate::engine::SurrealEngine;
use crate::error::{SurrealError, SurrealResult};
use crate::repositories::memory::{MemoryRecord, SurrealMemoryStore};
use crate::schema;

/// What a migration did.
#[derive(Debug, Clone, Default)]
pub struct MigrationReport {
    /// How many rows each table contributed.
    pub rows: BTreeMap<String, usize>,
    /// How many rows were preserved as opaque, typed legacy data per source table.
    /// These rows are backed up in SurrealDB but do not imply domain repository parity.
    pub archived_rows: BTreeMap<String, usize>,
    /// The tables that were read.
    pub tables: Vec<String>,
    /// The tables that were not moved, and why.
    pub skipped: Vec<(String, &'static str)>,
}

impl MigrationReport {
    /// The total number of rows moved.
    pub fn total(&self) -> usize {
        self.rows.values().sum::<usize>() + self.archived_rows.values().sum::<usize>()
    }
}

/// The mapping from a SQLite table to a SurrealDB table.
const MAPPING: &[(&str, &str)] = &[
    ("threads", "thread"),
    ("messages", "message"),
    ("context_windows", "context_window"),
    ("context_window_messages", "context_window_message"),
    ("runs", "run"),
    ("run_events", "run_event"),
    ("goals", "goal"),
    ("tasks", "task"),
    ("bots", "bot"),
    ("swarms", "swarm"),
    ("task_deps", "task_dep"),
    ("swarm_members", "swarm_member"),
    ("memory_items", "memory_item"),
    ("memory_episodic", "memory_episodic"),
    ("memory_semantic", "memory_semantic"),
    ("memory_procedural", "memory_procedural"),
    ("memory_working", "memory_working"),
    ("memory_prospective", "memory_prospective"),
    ("memory_recall_log", "memory_recall_trace"),
    ("memory_consolidation_log", "memory_consolidation_event"),
    ("memory_preferences", "memory_preference"),
    ("memory_summaries", "memory_summary"),
    ("memory_beliefs", "memory_belief"),
    ("memory_experiences", "memory_experience"),
    ("memory_lifecycle", "memory_lifecycle"),
    ("memory_conflicts", "memory_conflict"),
    ("memory_consolidation_proposals", "memory_consolidation"),
    ("approvals", "approval"),
    ("audit_events", "audit_event"),
    ("users", "auth_user"),
    ("sessions", "auth_session"),
    ("personal_access_tokens", "personal_access_token"),
    ("automations", "automation"),
    ("automation_runs", "automation_run"),
    ("automation_receipts", "automation_receipt"),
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

    // Find every SQLite FTS5 table in the source, including surfaces added after
    // this importer was written, and skip its virtual table plus shadow tables.
    let fts_roots = {
        let mut statement = source
            .prepare(
                "SELECT name FROM sqlite_master \
                 WHERE type = 'table' AND sql IS NOT NULL \
                   AND lower(sql) LIKE '%create virtual table%' \
                   AND lower(sql) LIKE '%using fts5%' ORDER BY name",
            )
            .map_err(|error| {
                SurrealError::Backup(format!("cannot enumerate SQLite FTS5 tables: {error}"))
            })?;
        let roots = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|error| {
                SurrealError::Backup(format!("cannot enumerate SQLite FTS5 tables: {error}"))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| {
                SurrealError::Backup(format!("cannot read SQLite FTS5 table names: {error}"))
            })?;
        roots
    };
    for root in fts_roots {
        for table in std::iter::once(root.clone()).chain(
            ["_data", "_idx", "_content", "_docsize", "_config"]
                .into_iter()
                .map(|suffix| format!("{root}{suffix}")),
        ) {
            if table_exists(&source, &table)?
                && !report.skipped.iter().any(|(skipped, _)| skipped == &table)
            {
                report
                    .skipped
                    .push((table, "rebuilt as the SurrealDB full-text index"));
            }
        }
    }

    // Make an incomplete migration visible instead of silently treating tables
    // outside this initial mapping as migrated. SQLite's schema is the source of
    // truth for this inventory; SurrealDB remains the destination and owns its
    // indexes and relations.
    let mut statement = source
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .map_err(|error| SurrealError::Backup(format!("cannot enumerate SQLite tables: {error}")))?;
    let names = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|error| {
            SurrealError::Backup(format!("cannot enumerate SQLite tables: {error}"))
        })?;
    let names = names
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| {
            SurrealError::Backup(format!("cannot read SQLite table names: {error}"))
        })?;
    drop(statement);

    for name in names {
        let explicitly_handled = MAPPING.iter().any(|(sqlite, _)| *sqlite == name)
            || DERIVED.iter().any(|(sqlite, _)| *sqlite == name)
            || report.skipped.iter().any(|(skipped, _)| skipped == &name);
        if !explicitly_handled {
            let archived = copy_legacy_table(&source, engine, &name).await?;
            report.archived_rows.insert(name.clone(), archived);
            report.tables.push(name);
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
    if matches!(
        sqlite_table,
        "memory_conflicts" | "memory_consolidation_proposals"
    ) {
        return copy_memory_review_table(source, engine, sqlite_table, surreal_table).await;
    }
    if matches!(
        sqlite_table,
        "memory_recall_log" | "memory_consolidation_log"
    ) {
        return copy_memory_journal_table(source, engine, sqlite_table).await;
    }
    if matches!(
        sqlite_table,
        "memory_preferences"
            | "memory_summaries"
            | "memory_beliefs"
            | "memory_experiences"
            | "memory_lifecycle"
    ) {
        return copy_memory_policy_table(source, engine, sqlite_table, surreal_table).await;
    }
    if sqlite_table == "memory_items" {
        return copy_memory_items(source, engine).await;
    }
    if matches!(sqlite_table, "task_deps" | "swarm_members") {
        return copy_relation_table(source, engine, sqlite_table).await;
    }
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
    let created_at_column = columns.iter().position(|column| column == "created_at");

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
            let value = if let Some(target_table) = record_link_target(sqlite_table, column) {
                let linked_id: Option<String> = row.get(index).map_err(|error| {
                    SurrealError::Backup(format!(
                        "cannot read {sqlite_table}.{column} record link: {error}"
                    ))
                })?;
                linked_id.map(|record_id| {
                    crate::engine::value(surrealdb::types::RecordId::new(target_table, record_id))
                })
            } else {
                sql_value(row, index, sqlite_table, column)?
            };
            // Phoenix leaves several updated/started timestamps nullable until the
            // first state transition. Surreal's core records require a timestamp, so
            // use the original creation time as the faithful lower bound.
            let value = if value.is_none() && sqlite_table == "approvals" && column == "call_id" {
                identifier.clone().map(crate::engine::value)
            } else if value.is_none()
                && (column == "updated_at"
                    || (sqlite_table == "runs"
                        && (column == "started_at" || column == "created_at")))
            {
                let source_index = created_at_column.or_else(|| {
                    (sqlite_table == "runs" && column == "created_at")
                        .then(|| columns.iter().position(|name| name == "started_at"))
                        .flatten()
                });
                source_index
                    .map(|source_index| {
                        sql_value(row, source_index, sqlite_table, &columns[source_index])
                    })
                    .transpose()?
                    .flatten()
            } else {
                value
            };
            if let Some(value) = value {
                let field_name = match (sqlite_table, column.as_str()) {
                    ("tasks", "attempts") => "attempt",
                    ("tasks", "lease_expires_at") => "lease_expires",
                    ("bots", "last_heartbeat_at") => "heartbeat_at",
                    ("approvals", "tool") => "tool_name",
                    ("approvals", "args_json") => "arguments",
                    ("approvals", "actor") => "decided_by",
                    ("approvals", "created_at_rfc3339") => "created_at",
                    ("approvals", "decided_at_rfc3339") => "decided_at",
                    _ => column,
                };
                fields.push((field_name.to_string(), value));
            }
        }

        // The earliest Phoenix approval schema predates call-bound approvals.
        // Keep those decisions addressable with their stable approval id as the
        // call id when the column did not exist at all.
        if sqlite_table == "approvals" && !columns.iter().any(|column| column == "call_id") {
            if let Some(identifier) = identifier.as_ref() {
                fields.push((
                    "call_id".to_string(),
                    crate::engine::value(identifier.clone()),
                ));
            }
        }

        // The earliest SQLite run shape called its start timestamp `started_at`;
        // later Phoenix rows also have `created_at`. Preserve both concepts by
        // using the original start as the creation time for those older rows.
        if sqlite_table == "runs" && created_at_column.is_none() {
            if let Some(started_at) = columns.iter().position(|column| column == "started_at") {
                if let Some(value) = sql_value(row, started_at, sqlite_table, "started_at")? {
                    fields.push(("created_at".to_string(), value));
                }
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

/// Preserve an unmapped SQLite table as typed, reversible row data.
///
/// This prevents migration from discarding information while keeping archived data
/// distinct from records that have an active Phoenix domain repository. Text and blob
/// cells are stored as byte arrays; `sqlite_types` identifies how to reconstruct them.
async fn copy_legacy_table(
    source: &rusqlite::Connection,
    engine: &SurrealEngine,
    sqlite_table: &str,
) -> SurrealResult<usize> {
    let quoted_table = sqlite_table.replace('"', "\"\"");
    let mut statement = source
        .prepare(&format!("SELECT * FROM \"{quoted_table}\""))
        .map_err(|error| {
            SurrealError::Backup(format!(
                "cannot read unmapped table {sqlite_table}: {error}"
            ))
        })?;
    let columns = statement
        .column_names()
        .iter()
        .map(|column| column.to_string())
        .collect::<Vec<_>>();
    let mut rows = statement.query([]).map_err(|error| {
        SurrealError::Backup(format!(
            "cannot read unmapped table {sqlite_table}: {error}"
        ))
    })?;
    let mut occurrences = BTreeMap::<String, u64>::new();
    let mut moved = 0usize;

    while let Some(row) = rows.next().map_err(|error| {
        SurrealError::Backup(format!(
            "cannot read unmapped table {sqlite_table}: {error}"
        ))
    })? {
        use rusqlite::types::ValueRef;
        use sha2::Digest;

        let mut digest = sha2::Sha256::new();
        digest.update(sqlite_table.as_bytes());
        digest.update([0]);
        let mut sqlite_types = Vec::with_capacity(columns.len());
        let mut source_values = Vec::with_capacity(columns.len());

        for (index, column) in columns.iter().enumerate() {
            digest.update((column.len() as u64).to_le_bytes());
            digest.update(column.as_bytes());
            let cell = row.get_ref(index).map_err(|error| {
                SurrealError::Backup(format!(
                    "cannot read {sqlite_table}.{column} for archive: {error}"
                ))
            })?;
            match cell {
                ValueRef::Null => {
                    digest.update([0]);
                    sqlite_types.push("null".to_string());
                    source_values.push(surrealdb::types::Value::None);
                }
                ValueRef::Integer(value) => {
                    digest.update([1]);
                    digest.update(value.to_le_bytes());
                    sqlite_types.push("integer".to_string());
                    source_values.push(crate::engine::value(value));
                }
                ValueRef::Real(value) => {
                    digest.update([2]);
                    digest.update(value.to_bits().to_le_bytes());
                    sqlite_types.push("real".to_string());
                    source_values.push(crate::engine::value(value));
                }
                ValueRef::Text(value) => {
                    digest.update([3]);
                    digest.update((value.len() as u64).to_le_bytes());
                    digest.update(value);
                    sqlite_types.push("text".to_string());
                    source_values.push(crate::engine::value(
                        value.iter().map(|byte| *byte as i64).collect::<Vec<_>>(),
                    ));
                }
                ValueRef::Blob(value) => {
                    digest.update([4]);
                    digest.update((value.len() as u64).to_le_bytes());
                    digest.update(value);
                    sqlite_types.push("blob".to_string());
                    source_values.push(crate::engine::value(
                        value.iter().map(|byte| *byte as i64).collect::<Vec<_>>(),
                    ));
                }
            }
        }

        let source_digest = format!("{:x}", digest.finalize());
        let duplicate_ordinal = occurrences.entry(source_digest.clone()).or_default();
        let record_id = format!("{source_digest}-{duplicate_ordinal}");
        *duplicate_ordinal += 1;

        let mut body = surrealdb::types::Object::new();
        body.insert("source_table", sqlite_table);
        body.insert("source_digest", source_digest);
        body.insert("duplicate_ordinal", (*duplicate_ordinal - 1) as i64);
        body.insert("column_order", columns.clone());
        body.insert("sqlite_types", sqlite_types);
        body.insert("source_values", source_values);
        let id = surrealdb::types::RecordId::new("legacy_row", record_id);
        engine
            .db()
            .upsert::<Option<surrealdb::types::Value>>(id)
            .content(surrealdb::types::Value::from(body))
            .await
            .map_err(|error| {
                SurrealError::Record(format!(
                    "cannot archive a row of SQLite table {sqlite_table}: {error}"
                ))
            })?;
        moved += 1;
    }

    Ok(moved)
}

/// Migrate SQLite's join rows as native SurrealDB relation records. The relation
/// record key is a stable digest of its endpoints, so retrying migration is
/// idempotent and traversal uses SurrealDB's graph operators.
async fn copy_relation_table(
    source: &rusqlite::Connection,
    engine: &SurrealEngine,
    sqlite_table: &str,
) -> SurrealResult<usize> {
    let query = match sqlite_table {
        "task_deps" => "SELECT task_id, depends_on FROM task_deps",
        "swarm_members" => "SELECT swarm_id, bot_id, role, state, joined_at FROM swarm_members",
        _ => unreachable!("only the explicit relation tables reach this mapper"),
    };
    let mut statement = source
        .prepare(query)
        .map_err(|error| SurrealError::Backup(format!("cannot read {sqlite_table}: {error}")))?;
    let mut rows = statement
        .query([])
        .map_err(|error| SurrealError::Backup(format!("cannot read {sqlite_table}: {error}")))?;
    let mut moved = 0usize;
    while let Some(row) = rows
        .next()
        .map_err(|error| SurrealError::Backup(format!("cannot read {sqlite_table}: {error}")))?
    {
        let (from_table, to_table, edge_table) = match sqlite_table {
            "task_deps" => ("task", "task", "task_dep"),
            "swarm_members" => ("swarm", "bot", "swarm_member"),
            _ => unreachable!("only the explicit relation tables reach this mapper"),
        };
        let from_id: String = row.get(0).map_err(|error| {
            SurrealError::Backup(format!("invalid {sqlite_table} source id: {error}"))
        })?;
        let to_id: String = row.get(1).map_err(|error| {
            SurrealError::Backup(format!("invalid {sqlite_table} target id: {error}"))
        })?;
        let mut digest = sha2::Sha256::new();
        use sha2::Digest;
        digest.update(from_id.as_bytes());
        digest.update([0]);
        digest.update(to_id.as_bytes());
        let edge_id = format!("{:x}", digest.finalize());

        let (kind, weight, role, state, created_at, joined_at) = if sqlite_table == "task_deps" {
            ("depends_on".to_string(), 1.0, None, None, None, None)
        } else {
            let role: Option<String> = row.get(2).map_err(|error| {
                SurrealError::Backup(format!("invalid {sqlite_table}.role: {error}"))
            })?;
            let state: String = row.get(3).map_err(|error| {
                SurrealError::Backup(format!("invalid {sqlite_table}.state: {error}"))
            })?;
            let joined_at: String = row.get(4).map_err(|error| {
                SurrealError::Backup(format!("invalid {sqlite_table}.joined_at: {error}"))
            })?;
            let joined_at = parse_datetime(&joined_at)?;
            (
                "member".to_string(),
                1.0,
                role,
                Some(state),
                Some(joined_at.clone()),
                Some(joined_at),
            )
        };

        let edge = surrealdb::types::RecordId::new(edge_table, edge_id);
        let mut params = vec![
            (
                "from",
                crate::engine::value(surrealdb::types::RecordId::new(from_table, from_id)),
            ),
            (
                "to",
                crate::engine::value(surrealdb::types::RecordId::new(to_table, to_id)),
            ),
            ("edge", crate::engine::value(edge)),
            ("kind", crate::engine::value(kind)),
            ("weight", crate::engine::value(weight)),
        ];
        let query = if sqlite_table == "task_deps" {
            "RELATE $from->$edge->$to SET kind = $kind, weight = $weight, created_at = time::now();"
        } else {
            params.push((
                "role",
                role.map(crate::engine::value)
                    .unwrap_or(surrealdb::types::Value::None),
            ));
            params.push((
                "state",
                state
                    .map(crate::engine::value)
                    .unwrap_or(surrealdb::types::Value::None),
            ));
            params.push((
                "created_at",
                crate::engine::value(created_at.expect("membership time")),
            ));
            params.push((
                "joined_at",
                crate::engine::value(joined_at.expect("membership time")),
            ));
            "RELATE $from->$edge->$to SET kind = $kind, weight = $weight, role = $role, state = $state, created_at = $created_at, joined_at = $joined_at;"
        };
        engine.execute_with(query, params).await.map_err(|error| {
            SurrealError::Record(format!("cannot migrate {sqlite_table} relation: {error}"))
        })?;
        moved += 1;
    }
    Ok(moved)
}

/// Translate Phoenix's string foreign keys into native SurrealDB record links.
/// The table-specific mapping is deliberately explicit: treating arbitrary text
/// columns as links would corrupt identifiers and make migration non-reversible.
fn record_link_target(sqlite_table: &str, column: &str) -> Option<&'static str> {
    match (sqlite_table, column) {
        ("messages", "thread_id") => Some("thread"),
        ("messages", "run_id") => Some("run"),
        ("context_windows", "thread_id") => Some("thread"),
        ("context_window_messages", "thread_id") => Some("thread"),
        ("context_window_messages", "window_id") => Some("context_window"),
        ("runs", "thread_id") => Some("thread"),
        ("runs", "goal_id") => Some("goal"),
        ("runs", "parent_run_id") => Some("run"),
        ("run_events", "run_id") | ("approvals", "run_id") => Some("run"),
        ("approvals", "thread_id") => Some("thread"),
        ("sessions", "user_id") | ("personal_access_tokens", "user_id") => Some("auth_user"),
        ("automations", "thread_id") => Some("thread"),
        ("automation_runs", "job_id") | ("automation_receipts", "job_id") => Some("automation"),
        ("tasks", "goal_id") | ("swarms", "goal_id") => Some("goal"),
        ("tasks", "parent_id") => Some("task"),
        ("tasks", "assigned_bot") => Some("bot"),
        ("bots", "heartbeat_task_id") => Some("task"),
        _ => None,
    }
}

/// Copy Phoenix's canonical memory rows into the native memory record and vector
/// tables. The SQLite row has flattened affect fields, JSON text columns, and an
/// embedded vector blob; those are deliberately mapped to Surreal's typed document
/// and derived vector record rather than copied as SQLite-shaped columns.
async fn copy_memory_items(
    source: &rusqlite::Connection,
    engine: &SurrealEngine,
) -> SurrealResult<usize> {
    let query = "SELECT id, kind, scope, owner_id, workspace, agent_id, content, summary,
        source_kind, source_ref, confidence, salience, tags, created_at, updated_at,
        expires_at, content_hash, superseded_by, metadata, memory_key, provenance, state,
        importance, uncertainty, valid_from, valid_to, observed_at, accessed_at, access_count,
        embedding, embedding_dim, embedding_model, affect_valence, affect_arousal,
        success_count, failure_count, last_reinforced_at FROM memory_items";
    let mut statement = source
        .prepare(query)
        .map_err(|error| SurrealError::Backup(format!("cannot read memory_items: {error}")))?;
    let mut rows = statement
        .query([])
        .map_err(|error| SurrealError::Backup(format!("cannot read memory_items: {error}")))?;
    let store = SurrealMemoryStore::new(engine.clone());
    let mut moved = 0usize;
    while let Some(row) = rows
        .next()
        .map_err(|error| SurrealError::Backup(format!("cannot read memory_items: {error}")))?
    {
        macro_rules! read {
            ($index:expr, $name:literal, $type:ty) => {
                row.get::<_, $type>($index).map_err(|error| {
                    SurrealError::Backup(format!("invalid memory_items.{}: {error}", $name))
                })?
            };
        }
        let record_id: String = read!(0, "id", String);
        let memory_type: String = read!(1, "kind", String);
        let scope: String = read!(2, "scope", String);
        let owner_id: String = read!(3, "owner_id", String);
        let workspace: Option<String> = read!(4, "workspace", Option<String>);
        let agent_id: Option<String> = read!(5, "agent_id", Option<String>);
        let content: String = read!(6, "content", String);
        let summary: Option<String> = read!(7, "summary", Option<String>);
        let source_kind: Option<String> = read!(8, "source_kind", Option<String>);
        let source_ref: Option<String> = read!(9, "source_ref", Option<String>);
        let confidence: f64 = read!(10, "confidence", f64);
        let salience: f64 = read!(11, "salience", f64);
        let tags_json: String = read!(12, "tags", String);
        let created_at: String = read!(13, "created_at", String);
        let updated_at: String = read!(14, "updated_at", String);
        let expires_at: Option<String> = read!(15, "expires_at", Option<String>);
        let content_hash: Option<String> = read!(16, "content_hash", Option<String>);
        let superseded_by: Option<String> = read!(17, "superseded_by", Option<String>);
        let metadata_json: Option<String> = read!(18, "metadata", Option<String>);
        let key: Option<String> = read!(19, "memory_key", Option<String>);
        let provenance_json: String = read!(20, "provenance", String);
        let state: String = read!(21, "state", String);
        let importance: f64 = read!(22, "importance", f64);
        let uncertainty: f64 = read!(23, "uncertainty", f64);
        let valid_from: Option<String> = read!(24, "valid_from", Option<String>);
        let valid_to: Option<String> = read!(25, "valid_to", Option<String>);
        let observed_at: Option<String> = read!(26, "observed_at", Option<String>);
        let accessed_at: Option<String> = read!(27, "accessed_at", Option<String>);
        let access_count: i64 = read!(28, "access_count", i64);
        let embedding: Option<Vec<u8>> = read!(29, "embedding", Option<Vec<u8>>);
        let embedding_dim: Option<i64> = read!(30, "embedding_dim", Option<i64>);
        let embedding_model: Option<String> = read!(31, "embedding_model", Option<String>);
        let affect_valence: f64 = read!(32, "affect_valence", f64);
        let affect_arousal: f64 = read!(33, "affect_arousal", f64);
        let success_count: i64 = read!(34, "success_count", i64);
        let failure_count: i64 = read!(35, "failure_count", i64);
        let last_reinforced_at: Option<String> = read!(36, "last_reinforced_at", Option<String>);

        let tags: Vec<String> = serde_json::from_str(&tags_json).map_err(|error| {
            SurrealError::Backup(format!(
                "invalid tags JSON in memory_items {record_id}: {error}"
            ))
        })?;
        let provenance_value: serde_json::Value =
            serde_json::from_str(&provenance_json).map_err(|error| {
                SurrealError::Backup(format!(
                    "invalid provenance JSON in memory_items {record_id}: {error}"
                ))
            })?;
        let provenance = match provenance_value {
            serde_json::Value::Array(values) => {
                values.into_iter().map(crate::engine::value).collect()
            }
            serde_json::Value::Object(object) if object.is_empty() => Vec::new(),
            serde_json::Value::Object(object) => {
                vec![crate::engine::value(serde_json::Value::Object(object))]
            }
            serde_json::Value::Null => Vec::new(),
            _ => {
                return Err(SurrealError::Backup(format!(
                    "provenance in memory_items {record_id} must be a JSON object or array"
                )));
            }
        };
        let metadata = metadata_json
            .map(|json| -> SurrealResult<Option<surrealdb::types::Value>> {
                let value: serde_json::Value = serde_json::from_str(&json).map_err(|error| {
                    SurrealError::Backup(format!(
                        "invalid metadata JSON in memory_items {record_id}: {error}"
                    ))
                })?;
                if value.is_null() {
                    return Ok(None);
                }
                if !value.is_object() {
                    return Err(SurrealError::Backup(format!(
                        "metadata in memory_items {record_id} must be a JSON object"
                    )));
                }
                Ok(Some(crate::engine::value(value)))
            })
            .transpose()?
            .flatten();
        let mut affect = surrealdb::types::Object::new();
        affect.insert("valence", affect_valence);
        affect.insert("arousal", affect_arousal);
        affect.insert("label", "neutral");
        let record = MemoryRecord {
            id: surrealdb::types::RecordId::new(schema::MEMORY_TABLE, record_id.clone()),
            record_id: record_id.clone(),
            memory_type: memory_type.clone(),
            kind: memory_type,
            scope: scope.clone(),
            owner_id: owner_id.clone(),
            workspace,
            agent_id,
            key,
            content,
            summary,
            tags,
            source_kind,
            source_ref,
            confidence,
            salience,
            importance,
            uncertainty,
            affect: surrealdb::types::Value::from(affect),
            state,
            provenance,
            valid_from: valid_from.as_deref().map(parse_datetime).transpose()?,
            valid_to: valid_to.as_deref().map(parse_datetime).transpose()?,
            observed_at: observed_at.as_deref().map(parse_datetime).transpose()?,
            accessed_at: accessed_at.as_deref().map(parse_datetime).transpose()?,
            access_count,
            success_count,
            failure_count,
            last_reinforced_at: last_reinforced_at
                .as_deref()
                .map(parse_datetime)
                .transpose()?,
            created_at: parse_datetime(&created_at)?,
            updated_at: parse_datetime(&updated_at)?,
            expires_at: expires_at.as_deref().map(parse_datetime).transpose()?,
            content_hash: content_hash.clone(),
            superseded_by,
            metadata,
        };
        store.write(&record).await?;

        if let Some(bytes) = embedding {
            let dimension = embedding_dim.ok_or_else(|| {
                SurrealError::Backup(format!(
                    "memory_items {record_id} has an embedding without its dimension"
                ))
            })?;
            let vector = phoenix_storage_surrealdb::records::memory_records::decode_embedding(
                &bytes,
                dimension,
            )
                .ok_or_else(|| {
                    SurrealError::Backup(format!(
                        "memory_items {record_id} has an invalid {dimension}-dimension embedding"
                    ))
                })?;
            store
                .set_embedding(
                    &record_id,
                    &owner_id,
                    &scope,
                    &vector,
                    embedding_model.as_deref(),
                    content_hash.as_deref(),
                )
                .await?;
        }
        moved += 1;
    }
    Ok(moved)
}

/// Copy review records through explicit domain mappings. These rows have typed
/// datetimes and owner-scoped Surreal fields, so copying SQLite columns verbatim
/// would either fail schema validation or silently drop the stable record key.
async fn copy_memory_review_table(
    source: &rusqlite::Connection,
    engine: &SurrealEngine,
    sqlite_table: &str,
    surreal_table: &str,
) -> SurrealResult<usize> {
    let query = match sqlite_table {
        "memory_conflicts" => {
            "SELECT id, scope, subject, predicate, record_a, record_b, detail, status, resolution, created_at, resolved_at FROM memory_conflicts"
        }
        "memory_consolidation_proposals" => {
            "SELECT id, scope, plan, status, note, created_at, applied_at FROM memory_consolidation_proposals"
        }
        _ => {
            return Err(SurrealError::Backup(
                "unsupported review table mapping".into(),
            ));
        }
    };
    let mut statement = source.prepare(query).map_err(|error| {
        SurrealError::Backup(format!("cannot read the table {sqlite_table}: {error}"))
    })?;
    let mut rows = statement.query([]).map_err(|error| {
        SurrealError::Backup(format!("cannot read the table {sqlite_table}: {error}"))
    })?;
    let mut moved = 0usize;
    while let Some(row) = rows.next().map_err(|error| {
        SurrealError::Backup(format!("cannot read the table {sqlite_table}: {error}"))
    })? {
        let identifier: String = row.get(0).map_err(|error| {
            SurrealError::Backup(format!("invalid ID in {sqlite_table}: {error}"))
        })?;
        let mut fields = surrealdb::types::Object::new();
        if sqlite_table == "memory_conflicts" {
            let scope: String = row.get(1).map_err(sqlite_row_error(sqlite_table))?;
            let subject: String = row.get(2).map_err(sqlite_row_error(sqlite_table))?;
            let predicate: Option<String> = row.get(3).map_err(sqlite_row_error(sqlite_table))?;
            let record_a: String = row.get(4).map_err(sqlite_row_error(sqlite_table))?;
            let record_b: String = row.get(5).map_err(sqlite_row_error(sqlite_table))?;
            let detail: String = row.get(6).map_err(sqlite_row_error(sqlite_table))?;
            let status: String = row.get(7).map_err(sqlite_row_error(sqlite_table))?;
            let resolution: Option<String> = row.get(8).map_err(sqlite_row_error(sqlite_table))?;
            let created_at: String = row.get(9).map_err(sqlite_row_error(sqlite_table))?;
            let resolved_at: Option<String> =
                row.get(10).map_err(sqlite_row_error(sqlite_table))?;
            fields.insert("conflict_id", crate::engine::value(identifier.clone()));
            fields.insert("scope", crate::engine::value(scope));
            fields.insert("owner_id", crate::engine::value("__legacy__"));
            fields.insert("subject", crate::engine::value(subject));
            fields.insert("predicate", crate::engine::optional(predicate));
            fields.insert("left_id", crate::engine::value(record_a.clone()));
            fields.insert("right_id", crate::engine::value(record_b.clone()));
            fields.insert("record_a", crate::engine::value(record_a));
            fields.insert("record_b", crate::engine::value(record_b));
            fields.insert("detail", crate::engine::value(detail));
            fields.insert("resolved", crate::engine::value(status != "open"));
            fields.insert("kept_id", surrealdb::types::Value::None);
            fields.insert("status", crate::engine::value(status));
            fields.insert("resolution", crate::engine::optional(resolution));
            fields.insert(
                "created_at",
                crate::engine::value(parse_datetime(&created_at)?),
            );
            fields.insert(
                "resolved_at",
                crate::engine::optional(resolved_at.as_deref().map(parse_datetime).transpose()?),
            );
        } else {
            let scope: String = row.get(1).map_err(sqlite_row_error(sqlite_table))?;
            let plan: String = row.get(2).map_err(sqlite_row_error(sqlite_table))?;
            let status: String = row.get(3).map_err(sqlite_row_error(sqlite_table))?;
            let note: Option<String> = row.get(4).map_err(sqlite_row_error(sqlite_table))?;
            let created_at: String = row.get(5).map_err(sqlite_row_error(sqlite_table))?;
            let applied_at: Option<String> = row.get(6).map_err(sqlite_row_error(sqlite_table))?;
            fields.insert("proposal_id", crate::engine::value(identifier.clone()));
            fields.insert("owner_id", crate::engine::value("__legacy__"));
            fields.insert("scope", crate::engine::value(scope));
            fields.insert("plan", crate::engine::value(plan));
            fields.insert("status", crate::engine::value(status));
            fields.insert("note", crate::engine::optional(note));
            fields.insert(
                "created_at",
                crate::engine::value(parse_datetime(&created_at)?),
            );
            fields.insert(
                "applied_at",
                crate::engine::optional(applied_at.as_deref().map(parse_datetime).transpose()?),
            );
        }
        let id = surrealdb::types::RecordId::new(surreal_table, identifier);
        engine
            .db()
            .upsert::<Option<surrealdb::types::Value>>(id)
            .content(surrealdb::types::Value::from(fields))
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot migrate a row of {sqlite_table}: {error}"))
            })?;
        moved += 1;
    }
    Ok(moved)
}

/// Migrate typed policy and reasoning records into native SurrealDB tables.
async fn copy_memory_policy_table(
    source: &rusqlite::Connection,
    engine: &SurrealEngine,
    sqlite_table: &str,
    surreal_table: &str,
) -> SurrealResult<usize> {
    let query = match sqlite_table {
        "memory_preferences" => {
            "SELECT id, scope, subject, key, value, category, sensitivity, consent, confidence, source_kind, source_ref, created_at, updated_at, expires_at FROM memory_preferences"
        }
        "memory_summaries" => {
            "SELECT id, scope, thread_id, kind, content, covers_from, covers_to, message_count, source_ids, created_at FROM memory_summaries"
        }
        "memory_beliefs" => {
            "SELECT id, scope, agent_id, proposition, subject, confidence, status, evidence, contra_evidence, reason, created_at, updated_at, revised_at FROM memory_beliefs"
        }
        "memory_experiences" => {
            "SELECT id, scope, situation, action, outcome, evidence, success_count, failure_count, min_evidence, enabled, created_at, updated_at, last_used_at FROM memory_experiences"
        }
        "memory_lifecycle" => {
            "SELECT kind, retention_days, max_items, decay, updated_at FROM memory_lifecycle"
        }
        _ => {
            return Err(SurrealError::Backup(
                "unsupported memory policy table mapping".into(),
            ));
        }
    };
    let mut statement = source.prepare(query).map_err(|error| {
        SurrealError::Backup(format!("cannot read the table {sqlite_table}: {error}"))
    })?;
    let mut rows = statement.query([]).map_err(|error| {
        SurrealError::Backup(format!("cannot read the table {sqlite_table}: {error}"))
    })?;
    let mut moved = 0usize;
    while let Some(row) = rows.next().map_err(|error| {
        SurrealError::Backup(format!("cannot read the table {sqlite_table}: {error}"))
    })? {
        let mut fields = surrealdb::types::Object::new();
        let identifier: String = row.get(0).map_err(sqlite_row_error(sqlite_table))?;
        if sqlite_table == "memory_preferences" {
            let scope: String = row.get(1).map_err(sqlite_row_error(sqlite_table))?;
            let subject: String = row.get(2).map_err(sqlite_row_error(sqlite_table))?;
            let key: String = row.get(3).map_err(sqlite_row_error(sqlite_table))?;
            let preference_value: String = row.get(4).map_err(sqlite_row_error(sqlite_table))?;
            let category: String = row.get(5).map_err(sqlite_row_error(sqlite_table))?;
            let sensitivity: String = row.get(6).map_err(sqlite_row_error(sqlite_table))?;
            let consent: String = row.get(7).map_err(sqlite_row_error(sqlite_table))?;
            let confidence: f64 = row.get(8).map_err(sqlite_row_error(sqlite_table))?;
            let source_kind: Option<String> = row.get(9).map_err(sqlite_row_error(sqlite_table))?;
            let source_ref: Option<String> = row.get(10).map_err(sqlite_row_error(sqlite_table))?;
            let created_at: String = row.get(11).map_err(sqlite_row_error(sqlite_table))?;
            let updated_at: String = row.get(12).map_err(sqlite_row_error(sqlite_table))?;
            let expires_at: Option<String> = row.get(13).map_err(sqlite_row_error(sqlite_table))?;
            fields.insert("preference_id", crate::engine::value(identifier.clone()));
            fields.insert("owner_id", crate::engine::value("__legacy__"));
            fields.insert("scope", crate::engine::value(scope));
            fields.insert("subject", crate::engine::value(subject));
            fields.insert("key", crate::engine::value(key));
            fields.insert("value", crate::engine::value(preference_value));
            fields.insert("category", crate::engine::value(category));
            fields.insert("sensitivity", crate::engine::value(sensitivity));
            fields.insert("consent", crate::engine::value(consent));
            fields.insert("confidence", crate::engine::value(confidence));
            fields.insert("source_kind", crate::engine::optional(source_kind));
            fields.insert("source_ref", crate::engine::optional(source_ref));
            fields.insert(
                "created_at",
                crate::engine::value(parse_datetime(&created_at)?),
            );
            fields.insert(
                "updated_at",
                crate::engine::value(parse_datetime(&updated_at)?),
            );
            fields.insert(
                "expires_at",
                crate::engine::optional(expires_at.as_deref().map(parse_datetime).transpose()?),
            );
        } else if sqlite_table == "memory_summaries" {
            let scope: String = row.get(1).map_err(sqlite_row_error(sqlite_table))?;
            let thread_id: Option<String> = row.get(2).map_err(sqlite_row_error(sqlite_table))?;
            let kind: String = row.get(3).map_err(sqlite_row_error(sqlite_table))?;
            let content: String = row.get(4).map_err(sqlite_row_error(sqlite_table))?;
            let covers_from: Option<String> = row.get(5).map_err(sqlite_row_error(sqlite_table))?;
            let covers_to: Option<String> = row.get(6).map_err(sqlite_row_error(sqlite_table))?;
            let message_count: i64 = row.get(7).map_err(sqlite_row_error(sqlite_table))?;
            let source_ids_json: String = row.get(8).map_err(sqlite_row_error(sqlite_table))?;
            let source_ids: Vec<String> =
                serde_json::from_str(&source_ids_json).map_err(|error| {
                    SurrealError::Backup(format!(
                        "invalid source_ids JSON in {sqlite_table} {identifier}: {error}"
                    ))
                })?;
            let created_at: String = row.get(9).map_err(sqlite_row_error(sqlite_table))?;
            fields.insert("summary_id", crate::engine::value(identifier.clone()));
            fields.insert("owner_id", crate::engine::value("__legacy__"));
            fields.insert("scope", crate::engine::value(scope));
            fields.insert("thread_id", crate::engine::optional(thread_id));
            fields.insert("kind", crate::engine::value(kind));
            fields.insert("content", crate::engine::value(content));
            fields.insert("covers_from", crate::engine::optional(covers_from));
            fields.insert("covers_to", crate::engine::optional(covers_to));
            fields.insert("message_count", crate::engine::value(message_count));
            fields.insert("source_ids", crate::engine::value(source_ids));
            fields.insert(
                "created_at",
                crate::engine::value(parse_datetime(&created_at)?),
            );
        } else if sqlite_table == "memory_beliefs" {
            let scope: String = row.get(1).map_err(sqlite_row_error(sqlite_table))?;
            let agent_id: Option<String> = row.get(2).map_err(sqlite_row_error(sqlite_table))?;
            let proposition: String = row.get(3).map_err(sqlite_row_error(sqlite_table))?;
            let subject: Option<String> = row.get(4).map_err(sqlite_row_error(sqlite_table))?;
            let confidence: f64 = row.get(5).map_err(sqlite_row_error(sqlite_table))?;
            let status: String = row.get(6).map_err(sqlite_row_error(sqlite_table))?;
            let evidence_json: String = row.get(7).map_err(sqlite_row_error(sqlite_table))?;
            let contra_json: String = row.get(8).map_err(sqlite_row_error(sqlite_table))?;
            let evidence: Vec<String> = serde_json::from_str(&evidence_json).map_err(|error| {
                SurrealError::Backup(format!(
                    "invalid evidence JSON in {sqlite_table} {identifier}: {error}"
                ))
            })?;
            let contra_evidence: Vec<String> =
                serde_json::from_str(&contra_json).map_err(|error| {
                    SurrealError::Backup(format!(
                        "invalid contra_evidence JSON in {sqlite_table} {identifier}: {error}"
                    ))
                })?;
            let reason: Option<String> = row.get(9).map_err(sqlite_row_error(sqlite_table))?;
            let created_at: String = row.get(10).map_err(sqlite_row_error(sqlite_table))?;
            let updated_at: String = row.get(11).map_err(sqlite_row_error(sqlite_table))?;
            let revised_at: Option<String> = row.get(12).map_err(sqlite_row_error(sqlite_table))?;
            fields.insert("belief_id", crate::engine::value(identifier.clone()));
            fields.insert("owner_id", crate::engine::value("__legacy__"));
            fields.insert("scope", crate::engine::value(scope));
            fields.insert("agent_id", crate::engine::optional(agent_id));
            fields.insert("proposition", crate::engine::value(proposition));
            fields.insert("subject", crate::engine::optional(subject));
            fields.insert("confidence", crate::engine::value(confidence));
            fields.insert("status", crate::engine::value(status));
            fields.insert("evidence", crate::engine::value(evidence));
            fields.insert("contra_evidence", crate::engine::value(contra_evidence));
            fields.insert("reason", crate::engine::optional(reason));
            fields.insert(
                "created_at",
                crate::engine::value(parse_datetime(&created_at)?),
            );
            fields.insert(
                "updated_at",
                crate::engine::value(parse_datetime(&updated_at)?),
            );
            fields.insert(
                "revised_at",
                crate::engine::optional(revised_at.as_deref().map(parse_datetime).transpose()?),
            );
        } else if sqlite_table == "memory_experiences" {
            let scope: String = row.get(1).map_err(sqlite_row_error(sqlite_table))?;
            let situation: String = row.get(2).map_err(sqlite_row_error(sqlite_table))?;
            let action: String = row.get(3).map_err(sqlite_row_error(sqlite_table))?;
            let outcome: String = row.get(4).map_err(sqlite_row_error(sqlite_table))?;
            let evidence_json: String = row.get(5).map_err(sqlite_row_error(sqlite_table))?;
            let evidence: Vec<String> = serde_json::from_str(&evidence_json).map_err(|error| {
                SurrealError::Backup(format!(
                    "invalid evidence JSON in {sqlite_table} {identifier}: {error}"
                ))
            })?;
            let success_count: i64 = row.get(6).map_err(sqlite_row_error(sqlite_table))?;
            let failure_count: i64 = row.get(7).map_err(sqlite_row_error(sqlite_table))?;
            let min_evidence: i64 = row.get(8).map_err(sqlite_row_error(sqlite_table))?;
            let enabled: i64 = row.get(9).map_err(sqlite_row_error(sqlite_table))?;
            let created_at: String = row.get(10).map_err(sqlite_row_error(sqlite_table))?;
            let updated_at: String = row.get(11).map_err(sqlite_row_error(sqlite_table))?;
            let last_used_at: Option<String> =
                row.get(12).map_err(sqlite_row_error(sqlite_table))?;
            fields.insert("experience_id", crate::engine::value(identifier.clone()));
            fields.insert("owner_id", crate::engine::value("__legacy__"));
            fields.insert("scope", crate::engine::value(scope));
            fields.insert("situation", crate::engine::value(situation));
            fields.insert("action", crate::engine::value(action));
            fields.insert("outcome", crate::engine::value(outcome));
            fields.insert("evidence", crate::engine::value(evidence));
            fields.insert("success_count", crate::engine::value(success_count));
            fields.insert("failure_count", crate::engine::value(failure_count));
            fields.insert("min_evidence", crate::engine::value(min_evidence));
            fields.insert("enabled", crate::engine::value(enabled != 0));
            fields.insert(
                "created_at",
                crate::engine::value(parse_datetime(&created_at)?),
            );
            fields.insert(
                "updated_at",
                crate::engine::value(parse_datetime(&updated_at)?),
            );
            fields.insert(
                "last_used_at",
                crate::engine::optional(last_used_at.as_deref().map(parse_datetime).transpose()?),
            );
        } else {
            let retention_days: i64 = row.get(1).map_err(sqlite_row_error(sqlite_table))?;
            let max_items: i64 = row.get(2).map_err(sqlite_row_error(sqlite_table))?;
            let decay: f64 = row.get(3).map_err(sqlite_row_error(sqlite_table))?;
            let updated_at: String = row.get(4).map_err(sqlite_row_error(sqlite_table))?;
            fields.insert("policy_id", crate::engine::value(identifier.clone()));
            fields.insert("owner_id", crate::engine::value("__legacy__"));
            fields.insert("kind", crate::engine::value(identifier.clone()));
            fields.insert("retention_days", crate::engine::value(retention_days));
            fields.insert("max_items", crate::engine::value(max_items));
            fields.insert("decay", crate::engine::value(decay));
            fields.insert(
                "updated_at",
                crate::engine::value(parse_datetime(&updated_at)?),
            );
        }
        let id = surrealdb::types::RecordId::new(surreal_table, identifier);
        engine
            .db()
            .upsert::<Option<surrealdb::types::Value>>(id)
            .content(surrealdb::types::Value::from(fields))
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot migrate a row of {sqlite_table}: {error}"))
            })?;
        moved += 1;
    }
    Ok(moved)
}

/// Preserve Phoenix's cognitive retrieval and tier-consolidation journals in
/// queryable SurrealDB records rather than hiding them in the generic archive.
async fn copy_memory_journal_table(
    source: &rusqlite::Connection,
    engine: &SurrealEngine,
    sqlite_table: &str,
) -> SurrealResult<usize> {
    let (query, surreal_table) = match sqlite_table {
        "memory_recall_log" => (
            "SELECT id, scope, query, tiers, hits, created_at FROM memory_recall_log",
            schema::MEMORY_TRACE_TABLE,
        ),
        "memory_consolidation_log" => (
            "SELECT id, scope, from_tier, to_tier, moved, detail, created_at \
             FROM memory_consolidation_log",
            "memory_consolidation_event",
        ),
        _ => {
            return Err(SurrealError::Backup(
                "unsupported cognitive memory journal mapping".into(),
            ));
        }
    };
    let mut statement = source.prepare(query).map_err(|error| {
        SurrealError::Backup(format!("cannot read the table {sqlite_table}: {error}"))
    })?;
    let mut rows = statement.query([]).map_err(|error| {
        SurrealError::Backup(format!("cannot read the table {sqlite_table}: {error}"))
    })?;
    let mut moved = 0usize;
    while let Some(row) = rows.next().map_err(|error| {
        SurrealError::Backup(format!("cannot read the table {sqlite_table}: {error}"))
    })? {
        let identifier: String = row.get(0).map_err(sqlite_row_error(sqlite_table))?;
        let mut fields = surrealdb::types::Object::new();
        if sqlite_table == "memory_recall_log" {
            let scope: String = row.get(1).map_err(sqlite_row_error(sqlite_table))?;
            let query: String = row.get(2).map_err(sqlite_row_error(sqlite_table))?;
            let tiers_json: String = row.get(3).map_err(sqlite_row_error(sqlite_table))?;
            let hits_json: String = row.get(4).map_err(sqlite_row_error(sqlite_table))?;
            let created_at: String = row.get(5).map_err(sqlite_row_error(sqlite_table))?;
            let tiers: Vec<String> = serde_json::from_str(&tiers_json).map_err(|error| {
                SurrealError::Backup(format!(
                    "invalid tiers JSON in {sqlite_table} {identifier}: {error}"
                ))
            })?;
            let hits: Vec<String> = serde_json::from_str(&hits_json).map_err(|error| {
                SurrealError::Backup(format!(
                    "invalid hits JSON in {sqlite_table} {identifier}: {error}"
                ))
            })?;
            fields.insert("trace_id", crate::engine::value(identifier.clone()));
            fields.insert("scope", crate::engine::value(scope));
            fields.insert("owner_id", crate::engine::value("__legacy__"));
            fields.insert("query", crate::engine::value(query));
            fields.insert("strategy", crate::engine::value("fallback"));
            fields.insert("tiers", crate::engine::value(tiers));
            fields.insert("hits", crate::engine::value(hits));
            fields.insert("candidates", crate::engine::value(Vec::<String>::new()));
            fields.insert(
                "signals",
                crate::engine::value(Vec::<surrealdb::types::Value>::new()),
            );
            fields.insert("duration_us", crate::engine::value(0.0));
            fields.insert(
                "created_at",
                crate::engine::value(parse_datetime(&created_at)?),
            );
        } else {
            let scope: String = row.get(1).map_err(sqlite_row_error(sqlite_table))?;
            let from_tier: String = row.get(2).map_err(sqlite_row_error(sqlite_table))?;
            let to_tier: String = row.get(3).map_err(sqlite_row_error(sqlite_table))?;
            let moved_count: i64 = row.get(4).map_err(sqlite_row_error(sqlite_table))?;
            let detail_json: String = row.get(5).map_err(sqlite_row_error(sqlite_table))?;
            let created_at: String = row.get(6).map_err(sqlite_row_error(sqlite_table))?;
            let detail: serde_json::Value =
                serde_json::from_str(&detail_json).map_err(|error| {
                    SurrealError::Backup(format!(
                        "invalid detail JSON in {sqlite_table} {identifier}: {error}"
                    ))
                })?;
            if !detail.is_object() {
                return Err(SurrealError::Backup(format!(
                    "detail in {sqlite_table} {identifier} must be a JSON object"
                )));
            }
            fields.insert("record_id", crate::engine::value(identifier.clone()));
            fields.insert("owner_id", crate::engine::value("__legacy__"));
            fields.insert("scope", crate::engine::value(scope));
            fields.insert("from_tier", crate::engine::value(from_tier));
            fields.insert("to_tier", crate::engine::value(to_tier));
            fields.insert("moved", crate::engine::value(moved_count));
            fields.insert("detail", crate::engine::value(detail));
            fields.insert(
                "created_at",
                crate::engine::value(parse_datetime(&created_at)?),
            );
        }

        let id = surrealdb::types::RecordId::new(surreal_table, identifier);
        engine
            .db()
            .upsert::<Option<surrealdb::types::Value>>(id)
            .content(surrealdb::types::Value::from(fields))
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot migrate a row of {sqlite_table}: {error}"))
            })?;
        moved += 1;
    }
    Ok(moved)
}

fn sqlite_row_error(table: &str) -> impl FnOnce(rusqlite::Error) -> SurrealError {
    let table = table.to_string();
    move |error| SurrealError::Backup(format!("invalid row in {table}: {error}"))
}

fn parse_datetime(value: &str) -> SurrealResult<surrealdb::types::Datetime> {
    if let Ok(datetime) = value.parse::<surrealdb::types::Datetime>() {
        return Ok(datetime);
    }
    // SQLite's datetime('now') stores UTC without an offset. RFC3339 values are
    // preferred, but legacy rows use `YYYY-MM-DD HH:MM:SS[.fraction]`; Phoenix
    // has always interpreted those database-generated values as UTC.
    for format in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f"] {
        if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(value, format) {
            let rfc3339 = naive.and_utc().to_rfc3339();
            return rfc3339
                .parse::<surrealdb::types::Datetime>()
                .map_err(|error| {
                    SurrealError::Backup(format!("invalid SQLite timestamp {value:?}: {error}"))
                });
        }
    }
    Err(SurrealError::Backup(format!(
        "invalid timestamp in SQLite record: {value:?}"
    )))
}

/// Read one column as a SurrealDB value.
fn sql_value(
    row: &rusqlite::Row<'_>,
    index: usize,
    table: &str,
    column: &str,
) -> SurrealResult<Option<surrealdb::types::Value>> {
    use rusqlite::types::ValueRef;

    let value = row
        .get_ref(index)
        .map_err(|error| SurrealError::Backup(format!("cannot read {table}.{column}: {error}")))?;
    Ok(match value {
        ValueRef::Null => None,
        ValueRef::Integer(value)
            if matches!(table, "runs" | "tasks") && column == "cancel_requested" =>
        {
            match value {
                0 => Some(crate::engine::value(false)),
                1 => Some(crate::engine::value(true)),
                _ => {
                    return Err(SurrealError::Backup(format!(
                        "invalid boolean in {table}.{column}: expected 0 or 1, found {value}"
                    )));
                }
            }
        }
        ValueRef::Integer(value)
            if (table == "automations" && matches!(column, "enabled" | "keep_after_run"))
                || (table == "automation_runs" && column == "silent")
                || (table == "context_windows" && column == "truncated") =>
        {
            match value {
                0 => Some(crate::engine::value(false)),
                1 => Some(crate::engine::value(true)),
                _ => {
                    return Err(SurrealError::Backup(format!(
                        "invalid boolean in {table}.{column}: expected 0 or 1, found {value}"
                    )));
                }
            }
        }
        ValueRef::Integer(value) => Some(crate::engine::value(value as i64)),
        ValueRef::Real(value) => Some(crate::engine::value(value)),
        ValueRef::Text(value) => {
            let text = String::from_utf8_lossy(value).into_owned();
            if table == "bots" && matches!(column, "capabilities" | "toolsets" | "skills") {
                let values: Vec<String> = serde_json::from_str(&text).map_err(|error| {
                    SurrealError::Backup(format!(
                        "invalid JSON string array in {table}.{column}: {error}"
                    ))
                })?;
                Some(crate::engine::value(values))
            } else if table == "bots" && column == "metadata" {
                let metadata: serde_json::Value = serde_json::from_str(&text).map_err(|error| {
                    SurrealError::Backup(format!(
                        "invalid JSON metadata in {table}.{column}: {error}"
                    ))
                })?;
                if !metadata.is_null() && !metadata.is_object() {
                    return Err(SurrealError::Backup(format!(
                        "metadata in {table}.{column} must be a JSON object"
                    )));
                }
                Some(crate::engine::value(metadata))
            } else if is_datetime_column(column) {
                let datetime = parse_datetime(&text).map_err(|error| {
                    SurrealError::Backup(format!("invalid timestamp in {table}.{column}: {error}"))
                })?;
                Some(crate::engine::value(datetime))
            } else {
                Some(crate::engine::value(text))
            }
        }
        ValueRef::Blob(value) => Some(crate::engine::value(
            value.iter().map(|byte| *byte as i64).collect::<Vec<i64>>(),
        )),
    })
}

fn is_datetime_column(column: &str) -> bool {
    matches!(
        column,
        "created_at"
            | "updated_at"
            | "next_run_at"
            | "last_run_at"
            | "started_at"
            | "finished_at"
            | "ended_at"
            | "completed_at"
            | "paused_at"
            | "last_heartbeat_at"
            | "archived_at"
            | "lease_expires"
            | "lease_expires_at"
            | "heartbeat_at"
            | "decided_at"
            | "expires_at"
            | "consumed_at"
            | "due_at"
            | "resolved_at"
            | "applied_at"
            | "last_login_at"
            | "last_used_at"
            | "revoked_at"
            | "occurrence_at"
            | "created_at_rfc3339"
            | "decided_at_rfc3339"
            | "valid_from"
            | "valid_to"
            | "observed_at"
            | "accessed_at"
            | "last_reinforced_at"
    )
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
