//! `phoenix artifacts PATH` — read the lineage of a file an agent produced.
//!
//! The lineage records every write of a path: the SHA-256 of the content that was written,
//! the digest of the content that was there before, and the run and tool that wrote it.

pub use anyhow::Context;
use anyhow::Result;
use phoenix_config::Config;

pub async fn run(path: &str, json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false).await?;
    let path = path.trim();
    if path.is_empty() {
        anyhow::bail!("the path must not be empty");
    }
    let artifacts = store.list_artifact_lineage(path, 500).await?;
    if json {
        for artifact in &artifacts {
            println!(
                "{}",
                serde_json::json!({
                    "id": artifact.id,
                    "thread_id": artifact.thread_id,
                    "run_id": artifact.run_id,
                    "path": artifact.path,
                    "kind": artifact.kind,
                    "digest": artifact.digest,
                    "previous_digest": artifact.previous_digest,
                    "tool": artifact.tool,
                    "bytes": artifact.bytes,
                    "created_at": artifact.created_at,
                })
            );
        }
        return Ok(());
    }
    if artifacts.is_empty() {
        println!("no write was recorded for {path}");
        return Ok(());
    }
    println!("{path}");
    for artifact in &artifacts {
        let previous = artifact.previous_digest.as_deref().unwrap_or("-");
        println!(
            "  {}  {}  {}  {} bytes  {}",
            &artifact.digest[..artifact.digest.len().min(12)],
            previous.chars().take(12).collect::<String>(),
            artifact.tool.as_deref().unwrap_or("-"),
            artifact.bytes,
            artifact.created_at
        );
    }
    let _ = config;
    Ok(())
}
