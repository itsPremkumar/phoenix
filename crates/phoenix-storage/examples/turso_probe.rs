//! Builds a fully-migrated Phoenix database and produces a Turso-readable variant.
//!
//! This exists to answer one question with evidence rather than inference: *if Phoenix's
//! schema were changed so that Turso could use it, would Turso then open the file and
//! read Phoenix's data?*
//!
//! It writes three artifacts into the directory given as the first argument:
//!
//! - `phoenix-fresh.db` — a database with every migration applied, exactly as a fresh
//!   Phoenix installation would have it.
//! - `phoenix-turso-probe.db` — a copy of the above with the tables Turso cannot use
//!   removed, so that the remaining file can be opened by Turso.
//! - a report of what was removed and what was left.
//!
//! ```text
//! cargo run -p phoenix-storage --example turso_probe -- <output-dir>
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

    let fresh = out.join("phoenix-fresh.db");
    let probe = out.join("phoenix-turso-probe.db");
    for path in [&fresh, &probe] {
        let _ = std::fs::remove_file(path);
    }

    // 1. A database with every migration applied.
    {
        let _store = Store::new(&fresh)?;
    }
    let size = std::fs::metadata(&fresh)?.len();
    println!("phoenix-fresh.db      {size} bytes (all migrations applied)");

    // 2. What Turso cannot use.
    let incompatible = incompatible_tables(&fresh)?;
    println!("\ntables Turso cannot use ({}):", incompatible.len());
    for (name, reason) in &incompatible {
        println!("  - {name}: {reason}");
    }

    // 3. A copy with those tables removed, so the rest can be read by Turso.
    std::fs::copy(&fresh, &probe)?;
    remove_tables(&probe, &incompatible)?;
    let probe_size = std::fs::metadata(&probe)?.len();
    println!(
        "\nphoenix-turso-probe.db {probe_size} bytes ({} tables removed)",
        incompatible.len()
    );
    println!("\nOpen it with:");
    println!(
        "  tursodb \"{}\" \"SELECT count(*) FROM sqlite_master;\" --experimental-without-rowid",
        probe.display()
    );
    Ok(())
}

/// The tables Turso 0.8.3 cannot use, with the reason each one fails.
fn incompatible_tables(path: &Path) -> Result<Vec<(String, String)>, rusqlite::Error> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut statement = conn.prepare(
        "SELECT name, sql FROM sqlite_master
         WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
    })?;

    let mut out = Vec::new();
    for row in rows {
        let (name, sql) = row?;
        let sql = sql.unwrap_or_default();
        let upper = sql.to_ascii_uppercase();

        if upper.contains("USING FTS5") {
            out.push((name, "FTS5 virtual table".to_string()));
            continue;
        }
        if !upper.contains("WITHOUT ROWID") {
            continue;
        }
        let mut reasons = vec!["WITHOUT ROWID".to_string()];
        if upper.contains("UNIQUE") {
            reasons.push("secondary UNIQUE".to_string());
        }
        if upper.contains("REFERENCES") {
            reasons.push("FOREIGN KEY".to_string());
        }
        let indexes: Vec<String> = conn
            .prepare(&format!("PRAGMA index_list({name})"))?
            .query_map([], |row| {
                Ok((row.get::<_, String>(1)?, row.get::<_, i64>(2)?))
            })?
            .flatten()
            .filter(|(index, origin)| *origin == 0 && !index.starts_with("sqlite_autoindex"))
            .map(|(index, _)| index)
            .collect();
        if !indexes.is_empty() {
            reasons.push(format!("secondary index {}", indexes.join(",")));
        }
        out.push((name, reasons.join(" + ")));
    }
    Ok(out)
}

/// Drop the given tables, with foreign keys off so the drops are not blocked.
fn remove_tables(path: &Path, tables: &[(String, String)]) -> Result<(), rusqlite::Error> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    for (name, reason) in tables {
        if reason == "FTS5 virtual table" {
            // The FTS5 index is derived from `messages`, so its triggers go with it.
            for trigger in ["messages_fts_ai", "messages_fts_ad", "messages_fts_au"] {
                let _ = conn.execute(&format!("DROP TRIGGER IF EXISTS {trigger}"), []);
            }
        }
        let sql = format!("DROP TABLE IF EXISTS \"{name}\"");
        match conn.execute(&sql, []) {
            Ok(_) => println!("  dropped {name}"),
            Err(error) => println!("  could not drop {name}: {error}"),
        }
    }
    conn.pragma_update(None, "foreign_keys", "ON")?;
    Ok(())
}
