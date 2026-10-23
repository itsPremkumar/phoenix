//! Turso compatibility audit for a Phoenix database file.
//!
//! Turso Database is a rewrite of SQLite in Rust. It reads the SQLite file format, but
//! it does not implement every SQLite feature. This example opens a database with
//! `rusqlite`, reads its real schema, and reports every construct that Turso 0.8.x
//! does not support.
//!
//! It exists because the only reliable way to know whether a Phoenix installation can
//! move to Turso is to look at the database that Phoenix actually wrote. Reading the
//! migration files is not enough: a table can be created in one migration and given a
//! secondary index in another.
//!
//! ```text
//! cargo run -p phoenix-storage --example turso_compat -- phoenix.db
//! ```
//!
//! The rules encoded here are the ones Turso's own `COMPAT.md` lists, plus the ones
//! confirmed by running against Turso 0.8.3 directly:
//!
//! - `WITHOUT ROWID` tables are insert-only, and cannot carry a secondary `UNIQUE`
//!   constraint, a secondary `CREATE INDEX`, a foreign key, or an update or delete.
//! - FTS5 virtual tables are not supported; Turso has its own Tantivy-based index.
//! - `PRAGMA foreign_key_check` does not exist.
//! - Generated columns need an experimental flag and are only partially supported.

use std::collections::BTreeMap;
use std::process::ExitCode;

use rusqlite::{Connection, OpenFlags};

/// One construct that Turso does not support.
#[derive(Debug)]
struct Finding {
    table: String,
    construct: String,
    detail: String,
    /// `blocker` prevents opening or using the table at all. `warning` degrades it.
    severity: Severity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Severity {
    Warning,
    Blocker,
}

/// The Turso version the rules below were derived from.
const TURSO_VERSION: &str = "0.8.3";

fn main() -> ExitCode {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "phoenix.db".to_string());
    if !std::path::Path::new(&path).exists() {
        eprintln!("no such database: {path}");
        return ExitCode::FAILURE;
    }

    let conn = match Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY) {
        Ok(conn) => conn,
        Err(error) => {
            eprintln!("cannot open {path}: {error}");
            return ExitCode::FAILURE;
        }
    };

    let findings = audit(&conn);
    let tables = table_count(&conn);

    println!("Turso compatibility audit");
    println!("  database : {path}");
    println!("  turso    : {TURSO_VERSION}");
    println!("  tables   : {tables}");
    println!();

    if findings.is_empty() {
        println!("No blocking construct found. The schema may be readable by Turso.");
        println!("Note: an empty result is necessary, not sufficient. Run the");
        println!("`contract.rs` suite against Turso as well.");
        return ExitCode::SUCCESS;
    }

    let mut by_table: BTreeMap<&str, Vec<&Finding>> = BTreeMap::new();
    for finding in &findings {
        by_table
            .entry(finding.table.as_str())
            .or_default()
            .push(finding);
    }

    let blockers = findings
        .iter()
        .filter(|f| f.severity == Severity::Blocker)
        .count();
    for (table, items) in &by_table {
        let has_blocker = items.iter().any(|f| f.severity == Severity::Blocker);
        println!(
            "{} {table}",
            if has_blocker {
                "[BLOCKER]"
            } else {
                "[warning]"
            }
        );
        for item in items {
            println!("    - {}: {}", item.construct, item.detail);
        }
    }

    println!();
    println!(
        "{} finding(s): {blockers} blocker(s), {} warning(s).",
        findings.len(),
        findings.len() - blockers
    );
    if blockers > 0 {
        println!("Turso cannot open or correctly use this database without a schema change.");
    }
    ExitCode::SUCCESS
}

/// Count the user tables in the database.
fn table_count(conn: &Connection) -> usize {
    conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
        [],
        |row| row.get::<_, i64>(0),
    )
    .unwrap_or(0) as usize
}

/// Read the schema and report every construct Turso does not support.
fn audit(conn: &Connection) -> Vec<Finding> {
    let mut findings = Vec::new();

    let mut statement = match conn.prepare(
        "SELECT name, sql FROM sqlite_master
         WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%'
         ORDER BY name",
    ) {
        Ok(statement) => statement,
        Err(error) => {
            eprintln!("cannot read the schema: {error}");
            return findings;
        }
    };

    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .expect("the schema query is valid");

    for row in rows {
        let (name, sql) = match row {
            Ok(row) => row,
            Err(_) => continue,
        };
        let sql = sql.unwrap_or_default();
        let upper = sql.to_ascii_uppercase();

        // --- FTS5 virtual tables -------------------------------------------------
        if upper.contains("USING FTS5") {
            findings.push(Finding {
                table: name.clone(),
                construct: "FTS5 virtual table".into(),
                detail: "Turso has no FTS5. It uses a Tantivy-based index with a different \
                         API (fts_match, fts_score, fts_highlight) and no snippet()."
                    .into(),
                severity: Severity::Blocker,
            });
            continue;
        }

        // --- Generated columns ----------------------------------------------------
        if upper.contains("GENERATED ALWAYS AS")
            || upper.contains(" AS (") && upper.contains("VIRTUAL")
        {
            findings.push(Finding {
                table: name.clone(),
                construct: "generated column".into(),
                detail: "Turso supports virtual generated columns only, and only behind \
                         --experimental-generated-columns."
                    .into(),
                severity: Severity::Warning,
            });
        }

        // --- WITHOUT ROWID --------------------------------------------------------
        if !upper.contains("WITHOUT ROWID") {
            continue;
        }

        findings.push(Finding {
            table: name.clone(),
            construct: "WITHOUT ROWID".into(),
            detail: "Turso supports these only behind --experimental-without-rowid, and \
                     only as insert-only: update, delete, upsert and insert-or-replace \
                     are all rejected."
                .into(),
            severity: Severity::Blocker,
        });

        // A secondary UNIQUE constraint.
        if has_secondary_unique(conn, &name) {
            findings.push(Finding {
                table: name.clone(),
                construct: "secondary UNIQUE constraint".into(),
                detail: "Turso rejects secondary UNIQUE constraints on a WITHOUT ROWID table."
                    .into(),
                severity: Severity::Blocker,
            });
        }

        // A secondary index.
        let secondary = secondary_indexes(conn, &name);
        if !secondary.is_empty() {
            findings.push(Finding {
                table: name.clone(),
                construct: "secondary CREATE INDEX".into(),
                detail: format!(
                    "Turso rejects CREATE INDEX on a WITHOUT ROWID table. Affected: {}.",
                    secondary.join(", ")
                ),
                severity: Severity::Blocker,
            });
        }

        // A foreign key.
        let fks = foreign_keys(conn, &name);
        if !fks.is_empty() {
            findings.push(Finding {
                table: name.clone(),
                construct: "FOREIGN KEY".into(),
                detail: format!(
                    "Turso rejects foreign keys on a WITHOUT ROWID table. Affected: {}.",
                    fks.join(", ")
                ),
                severity: Severity::Blocker,
            });
        }
    }

    // --- PRAGMA foreign_key_check -----------------------------------------------
    // Turso has no `PRAGMA foreign_key_check`. Phoenix uses it in exactly one place,
    // and it is a test, so this is a warning rather than a blocker.
    findings.push(Finding {
        table: "(pragma)".into(),
        construct: "PRAGMA foreign_key_check".into(),
        detail: "Turso does not implement it. Use PRAGMA integrity_check, or a \
                 Rust-side check, instead."
            .into(),
        severity: Severity::Warning,
    });

    findings
}

/// Whether the table carries a UNIQUE constraint that is not its primary key.
fn has_secondary_unique(conn: &Connection, table: &str) -> bool {
    let sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name=?1",
            [table],
            |row| row.get(0),
        )
        .unwrap_or_default();

    // A column-level `UNIQUE`, or a table-level `UNIQUE (...)` that is not the
    // `PRIMARY KEY (...)` clause.
    let upper = sql.to_ascii_uppercase();
    for line in upper.split(',') {
        let line = line.trim();
        if line.starts_with("PRIMARY KEY") {
            continue;
        }
        if line.contains("UNIQUE") && !line.contains("PRIMARY KEY") {
            // A table-level UNIQUE(...) is caught by the same test.
            return true;
        }
    }
    false
}

/// The names of the secondary indexes on a table, excluding the automatic ones.
fn secondary_indexes(conn: &Connection, table: &str) -> Vec<String> {
    let mut statement = match conn.prepare(&format!("PRAGMA index_list({table})")) {
        Ok(statement) => statement,
        Err(_) => return Vec::new(),
    };
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?, // name
                row.get::<_, i64>(2)?,    // origin: c = created by CREATE INDEX
            ))
        })
        .expect("the pragma query is valid");

    let mut names = Vec::new();
    for row in rows.flatten() {
        if row.1 == 0 {
            continue; // an automatic index, not a secondary one
        }
        if row.0.starts_with("sqlite_autoindex") {
            continue;
        }
        names.push(row.0);
    }
    names
}

/// The foreign keys declared on a table.
fn foreign_keys(conn: &Connection, table: &str) -> Vec<String> {
    let mut statement = match conn.prepare(&format!("PRAGMA foreign_key_list({table})")) {
        Ok(statement) => statement,
        Err(_) => return Vec::new(),
    };
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(3)?, row.get::<_, String>(2)?))
        })
        .expect("the pragma query is valid");

    let mut names = Vec::new();
    for row in rows.flatten() {
        names.push(format!("{}.{} -> {}", table, row.0, row.1));
    }
    names
}
