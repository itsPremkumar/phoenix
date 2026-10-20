use anyhow::{bail, Context, Result};
use phoenix_config::Config;
use phoenix_memory::MemoryService;
use serde_json::json;

use crate::cli::{MemoryArgs, MemoryExportArgs, MemoryImportArgs, MemorySubcommand};

pub async fn run(args: MemoryArgs) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false)?;
    let memory = MemoryService::new(std::sync::Arc::new(store))
        .with_retention_days(config.memory.retention_days);
    match args.command {
        MemorySubcommand::Pending => {
            println!(
                "{}",
                serde_json::to_string_pretty(&memory.pending_proposals().await?)?
            );
        }
        MemorySubcommand::Approve(args) => match memory.approve_proposal(&args.id).await? {
            Some(id) => println!("Approved memory proposal {}; saved memory {}", args.id, id),
            None => bail!("pending memory proposal `{}` was not found", args.id),
        },
        MemorySubcommand::Reject(args) => {
            if !memory.reject_proposal(&args.id).await? {
                bail!("pending memory proposal `{}` was not found", args.id);
            }
            println!("Rejected memory proposal {}", args.id);
        }
        MemorySubcommand::Export(args) => export(&memory, args).await?,
        MemorySubcommand::Import(args) => import(&memory, args).await?,
    }
    Ok(())
}

/// Write the memories of one scope as JSON lines.
///
/// The format is the same one `phoenix memory import` reads, so a memory set can be moved
/// between Phoenix installations or inspected offline.
async fn export(memory: &MemoryService, args: MemoryExportArgs) -> Result<()> {
    let items = memory.list(&args.scope, args.limit.clamp(1, 10_000)).await?;
    let mut document = String::new();
    for item in &items {
        let line = json!({
            "kind": item.kind.as_str(),
            "scope": item.scope,
            "content": item.content,
            "summary": item.summary,
            "tags": item.tags,
            "confidence": item.confidence,
            "salience": item.salience,
            "source_kind": item.source_kind,
        });
        document.push_str(&line.to_string());
        document.push('\n');
    }
    match args.file.as_deref() {
        Some(path) => {
            std::fs::write(path, &document)
                .with_context(|| format!("cannot write `{}`", path.display()))?;
            println!("Exported {} memory record(s) to {}", items.len(), path.display());
        }
        None => print!("{document}"),
    }
    Ok(())
}

/// Read memories from a JSON-lines file and store them.
///
/// Every line is validated with the same bounds as a memory written through the API, and a
/// line that cannot be read is reported rather than silently skipped.
async fn import(memory: &MemoryService, args: MemoryImportArgs) -> Result<()> {
    let text = if args.file == "-" {
        use std::io::Read;
        let mut buffer = String::new();
        std::io::stdin()
            .read_to_string(&mut buffer)
            .context("cannot read standard input")?;
        buffer
    } else {
        std::fs::read_to_string(&args.file)
            .with_context(|| format!("cannot read `{}`", args.file))?
    };
    // A file written by a Windows editor may start with a byte-order mark, which is not part
    // of the first record.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut imported = 0usize;
    let mut skipped = 0usize;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let value: serde_json::Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(error) => {
                eprintln!("warning: line {} is not valid JSON: {error}", index + 1);
                skipped += 1;
                continue;
            }
        };
        let content = value
            .get("content")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        if content.is_empty() {
            skipped += 1;
            continue;
        }
        let kind = value
            .get("kind")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("semantic")
            .to_string();
        let summary = value
            .get("summary")
            .and_then(serde_json::Value::as_str)
            .map(|value| value.to_string());
        let tags: Vec<&str> = value
            .get("tags")
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let confidence = value
            .get("confidence")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.5)
            .clamp(0.0, 1.0);
        let salience = value
            .get("salience")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.5)
            .clamp(0.0, 1.0);
        match memory
            .add_with_source(
                kind,
                &args.scope,
                content,
                summary,
                &tags,
                confidence,
                salience,
                "import",
            )
            .await
        {
            Ok(_) => imported += 1,
            Err(error) => {
                eprintln!("warning: line {} was refused: {error}", index + 1);
                skipped += 1;
            }
        }
    }
    println!(
        "Imported {imported} memory record(s) into scope `{}`; {skipped} line(s) were skipped.",
        args.scope
    );
    Ok(())
}
