use anyhow::{bail, Context, Result};
use phoenix_storage_surrealdb::{SurrealConfig, SurrealEndpoint, SurrealEngine};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let source = args.next().map(PathBuf::from).context("usage: phoenix-legacy-import <source-file> <new-target-directory>")?;
    let target = args.next().map(PathBuf::from).context("a new target directory is required")?;
    if args.next().is_some() { bail!("unexpected argument; specify only source file and new target directory"); }
    if !source.is_file() { bail!("the source file does not exist"); }
    if let Some(parent) = target.parent().filter(|path| !path.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).context("create conversion target parent")?;
    }
    // Exclusive reservation: a live, existing, or concurrently reserved target
    // is refused. Failed conversions stay isolated for inspection, never reused.
    std::fs::create_dir(&target).context("conversion target must be a new, nonexistent directory")?;
    let engine = SurrealEngine::open(&SurrealConfig {
        endpoint: SurrealEndpoint::Local { path: target },
        ..SurrealConfig::default()
    }).await?;
    engine.execute(phoenix_legacy_import::archive_schema::ARCHIVE_SCHEMA).await?;
    let report = phoenix_legacy_import::migrate::migrate_sqlite(&source, &engine).await?;
    println!("{report:#?}");
    if !report.archived_rows.is_empty() {
        bail!("archive-only rows remain; do not cut over until domain mapping and integrity checks pass");
    }
    println!("Conversion completed. Verify counts, ownership, relationships, and a restore rehearsal before cutover.");
    Ok(())
}
