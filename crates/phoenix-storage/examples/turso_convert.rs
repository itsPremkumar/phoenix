//! Converts a Phoenix database's `WITHOUT ROWID` tables into regular rowid tables.
//!
//! # Why this exists
//!
//! Turso 0.8.3 cannot open a Phoenix database. The cause is that Phoenix has fifteen
//! `WITHOUT ROWID` tables, and Turso's support for them is insert-only: a secondary
//! `UNIQUE`, a secondary index, a foreign key, an update, a delete and an upsert are all
//! rejected. The FTS5 virtual tables and their shadow tables are unusable as well.
//!
//! This tool performs the remediation that `docs/TURSO_ADOPTION_PLAN.md` calls Phase 1.5,
//! so that the claim "the remediation is viable" can be checked rather than believed. It
//! is a *probe*: it writes to a separate file and never touches a live database.
//!
//! # The transformation
//!
//! A `WITHOUT ROWID` table is a rowid table whose primary key is the clustering key.
//! Dropping the `WITHOUT ROWID` clause turns it into an ordinary rowid table with exactly
//! the same columns, the same primary key and the same constraints. The primary key
//! becomes a unique index instead of the clustering key, and the physical order of the
//! rows changes, which is why the query plans of the affected tables must be re-checked.
//!
//! The FTS5 virtual tables cannot be converted, and they do not need to be: the index is
//! derived from `messages` and is rebuilt rather than patched. They are dropped, and the
//! plan's Phase 1.5.3 measures the two behavioural differences that remain.
//!
//! ```text
//! cargo run -p phoenix-storage --example turso_convert -- <output-dir>
//! ```

use std::path::{Path, PathBuf};

use phoenix_storage::Store;
use rusqlite::{Connection, OpenFlags};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    std::fs::create_dir_all(&out)?;

    let source = out.join("phoenix-fresh.db");
    let converted = out.join("phoenix-converted.db");
    for path in [&source, &converted] {
        let _ = std::fs::remove_file(path);
    }

    // A database with every migration applied, exactly as a fresh install would have.
    {
        let _store = Store::new(&source)?;
    }
    println!("source    : {}", source.display());
    println!("size      : {} bytes", std::fs::metadata(&source)?.len());

    let tables = without_rowid_tables(&source)?;
    println!("\nconverting {} WITHOUT ROWID table(s):", tables.len());
    for name in &tables {
        println!("  - {name}");
    }

    let fts = fts_tables(&source)?;
    println!(
        "\ndropping {} FTS5 table(s) (derived, and rebuilt rather than patched):",
        fts.len()
    );
    for name in &fts {
        println!("  - {name}");
    }

    let triggers = fts_triggers(&source)?;
    println!(
        "\ndropping {} FTS5 trigger(s) (must go before the table):",
        triggers.len()
    );
    for name in &triggers {
        println!("  - {name}");
    }

    // Copy, then convert the copy, so the source is never modified.
    std::fs::copy(&source, &converted)?;
    convert(&converted, &tables, &fts, &triggers)?;

    // Every row must have survived.
    let before = row_counts(&source, &tables)?;
    let after = row_counts(&converted, &tables)?;
    println!("\nrow counts:");
    let mut lost = 0;
    for (name, count) in &before {
        let now = after.get(name).copied().unwrap_or(0);
        let mark = if now == *count { "ok" } else { "LOST" };
        if now != *count {
            lost += 1;
        }
        println!("  {mark:>4}  {name}: {count} -> {now}");
    }
    if lost > 0 {
        return Err(format!("{lost} table(s) lost rows").into());
    }

    println!("\nconverted : {}", converted.display());
    println!("size      : {} bytes", std::fs::metadata(&converted)?.len());
    println!("\nOpen it with Turso:");
    println!(
        "  tursodb \"{}\" \"SELECT count(*) FROM sqlite_master;\"",
        converted.display()
    );
    Ok(())
}

/// The names of the `WITHOUT ROWID` tables, excluding the FTS5 shadow tables.
///
/// The shadow tables (`*_fts_config`, `*_fts_idx`) are `WITHOUT ROWID` too, but they are
/// dropped with their virtual table, so they are not converted.
fn without_rowid_tables(path: &Path) -> Result<Vec<String>, rusqlite::Error> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut statement = conn.prepare(
        "SELECT name FROM sqlite_master
         WHERE type = 'table' AND sql LIKE '%WITHOUT ROWID%'
           AND name NOT LIKE 'sqlite_%'
           AND name NOT LIKE '%_fts_config' AND name NOT LIKE '%_fts_idx'
         ORDER BY name",
    )?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    Ok(rows.flatten().collect())
}

/// The names of the FTS5 virtual tables and their shadow tables.
fn fts_tables(path: &Path) -> Result<Vec<String>, rusqlite::Error> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut statement = conn.prepare(
        "SELECT name FROM sqlite_master
         WHERE type = 'table' AND (sql LIKE '%USING fts5%' OR name LIKE '%_fts_config' OR name LIKE '%_fts_idx')
           AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    Ok(rows.flatten().collect())
}

/// The triggers that maintain the FTS5 indexes.
///
/// These must be dropped **before** the FTS5 virtual table. A trigger left behind fires on
/// the next insert and fails with "no such table", and Phoenix's own migration notes say
/// the same thing: a rebuild must never have live triggers.
fn fts_triggers(path: &Path) -> Result<Vec<String>, rusqlite::Error> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut statement = conn.prepare(
        "SELECT name FROM sqlite_master
         WHERE type = 'trigger' AND (sql LIKE '%_fts%' OR tbl_name LIKE '%_fts%')
         ORDER BY name",
    )?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    Ok(rows.flatten().collect())
}

/// Rebuild each `WITHOUT ROWID` table as a rowid table, and drop the FTS5 tables.
fn convert(
    path: &Path,
    tables: &[String],
    fts: &[String],
    triggers: &[String],
) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "foreign_keys", "OFF")?;

    // The triggers go first. A trigger that survives its table fires on the next insert
    // and fails the whole statement.
    for name in triggers {
        match conn.execute_batch(&format!("DROP TRIGGER IF EXISTS \"{name}\"")) {
            Ok(_) => println!("  dropped trigger {name}"),
            Err(error) => println!("  could not drop trigger {name}: {error}"),
        }
    }

    for name in fts {
        // Dropping the virtual table drops its shadow tables with it.
        match conn.execute(&format!("DROP TABLE IF EXISTS \"{name}\""), []) {
            Ok(_) => println!("  dropped {name}"),
            Err(error) => println!("  could not drop {name}: {error}"),
        }
    }

    for name in tables {
        let original: String = conn.query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [name],
            |row| row.get(0),
        )?;

        // The transformation: the same columns, the same primary key, the same
        // constraints, and no `WITHOUT ROWID`.
        let rebuilt = strip_without_rowid(&original);

        // The indexes on the old table, recreated on the new one.
        let indexes = index_statements(&conn, name)?;

        conn.execute_batch("BEGIN")?;
        let result = (|| -> Result<(), rusqlite::Error> {
            conn.execute_batch(&format!("DROP TABLE IF EXISTS \"{name}_new\""))?;
            conn.execute_batch(&rebuilt.replace(
                &format!("CREATE TABLE {name}"),
                &format!("CREATE TABLE \"{name}_new\""),
            ))?;
            conn.execute(
                &format!("INSERT INTO \"{name}_new\" SELECT * FROM \"{name}\""),
                [],
            )?;
            conn.execute_batch(&format!("DROP TABLE \"{name}\""))?;
            conn.execute_batch(&format!("ALTER TABLE \"{name}_new\" RENAME TO \"{name}\""))?;
            for index in indexes {
                conn.execute_batch(&index)?;
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                conn.execute_batch("COMMIT")?;
                println!("  converted {name}");
            }
            Err(error) => {
                conn.execute_batch("ROLLBACK")?;
                println!("  could not convert {name}: {error}");
            }
        }
    }

    conn.pragma_update(None, "foreign_keys", "ON")?;
    Ok(())
}

/// Remove the `WITHOUT ROWID` clause from a `CREATE TABLE` statement.
fn strip_without_rowid(sql: &str) -> String {
    let upper = sql.to_ascii_uppercase();
    match upper.find("WITHOUT ROWID") {
        Some(index) => {
            let mut rebuilt = String::with_capacity(sql.len());
            rebuilt.push_str(&sql[..index]);
            rebuilt.push_str(&sql[index + "WITHOUT ROWID".len()..]);
            rebuilt.replace("  ", " ").trim().to_string()
        }
        None => sql.to_string(),
    }
}

/// The `CREATE INDEX` statements for a table, so they can be recreated.
fn index_statements(conn: &Connection, table: &str) -> Result<Vec<String>, rusqlite::Error> {
    let mut statement = conn.prepare(&format!("PRAGMA index_list({table})"))?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(1)?, row.get::<_, i64>(2)?))
    })?;
    let mut names = Vec::new();
    for row in rows.flatten() {
        if row.1 == 0 || row.0.starts_with("sqlite_autoindex") {
            continue;
        }
        names.push(row.0);
    }
    drop(statement);

    let mut out = Vec::new();
    for name in names {
        if let Ok(sql) = conn.query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = ?1",
            [&name],
            |row| row.get::<_, Option<String>>(0),
        ) {
            if let Some(sql) = sql {
                out.push(sql);
            }
        }
    }
    Ok(out)
}

/// The row count of each named table.
fn row_counts(
    path: &Path,
    tables: &[String],
) -> Result<std::collections::BTreeMap<String, i64>, rusqlite::Error> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut out = std::collections::BTreeMap::new();
    for name in tables {
        let count: i64 =
            conn.query_row(&format!("SELECT count(*) FROM \"{name}\""), [], |row| {
                row.get(0)
            })?;
        out.insert(name.clone(), count);
    }
    Ok(out)
}
